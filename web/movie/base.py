# SPDX-License-Identifier: GPL-2.0-or-later
"""A stand-in for the base in the tests of the film sinks. It opens no device.

It speaks the messages of line/src/cast/media.rs and keeps time like base/src/media/movie.rs:
a film begins once 17 pictures are there or no more of them come for a while, and a held film stays
where it is. As in base/src/media/supply.rs, its clock stops when little sound is left or a picture
comes too late, and goes on when enough of both is there. Pictures that just stay away do not stop
it. `late` has every picture and sound that came after its time, and `stops` counts those of the
clock. With `speed` it runs faster than a real one. With `refuses` it answers that to every film. It
goes on to refuse such a film when `refuses` is gone, as the player in the base does.
"""
from collections import namedtuple
import os
import socket
import struct
import threading
import time

HEADER = struct.Struct("<IIqI")
(START, SOUND, PICTURE, PAUSE, RESUME, STOP, CLOCK, FAILED, VIDEO_END, READY, HELD, DRAINED,
 CREDIT, TAKEN, REFUSED, SHAPE) = range(1, 17)
SOUND_END, COUNTS = 20, 22
KINDS = {*range(START, SHAPE + 1), SOUND_END, COUNTS}
BACKLOG, PREROLL, PATIENCE, SECOND = 17, 0.12, 0.4, 1_000_000
MOST_PICTURE = (6 << 20) - 4096
# With less than this ahead the clock stops. It goes on with so much of each track, or with so many
# bytes of pictures. If nothing of a track came for so many seconds, it does not hold up the other.
LOW, ENOUGH, ENOUGH_BYTES = 120_000, {SOUND: 300_000, PICTURE: 700_000}, MOST_PICTURE // 4 * 3
GONE = 1
H264, HEVC, VP9, VP8 = CODES = range(4)
Message = namedtuple("Message", "number kind pts data position")


def said(pts):
    """The code in a SHAPE and the number with which that film began, or None if it is a size."""
    code, began = pts & 0xffff_ffff, pts >> 32
    return (code, began) if code in CODES else None


class Supply:
    """What is there of a film for the next moment. A track that is over or has not begun is missing
    in `tracks`. The others have the time up to which they go, and when the last piece came."""

    def __init__(self):
        self.tracks, self.pictures, self.is_late = {}, [], False

    def add(self, kind, until, size, position):
        self.tracks[kind] = max(until, self.tracks.get(kind, (until,))[0]), time.monotonic()
        if kind == PICTURE:
            self.pictures.append((until, size))
            self.is_late |= until - position < LOW

    def end(self, kind):
        self.tracks.pop(kind, None)

    def has(self, kind, position, lead):
        self.pictures = [(pts, size) for pts, size in self.pictures if pts >= position]
        return (kind not in self.tracks or self.tracks[kind][0] - position >= lead
                or kind == PICTURE and sum(size for _, size in self.pictures) >= ENOUGH_BYTES)

    def is_short(self, position):
        self.is_late = self.is_late and not self.has(PICTURE, position, ENOUGH[PICTURE])
        return self.is_late or not self.has(SOUND, position, LOW)

    def goes_on(self, position):
        lacks = [kind for kind in ENOUGH if not self.has(kind, position, ENOUGH[kind])]
        is_gone = [time.monotonic() - self.tracks[kind][1] >= GONE for kind in lacks]
        if len(lacks) == 2 or not all(is_gone):
            return False
        self.is_late = False
        if SOUND in lacks:
            self.end(SOUND)
        return True


class Film:
    def __init__(self, number, origin):
        self.number, self.position, self.origin = number, origin, origin
        self.first = self.end = self.at = None
        self.awaits = self.held = self.ready = self.drained = self.waits = False
        self.pictures, self.code, self.began, self.supply = 0, H264, number, Supply()


