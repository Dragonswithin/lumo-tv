# SPDX-License-Identifier: GPL-2.0-or-later
"""Write a local receiver test page with a clip or a one-picture-per-second slide show.

The clip is H.264. With --code or CAST_CODE it is HEVC, VP9 or VP8, for the other ways into the TV's decoder.
"""

import argparse
import base64
import json
import os
from pathlib import Path
import subprocess
import tempfile

# What clip.html calls its clip.
AVC = 'video/mp4; codecs="avc1.640028"'
FRAGMENTS = ("-movflags", "frag_keyframe+empty_moov+default_base_moof")


def coding(code, b_frames):
    """The name of a segment, what the page has to call it, and the encoder's options."""
    if code == "hevc":
        # 10 bits, as films have them.
        return "part.mp4", 'video/mp4; codecs="hvc1.2.4.L123.90"', (
            "-c:v", "libx265", "-preset", "veryfast", "-crf", "27", "-pix_fmt", "yuv420p10le",
            "-x265-params", f"keyint=30:min-keyint=30:bframes={b_frames}:log-level=error",
            "-tag:v", "hvc1", *FRAGMENTS,
        )
    if code == "vp9":
        # Hidden pictures share a packet with shown ones, as in the streams of YouTube.
        return "part.webm", 'video/webm; codecs="vp9"', (
            "-c:v", "libvpx-vp9", "-cpu-used", "5", "-row-mt", "1", "-threads", "4", "-b:v", "0", "-crf", "36",
            "-g", "30", "-lag-in-frames", "16", "-auto-alt-ref", "1", "-pix_fmt", "yuv420p",
        )
    if code == "vp8":
        # Its hidden pictures have packets of their own.
        return "part.webm", 'video/webm; codecs="vp8"', (
            "-c:v", "libvpx", "-cpu-used", "5", "-threads", "4", "-b:v", "6M", "-crf", "20",
            "-g", "30", "-lag-in-frames", "16", "-auto-alt-ref", "1", "-pix_fmt", "yuv420p",
        )
    return "part.mp4", AVC, (
        "-c:v", "libx264", "-threads", "4", "-profile:v", "high", "-level:v", "4.0", "-preset", "veryfast",
        "-crf", "27", "-bf", str(b_frames), "-g", "30", "-pix_fmt", "yuv420p", *FRAGMENTS,
    )


def segment(name, source, *encoding):
    # Let the muxer finish the container, including its duration, before
    # giving MediaSource a complete segment. Only the page reads these bytes.
    with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR", "/var/tmp")) as folder:
        path = Path(folder, name)
        encode = ["ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i", source, *encoding]
        if "libvpx" in encoding:
            # It makes hidden pictures only in the second of two passes.
            log = ("-passlogfile", str(Path(folder, "first")))
            subprocess.run([*encode, *log, "-pass", "1", "-f", "null", "-"], check=True)
            encode += (*log, "-pass", "2")
        subprocess.run([*encode, str(path)], check=True)
        return base64.b64encode(path.read_bytes()).decode("ascii")


def counter(start):
    """A visible binary frame number with white and black guard cells."""
    # Eight cells across the middle half of the image. A 320-pixel panel
    # capture can still read each bit well away from compression edges.
    rect = "y=ih*3/4:w=iw/16:h=ih/12:t=fill"
    boxes = ["drawbox=x=iw*3/16:y=ih*3/4:w=iw*10/16:h=ih/12:c=black:t=fill",
             f"drawbox=x=iw*3/16:{rect}:c=white"]
    for bit in range(8):
        on = f"mod(floor((n+{start})/{1 << bit}),2)"
        boxes.append(f"drawbox=x=iw*{4+bit}/16:{rect}:c=white:enable='{on}'")
    return ",".join(boxes)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("test", choices=["play", "seek", "mute", "pause", "again", "audio", "silent", "sparse", "anamorphic", "append", "small", "pan", "shade"])
    parser.add_argument("--bass", action="store_true", help="50 Hz on the left for the speaker filter check")
    parser.add_argument("--cue", action="store_true", help="change the right tone at the 1080p transition")
    parser.add_argument("--b-frames", action="store_true", help="allow two B-frames between references")
    parser.add_argument("--counter", action="store_true", help="label each encoded picture on the panel")
    parser.add_argument("--code", choices=["h264", "hevc", "vp9", "vp8"], default=os.environ.get("CAST_CODE") or "h264",
                        help="the clip's code, else that in CAST_CODE")
    args = parser.parse_args()
    video = []
    sparse = args.test == "sparse"
    b_frames = 2 if args.b_frames and not sparse else 0
    name, kind, encoder = coding(args.code, b_frames)
    # A longer, two-part stream reaches well past six seconds and still
    # fits all its frame numbers in the eight visible counter cells.
    frames = 120 if args.test == "append" else 75
    split = frames / 30
    if args.test != "audio":
        sizes = ("640x360",) if sparse else ("1280x720", "1920x1080")
        # Each 4:3 coded picture becomes 16:9 on display. The numbering must
        # still reach the same locations on the panel as in the square-pixel clip.
        if args.test == "anamorphic":
            sizes = ("960x720", "1440x1080")
        # Two small square-pixel streams. At 854 columns the last
        # 22 samples sit outside the last complete 32-column block.
        if args.test == "small":
            sizes = ("640x360", "854x480")
        for index, size in enumerate(sizes):
            # Move the background by 1/320 of its width per frame. This
            # shifts the color bars by four or six pixels and makes
            # changes span most rows. Keep the number strip stationary.
            chain = ["scroll=horizontal=0.003125"] if args.test in ("pan", "shade") else []
            if args.counter:
                chain.append(counter(1 + frames * index))
            if args.test == "anamorphic":
                chain.append("setsar=4/3")
            filters = ["-vf", ",".join(chain)] if chain else []
            video.append(segment(
                name, f"testsrc2=size={size}:rate={1 if sparse else 30}", *filters,
                "-frames:v", "8" if sparse else str(frames), "-an", *encoder,
            ))
    left = 50 if args.bass else 400
    # With two B-frames the first picture in each MP4 is due two frames
    # after the segment boundary (checked with ffprobe). VP9 and VP8 have none.
    # Both tones meet at a zero crossing in either case.
    cue = split + (2 / 30 if args.b_frames and args.code not in ("vp9", "vp8") else 0)
    right = rf"(600+300*gte(t\,{cue}))" if args.cue else "600"
    audio = None if sparse or args.test == "silent" else segment(
        "sound.webm",
        f"aevalsrc=0.034*sin(2*PI*{left}*t)|0.034*sin(2*PI*{right}*t):s=48000",
        "-t", str(2 * split), "-c:a", "libopus", "-b:a", "128k",
    )
    page = Path(__file__).with_name("clip.html").read_text(encoding="utf-8")
    # Leave the other fixture pages byte-for-byte unchanged.
    if args.test != "shade":
        page = page.partition("<!-- shade -->")[0]
    assert page.count(AVC) == 1
    page = page.replace(AVC, kind)
    assets = json.dumps(dict(test=args.test, video=video, audio=audio, split=split))
    print(page.replace("/* clip */ null", assets))


if __name__ == "__main__":
    main()
