#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Remux the offline cue card into one initialization and twelve media segments."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import struct
import subprocess
import tempfile

REPO = Path(__file__).resolve().parents[3]
MIME = 'video/mp4; codecs="avc1.64000c,mp4a.40.2"'
# Each consecutive pair is a half-open byte range. The first contains
# ftyp + moov. Each following range has one moof + mdat for both tracks.
OFFSETS = (0, 1283, 15775, 29499, 42991, 56391, 69740, 83176, 96369, 109822,
           123659, 137257, 150645, 164642)
DIGEST = "c8ac23b6f20d2e68ba7cd68f6cd530ae17b0685534760dff219c0385645dd153"
FFMPEG = ["./ffmpeg", "-nostdin", "-v", "error", "-cpuflags", "0", "-threads", "1"]


def build(work):
    subprocess.run(["bash", REPO / "web/gpu/tests/gst/cues.sh", work / "source.mp4"],
                   check=True, timeout=30)
    lock = (REPO / "tools/jellyfin.lock").read_text()
    [(digest, size, url)] = [line.split() for line in lock.splitlines() if "/jellyfin-ffmpeg_" in line]
    archive = Path(os.environ.get("LUMO_SOURCES", REPO / "sources")) / url.rsplit("/", 1)[1]
    assert archive.is_file() and archive.stat().st_size == int(size)
    with archive.open("rb") as file:
        assert hashlib.file_digest(file, "sha256").hexdigest() == digest
    subprocess.run(["bsdtar", "-xf", archive.resolve(), "--no-same-owner", "ffmpeg", "ffprobe"],
                   cwd=work, check=True, timeout=10)
    # Output-side -ss removes precisely the AAC encoder's discarded packet
    # at -1024 samples. No edit list or per-fragment timestamp adjustment.
    subprocess.run([*FFMPEG, "-i", "source.mp4", "-ss", "0", "-map", "0:v:0", "-map", "0:a:0",
                    "-c", "copy", "-movflags", "+frag_keyframe+default_base_moof+skip_trailer+empty_moov",
                    "-min_frag_duration", "1000000", "-avoid_negative_ts", "disabled",
                    "-use_editlist", "0", "-map_metadata", "-1", "mse.mp4"],
                   cwd=work, check=True, timeout=10)
    output = work / "mse.mp4"
    assert output.stat().st_size == OFFSETS[-1]
    assert hashlib.sha256(output.read_bytes()).hexdigest() == DIGEST
    return output


def probe(file):
    info = json.loads(subprocess.check_output([
        "./ffprobe", "-v", "error", "-cpuflags", "0", "-show_streams", "-show_packets",
        "-show_data_hash", "sha256", "-show_entries",
        "packet=stream_index,pts,dts,duration,pos,size,flags,data_hash:"
        "stream=index,codec_name,profile,level,width,height,pix_fmt,time_base,start_pts,"
        "duration_ts,channels,channel_layout,sample_rate,extradata_hash:stream_tags=", "-of", "json", file.name,
    ], cwd=file.parent, timeout=10))
    video, audio = info["streams"]
    assert (video["time_base"], video["start_pts"], video["duration_ts"]) == ("1/12288", 0, 147456)
    assert (audio["time_base"], audio["start_pts"], audio["duration_ts"]) == ("1/48000", 0, 576000)
    assert (audio["channels"], audio["channel_layout"], audio["sample_rate"]) == (2, "stereo", "48000")
    return info["streams"], [[p for p in info["packets"] if p["stream_index"] == i] for i in (0, 1)]


def check(output):
    source = output.with_name("source.mp4")
    original, expected = probe(source)
    streams, tracks = probe(output)
    assert streams == original
    primer = expected[1].pop(0)
    assert (primer["pts"], primer["duration"], primer["side_data_list"][0]["skip_samples"]) == (
        -1024, 1024, 1024)
    for actual, reference in zip(tracks, expected):
        # Only the byte positions and the interleaving can change.
        assert [p | {"pos": 0} for p in actual] == [p | {"pos": 0} for p in reference]
    video, audio = tracks
    assert len(video) == 288 and len(audio) == 563
    assert audio[-1]["pts"] + audio[-1]["duration"] == 576000
    data = output.read_bytes()
    for i, (start, end) in enumerate(zip(OFFSETS, OFFSETS[1:])):
        first, second = (b"moof", b"mdat") if i else (b"ftyp", b"moov")
        length, tag = struct.unpack_from(">I4s", data, start)
        assert tag == first and 8 <= length <= end - start - 8
        mid = start + length
        assert struct.unpack_from(">I4s", data, mid) == (end - mid, second)
        if i:
            runs = [[p for p in t if mid + 8 <= int(p["pos"]) < end] for t in tracks]
            pictures, samples = runs
            assert len(pictures) == 24 and pictures[0]["flags"].startswith("K")
            assert pictures[0]["pts"] == (i - 1) * 12288
            # AAC packets straddle some one-second video boundaries.
            assert 0 <= samples[0]["pts"] - (i - 1) * 48000 < 1024
            assert sum(int(p["size"]) for run in runs for p in run) == end - mid - 8
    # cues.sh has checked all 288 frame numbers, the side of each flash
    # and every chirp. Compare the entire decoded result, including the
    # final silent half packet that the raw AAC decoder can expose.
    for file in (source, output):
        subprocess.run([*FFMPEG, "-i", file.name, "-map", "0:v:0", "-fps_mode", "passthrough",
                        "-pix_fmt", "yuv420p", "-f", "rawvideo", file.stem + ".yuv",
                        "-map", "0:a:0", "-f", "s16le", file.stem + ".pcm"],
                       cwd=file.parent, check=True, timeout=10)
    for suffix, size in ((".yuv", 288 * 86400), (".pcm", 576512 * 4)):
        a, b = source.with_suffix(suffix), output.with_suffix(suffix)
        assert a.stat().st_size == b.stat().st_size == size
        with a.open("rb") as left, b.open("rb") as right:
            assert hashlib.file_digest(left, "sha256").digest() == hashlib.file_digest(right, "sha256").digest()
    print("Checked 12 fragments, 288 pictures and 576000 presented stereo pairs.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, nargs="?")
    parser.add_argument("--check", action="store_true", help="verify packets and decoded samples")
    args = parser.parse_args()
    if not args.output and not args.check:
        parser.error("supply an output .mp4 or --check")
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (not __debug__ or scratch.parent != Path("/var/tmp") or not scratch.name.startswith("project-step.")
            or scratch.stat().st_uid != os.getuid() or stat.S_IMODE(scratch.stat().st_mode) != 0o700):
        raise SystemExit("Use a private foreground project step and Python assertions.")
    if args.output:
        target = args.output.parent.resolve(strict=True) / args.output.name
        if (scratch not in target.parents or target.suffix != ".mp4"
                or target.exists() or target.is_symlink()):
            raise SystemExit("Expected a new MP4 in private scratch.")
    os.umask(0o077)
    os.environ.pop("FFREPORT", None)
    with tempfile.TemporaryDirectory(dir=scratch) as directory:
        output = build(Path(directory))
        if args.check:
            check(output)
        if args.output:
            os.link(output, target)
    print(MIME)
    print("MSE byte offsets", json.dumps(OFFSETS))
    print("MSE SHA-256", DIGEST)


if __name__ == "__main__":
    main()
