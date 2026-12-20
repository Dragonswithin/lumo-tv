# SPDX-License-Identifier: GPL-2.0-or-later
"""The guest only sees one incompatible original in this Blue Hour case."""
from array import array
import re
import struct
from time import monotonic

from check_helpers import require


def converted(session, until, key, phone_sees):
    board, view, capture = session.board, session.view, session.capture
    start = len(board.log)
    session.recording.clear()
    begin = monotonic()
    key("ok")

    def running():
        require(session.page not in ("LibraryError", "AppError"), "Guest declined the conversion")
        return session.page == "Player" and capture.running

    until(running, "converted playback", 35)
    opening = board.log[start:]
    startup = monotonic() - begin
    require("LUMO HLS 4K HDR10 to 720p SDR 3 segments" in opening and
            "LUMO Jellyfin converted HLS" in opening and "LUMO Jellyfin Direct Play" not in opening,
            "Missing 4K conversion or false Direct Play label")
    require(0 < opening.count("LUMO HLS segment ") < 3, "Whole movie downloaded before playback")
    view.info.click()
    until(lambda: not session.job and struct.unpack_from("<I", board.osd, 4 * (416 * 1920 + 142))[0]
          == 0xff0c2233, "conversion explanation in Info")
    phone_sees(lambda state: state["transcoding"])
    print(f"4K HDR10 converted to 720p SDR, first playback in {startup:.2f} s, "
          "confirmed by Jellyfin and the guest decoder", flush=True)
    until(lambda: session.page == "Library" and not capture.running, "end of converted stream", 18)
    log = board.log[start:]
    require(re.findall(r"LUMO HLS segment (\d+) ", log) == ["1", "2", "3"], "Wrong HLS segment order")
    require("LUMO waiting" not in log and "LUMO clip complete" in log, "Stalled or incomplete playback")
    require([int(n) for n in re.findall(r"LUMO picture (\d+) ", log)] == list(range(192)),
            "Missing or repeated video frame after conversion")
    require(not capture.lost and len(session.recording) == 800 and
            all(b.sequence == i for i, b in enumerate(session.recording, 1)), "Missing converted audio")
    require(max(array("h", b"".join(b.data for b in session.recording))) > 100, "Silent converted soundtrack")
    phone_sees(lambda state: state["Blue Hour"] == [0, True] and not state["transcoding"])
    print("Played all three HLS segments, 192 frames and 384000 stereo pairs", flush=True)
