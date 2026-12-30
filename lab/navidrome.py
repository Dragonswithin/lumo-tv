# SPDX-License-Identifier: GPL-2.0-or-later
"""Music from a temporary Navidrome, alone and beside Jellyfin.

Runs in the network namespace of tools/navidrome.sh for `make check-player-navidrome`. The songs are
those of player_music.py, and one album gets a cover of two colors. player/examples/delivery/navidrome.rs
signs in, goes through the lists and plays. Jellyfin is the stand-in from player/tests/support, with songs
that are silent.

Navidrome keeps the rate of a song. So a stream here has parts with different rates, and `parts` cuts it by
the heads of its frames before FFmpeg listens to each. Nothing reaches a loudspeaker.
"""
from array import array
from contextlib import contextmanager
import hashlib
import http.client
import json
import os
from pathlib import Path
import secrets
import subprocess
import time
from urllib.parse import urlencode

from check_helpers import require
import player_music
import player_pictures

RATES = (96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000)
# With letters that have to survive the way into the hash.
PASSWORD = secrets.token_hex(8) + " &ü"


def ask(call, **fields):
    salt = secrets.token_hex(8)
    token = hashlib.md5((PASSWORD + salt).encode()).hexdigest()
    query = urlencode({"u": "admin", "t": token, "s": salt, "v": "1.16.1", "c": "Lab", "f": "json", **fields}, doseq=True)
    server = http.client.HTTPConnection("127.0.0.1", 4533, timeout=10)
    try:
        server.request("GET", f"/rest/{call}?{query}")
        answer = json.loads(server.getresponse().read())["subsonic-response"]
    finally:
        server.close()
    require(answer["status"] == "ok", f"{call}: {answer.get('error')}")
    return answer


@contextmanager
def running(name, command, environment=None):
    with open(f"{name}.log", "wb") as log:
        process = subprocess.Popen(command, stdout=log, stderr=log, env={**os.environ, **(environment or {})})
        try:
            yield process
        except BaseException:
            # Startup may include the generated password. Never copy it to the test output.
            if name != "navidrome":
                print(Path(f"{name}.log").read_text(errors="replace")[-2000:])
            raise
        finally:
            process.terminate()
            process.wait(10)


def wait(what, check, seconds=30):
    end = time.monotonic() + seconds
    while True:
        try:
            if found := check():
                return found
        except OSError:
            pass
        require(time.monotonic() < end, f"Waited too long for {what}")
        time.sleep(0.1)


def prepare():
    """Everything that Player should find, and then one file without its content."""
    count = len(player_music.SONGS)
    wait("the server", lambda: ask("ping"))
    songs = wait("the songs", lambda: (
        found := ask("search3", query="", songCount=50)["searchResult3"].get("song", [])) and len(found) == count and found)
    ids = {song["title"]: song["id"] for song in songs}
    ask("createPlaylist", name="Evening", songId=[ids["High"], ids["Unfolded"]])
    ask("star", id=ids["Street"])
    Path("music/The Lanterns/The Tides/1-02 Broken.mp3").write_bytes(b"no music " * 2000)


def parts(name):
    """The sound of each stretch with one format, as (seconds, tones per tenth of a second)."""
    data = Path(name + ".aac").read_bytes()
    times = [int(at) / 1e6 for at in Path(name + ".times").read_text().split()]
    found, at = [], 0
    for before, after in zip(times, times[1:]):
        head = data[at:at + 7]
        rate, length = RATES[head[2] >> 2 & 15], (head[3] & 3) << 11 | head[4] << 3 | head[5] >> 5
        require(abs(after - before - 1024 / rate) < 3e-6, f"{name}: a gap at {before} s")
        form = rate, (head[2] & 1) << 2 | head[3] >> 6
        if not found or found[-1][0] != form:
            found.append((form, bytearray(), before))
        found[-1][1].extend(data[at:at + length])
        at += length
    require(at == len(data), f"{name}: the times and the sound differ")
    result = []
    for (rate, channels), sound, start in found:
        pcm = array("h", subprocess.run(
            ["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-f", "aac", "-i", "pipe:0", "-ac", "1", "-f", "s16le", "pipe:1"],
            input=sound, stdout=subprocess.PIPE, check=True).stdout)
        step = rate // 10
        tones = [sum((a < 0) != (b < 0) for a, b in zip(pcm[i:i + step], pcm[i + 1:i + step])) * 5
                 for i in range(0, len(pcm) - step, step)]
        result.append((rate, channels, start, len(pcm) / rate, tones))
    return times[0], times[-1], result


def compare():
    # The cover of an album on two discs, for the album and for each song.
    start, end, album = parts("album")
    require(start == 0 and abs(end - 24) < .25, f"The album lasts from {start} to {end} s")
    length = end
    # As long as the files are, and as they are: nothing here has to change them.
    require([part[:2] for part in album] == [(44100, 2), (96000, 6)], f"Formats {[part[:2] for part in album]}")
    low_and_middle, high = album[0][4], album[1][4]
    for pitch, tones in ((440, low_and_middle[2:78]), (660, low_and_middle[83:148]), (880, high[2:88])):
        require(tones and all(abs(tone - pitch) <= 15 for tone in tones), f"{pitch} Hz: {tones}")
    start, end, (jump,) = parts("jump")
    require(6.45 < start <= 6.5 and abs(end - 9) < .1, f"The jump plays from {start} to {end} s")
    require(all(abs(tone - 880) <= 15 for tone in jump[4][2:-2]), f"The jump plays {jump[4]}")
    print("Player signed in to Navidrome, found its lists and a cover, and played an album in three forms as one stream of "
          f"{length:.0f} s without a gap and without its broken file. A jump to 6.5 s began at {start:.2f} s. "
          "Beside a Jellyfin, a search found songs of both, and they played one after the other.")


def settings():
    return {
        "ND_MUSICFOLDER": "/work/music", "ND_DATAFOLDER": "/work/data", "ND_ADDRESS": "127.0.0.1", "ND_PORT": "4533",
        "ND_DEVAUTOCREATEADMINPASSWORD": PASSWORD, "ND_ENABLEINSIGHTSCOLLECTOR": "false", "ND_ENABLEEXTERNALSERVICES": "false",
        # Nobody may notice the broken file before Player does.
        "ND_SCANNER_SCHEDULE": "0", "ND_SCANNER_WATCHERWAIT": "0",
    }


def main():
    player_music.make()
    player_pictures.paint("music/The Lanterns/The Tides/cover.jpg", (1000, 1000), "yellow", "black")
    Path("films").mkdir()
    with running("navidrome", ["/navidrome"], settings()), running("jellyfin", ["/stand-in", "films"]):
        prepare()
        subprocess.run(["/player"], input=PASSWORD + "\n", text=True, check=True, timeout=60)
    compare()


if __name__ == "__main__":
    main()
