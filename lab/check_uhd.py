# SPDX-License-Identifier: GPL-2.0-or-later
"""Inspect the actual latched virtual 10-bit video surface, before desktop conversion."""
import re
from time import monotonic

from check_helpers import require

# Independent rounded limited-range PQ code values for the nine neutral patches.
# 0, 0.005, 0.1, 1, 10, 100, 203, 400 and 1000 cd/m².
CODES = (64, 77, 119, 195, 327, 509, 573, 636, 723)


def levels(decoder, surface):
    meta = (surface.max_cll, surface.max_fall, surface.peak_nits, surface.black_10000ths)
    require(meta == (1000, 400, 1000, 50), f"Unexpected HDR10 metadata {meta}")
    samples = [decoder.sample(surface, 680 + i * 304, 1592) for i in range(len(CODES))]
    error = max(max(abs(y - code), abs(u - 512), abs(v - 512))
                for code, (y, u, v) in zip(CODES, samples))
    require(error <= 4, f"Incorrect 10-bit video levels {samples}")
    return error


def uhd(session, until, key, phone_sees):
    board, library, capture = session.board, session.library, session.capture
    edition = "Stream" if library.mbps == 40 else "Original"
    movie = library.media / "Blue Hour" / f"Blue Hour - {edition}.mp4"
    length = movie.stat().st_size
    require(board.decoder is not None and board.uhd is None, "Unexpected initial HDR state")
    start = len(board.log)
    session.recording.clear()
    begin = monotonic()
    key("ok")

    def playing():
        require(session.page not in ("LibraryError", "AppError", "PlayerError"), "HDR stream unavailable")
        return session.page == "Player" and capture.running and board.uhd is not None

    until(playing, "start HDR10 Direct Play", 28)
    opening = board.log[start:]
    require(f"LUMO Jellyfin Direct Play {length} bytes" in opening and
            "LUMO Jellyfin HEVC 2160p HDR10 AAC" in opening and "LUMO HLS" not in opening,
            "Unexpected source, transcode or SDR fallback")
    require(0 < sum(map(int, re.findall(r"LUMO MP4 page \d+ (\d+)", opening))) < length // 2,
            "Excessive buffering before the first picture")
    if library.mbps == 40:
        require("Original exceeds the 40 Mbps limit" in opening, "No explanation for the smaller HDR encode")
    print(f"4K HDR10 {edition}, {length / 1e6:.2f} Mbps at a {library.mbps} Mbps limit, "
          f"{monotonic() - begin:.2f} s to the first picture", flush=True)

    seen = {}
    info = False

    def finished():
        nonlocal info
        require(session.page not in ("LibraryError", "PlayerError", "AppError"), "HDR playback failed")
        if board.uhd:
            surface, _ = board.uhd
            if surface.frame not in seen:
                seen[surface.frame] = levels(board.decoder, surface)
            if not info and surface.frame >= 20 and not session.job:
                session.view.info.click()
                info = True
        return session.page == "Library" and not capture.running and board.uhd is None

    until(finished, "end of HDR10 movie and return to SDR", 25)
    log = board.log[start:]
    frames = [(int(n), int(t)) for n, t in re.findall(r"LUMO picture (\d+) (\d+)", log)]
    drift = max(abs(t / 1e3 - n * 1000 / 24) for n, t in frames)
    print(f"{len(frames)} guest pictures, {len(seen)} latched surfaces observed, "
          f"max PQ error {max(seen.values())} codes, max picture drift {drift:.2f} ms", flush=True)
    require(info and "LUMO waiting" not in log and "LUMO clip complete" in log, "Stalled HDR playback")
    require([n for n, _ in frames] == list(range(192)), "Missing or repeated guest picture")
    require(len(seen) >= 188 and min(seen) <= 1 and max(seen) >= 190, "Missing 10-bit surfaces on the display")
    require(drift < 1000 / 24, "HDR video drift exceeded one frame")
    require(not capture.lost and len(session.recording) == 800 and
            all(b.sequence == n for n, b in enumerate(session.recording, 1)), "Missing HDR soundtrack")
    phone_sees(lambda s: s["Blue Hour " + edition] == [0, True])
    print("Jellyfin confirmed the selected HDR10 edition. The virtual video plane cleared on exit.", flush=True)