class Base:
    def __init__(self, path, speed=1, refuses=None):
        self.path, self.speed, self.refuses = path, speed, refuses
        self.messages, self.late, self.connections, self.stops = [], [], 0, 0
        self.film, self.peer, self.error, self.useless = None, None, None, None
        self.lock, self.closing = threading.RLock(), False
        self.server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.server.bind(path)
        self.server.listen(4)
        self.server.settimeout(0.05)
        self.thread = threading.Thread(target=self.run, daemon=True)
        self.thread.start()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.closing = True
        self.thread.join(3)
        self.server.close()
        os.unlink(self.path)
        # A test that waits for a base with an error only knows that its time is over.
        if self.error:
            raise self.error

    def run(self):
        try:
            while not self.closing:
                try:
                    self.peer = self.server.accept()[0]
                except TimeoutError:
                    continue
                self.connections += 1
                self.useless = None
                with self.peer:
                    self.serve(self.peer)
                self.film = None
        except Exception as error:  # Show it in the test, not in this thread.
            self.error = error

    def serve(self, peer):
        data, report = bytearray(), 0
        peer.settimeout(0.005)
        while not self.closing:
            try:
                part = peer.recv(1 << 19)
                if not part:
                    return
                data += part
            except TimeoutError:
                pass
            except OSError:
                return
            with self.lock:
                self.advance()
                while len(data) >= HEADER.size:
                    number, kind, pts, size = HEADER.unpack_from(data)
                    assert number and kind in KINDS, (number, kind)
                    limit = {SOUND: 48_000, PICTURE: MOST_PICTURE}.get(kind, 0)
                    assert size <= limit and (size >= 4 or not limit), (kind, size)
                    if len(data) < HEADER.size + size:
                        break
                    body = bytes(data[HEADER.size:HEADER.size + size])
                    del data[:HEADER.size + size]
                    self.accept(peer, number, kind, pts, body)
                if self.film and time.monotonic() >= report:
                    report = time.monotonic() + (0.03 if self.runs() else 0.1)
                    self.report(peer)

    def say(self, peer, kind, pts=0):
        peer.sendall(HEADER.pack(self.film.number, kind, pts, 0))

    def runs(self):
        return self.film.at is not None and not self.film.held and not self.film.waits

    def advance(self):
        film, now = self.film, time.monotonic()
        if not film:
            return
        if self.runs():
            film.position += int((now - film.at) * SECOND * self.speed)
            film.at = now
            film.waits = film.supply.is_short(film.position)
            self.stops += film.waits
        elif film.waits:
            film.waits, film.at = not film.supply.goes_on(film.position), now
        elif film.at is None and film.first and now >= film.first + PREROLL:
            if film.pictures:
                film.ready = film.ready or (film.pictures >= BACKLOG or film.end is not None
                                            or now >= film.first + PREROLL + PATIENCE)
            if not film.held and (film.ready or not film.awaits and not film.pictures):
                film.at, film.waits = now, not film.supply.goes_on(film.position)

    def report(self, peer):
        film = self.film
        if film.ready == 1:
            film.ready = 2
            self.say(peer, READY)
        self.say(peer, CLOCK if self.runs() else HELD, film.position)
        if film.end is not None and film.position >= film.end and not film.drained:
            film.drained = True
            self.say(peer, DRAINED)

    def accept(self, peer, number, kind, pts, body):
        film = self.film
        position = film.position if film and film.number == number else None
        self.messages.append(Message(number, kind, pts, body, position))
        if kind == START:
            assert all(m.number < number for m in self.messages[:-1]), "a number came twice"
            self.film = Film(number, pts)
            return
        if not film or film.number != number:
            return
        if kind in (SOUND, PICTURE):
            film.first = film.first or time.monotonic()
            if film.at is not None and film.origin <= pts < film.position:
                self.late.append((kind, pts, film.position))
            until = pts + (len(body) // 4 * SECOND // 48_000 if kind == SOUND else 0)
            film.supply.add(kind, until, len(body), film.position)
        if kind == PICTURE:
            assert film.end is None, "the base takes no picture after the end"
            if film.code == VP9:
                assert body[0] >> 4 == 0b1000, "not a picture of profile 0"
            elif film.code == VP8:
                assert body[0] & 1 or body[3:6] == b"\x9d\x01\x2a", "not a picture in VP8"
            else:
                assert body.startswith((b"\0\0\1", b"\0\0\0\1"))
            film.pictures += 1
            if film.pictures == 1 and (self.refuses or self.useless == film.began):
                self.useless = film.began
                self.say(peer, self.refuses or REFUSED)
        elif kind == COUNTS:
            assert pts == 0 and self.messages[-2].kind == START
        elif kind == SHAPE:
            if (told := said(pts)):
                assert not film.pictures, "the decoder is open for another code"
                film.awaits, (film.code, film.began) = True, told
                assert any(m.number == film.began for m in self.messages if m.kind == START)
            else:
                assert pts >> 16 and pts & 0xffff
        elif kind == VIDEO_END:
            assert film.pictures and film.end is None
            film.end = pts
            film.supply.end(PICTURE)
        elif kind == SOUND_END:
            film.supply.end(SOUND)
        elif kind == READY:
            film.awaits = False
        elif kind in (PAUSE, RESUME):
            assert film.held != (kind == PAUSE), "a film was held twice"
            film.held = kind == PAUSE
            film.at = time.monotonic() if film.at is not None else None
        elif kind == STOP:
            self.film = None
        else:
            assert kind in (SOUND, PICTURE), f"the base would not accept {kind}"

    def of(self, *kinds, number=None):
        with self.lock:
            return [m for m in self.messages if m.kind in kinds and number in (None, m.number)]

    def numbers(self):
        return [m.number for m in self.of(START)]