def sustained(session, until, key, phone_sees):
    """Measure uninterrupted playback. Do not retain 30 minutes of raw sound."""
    from array import array
    from check_media import caption_panel

    board, capture = session.board, session.capture
    size = (session.library.media / "Blue Hour/Blue Hour - 2160p.mp4").stat().st_size
    require(board.decoder and board.uhd is None and size > 2**32, "Missing long HDR10 source or plane")
    session.recording.clear()
    board.trace.clear()
    begin = monotonic()
    key("ok")

    def playing():
        require(session.page not in ("LibraryError", "AppError", "PlayerError"), "HDR stream unavailable")
        return session.page == "Player" and capture.running and board.uhd is not None

    until(playing, "start long HDR10 movie", 30)
    start = monotonic()
    opening = board.trace.decode(errors="replace")
    require(f"LUMO Jellyfin Direct Play {size} bytes" in opening and
            "LUMO Jellyfin HEVC 2160p HDR10 AAC" in opening and "LUMO HLS" not in opening,
            "Unexpected stream selection")
    before = sum(map(int, re.findall(r"LUMO MP4 page \d+ (\d+)", opening)))
    require(0 < before < 32 * 2**20, "Excessive prebuffering")
    print(f"4K HDR10, {size:,} bytes, {size * 8 / 1.8e9:.2f} Mbps, {before:,} bytes at startup, "
          f"{start - begin:.2f} s to the first picture", flush=True)
    markers = {n + i for n in range(0, 43200, 192) for i in (12, 96, 180)}
    observed = {}
    flashes = set()
    chimes = set()
    times = array("Q")
    caption_requested = False
    caption_minutes = set()
    minute = 1

    def report():
        text = board.trace.decode(errors="replace")
        pages = [(int(n), int(ms)) for n, ms in re.findall(r"LUMO MP4 page (\d+) \d+ (\d+) ms", text)]
        frames = [(int(n), int(t)) for n, t in re.findall(r"LUMO picture (\d+) (\d+)", text)]
        if not pages or not frames:
            return
        dropped = frames[-1][0] + 1 - len(frames)
        queued = pages[-1][0] + 1 - len(times) / 100
        window = [ms for _, ms in pages[-60:]]
        offsets = [offset(n, t) for n, t in frames if n * 100 // 24 < len(times)]
        print(f"   {queued:.2f} s buffered   mean/max page {sum(window) / len(window):.0f}/{max(window)} ms"
              f"   {dropped} dropped   peak A/V {max(offsets, default=0) / 1000:.2f} ms", flush=True)

    def offset(n, t):
        # Compare against the beginning of the actual PCM block containing
        # the picture timestamp, including the fractional block offset.
        block, part = divmod(n * 100, 24)
        return abs(t - times[block] - part * 10000 / 24)

    def finished():
        nonlocal minute, caption_requested
        require(session.page not in ("LibraryError", "PlayerError", "AppError"), "HDR playback failed")
        for block in session.recording:
            if block.sequence != len(times) + 1:
                report()
                raise RuntimeError(f"Discontinuous audio, expected {len(times) + 1}, got {block.sequence}")
            if len(times) % 800 in (50, 400, 750) and max(array("h", block.data)) > 650:
                chimes.add(len(times) * 24 // 100)
            times.append(block.time_us)
        session.recording.clear()
        if board.uhd:
            surface, _ = board.uhd
            n = surface.frame
            if n not in observed:
                observed[n] = levels(board.decoder, surface)
                pulse, _, _ = board.decoder.sample(surface, 3472, 300)
                if pulse > 600:
                    flashes.add(n)
                if caption_panel(board, large=False):
                    caption_minutes.add(n // 1440)
            if not caption_requested and n >= 24 and not session.job:
                session.view.keys["up"].click()
                caption_requested = True
        if len(times) >= minute * 6000:
            print(f"{minute:02d}/30 min   {len(observed):,} surfaces   {len(times):,} audio blocks   "
                  f"{len(flashes)}/{len(chimes)} flashes/chimes   {len(caption_minutes)} min with captions   "
                  f"{board.trace.count(b'LUMO waiting')} stalls", flush=True)
            report()
            minute += 1
        return session.page == "Library" and not capture.running and board.uhd is None

    until(finished, "30 minutes of continuous 4K HDR10 playback", 1950)
    elapsed = monotonic() - start
    log = board.trace.decode(errors="replace")
    frames = [(int(n), int(t)) for n, t in re.findall(r"LUMO picture (\d+) (\d+)", log)]
    pages = [(int(n), int(off)) for n, off in re.findall(r"LUMO MP4 page (\d+) \d+ \d+ ms last offset (\d+)", log)]
    require(len(times) == 180000 and not capture.lost, "Missing audio blocks")
    require(frames and frames[0][0] == 0 and frames[-1][0] == 43199 and
            all(b > a for (a, _), (b, _) in zip(frames, frames[1:])), "Incorrect picture order")
    presented = dict(frames)
    errors = [offset(n, t) for n, t in frames]
    sync = [abs(presented[n] - times[n * 100 // 24]) for n in flashes & chimes & presented.keys()]
    print(f"{len(frames):,}/43,200 guest pictures, {len(frames) / elapsed:.4f} fps wall clock, "
          f"{len(observed):,} sampled, {len(times) * 480:,} stereo pairs, {len(sync)} sync markers, "
          f"max offset {max(errors) / 1000:.2f} ms, max marker offset {max(sync, default=0) / 1000:.2f} ms, "
          f"max PQ error {max(observed.values())} codes, last read {pages[-1][1]:,}", flush=True)
    require("LUMO waiting" not in log and "LUMO clip complete" in log, "Rebuffered or incomplete HDR playback")
    require([n for n, _ in pages] == list(range(1800)) and 2**32 < pages[-1][1] < size, "Missing MP4 pages")
    require(len(frames) > 43200 * 0.999, "Dropped at least 0.1% of guest pictures")
    require(len(observed) >= 43200 * 0.98 and caption_minutes == set(range(30)), "Incomplete scanout or captions")
    require(chimes == markers and flashes == markers.intersection(observed) and len(sync) >= 660,
            "Incorrect flash or chime pattern")
    require(max(errors) <= 1e6 / 24, "Picture and sound separated by more than one frame")
    phone_sees(lambda s: s["Blue Hour"] == [0, True])
    print("Jellyfin confirmed completion and the virtual display returned to SDR.", flush=True)
