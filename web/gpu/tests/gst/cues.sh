#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Run bash cues.sh [app/clip.mp4] inside a private project step. Generates
# synthetic media only. No playback, desktop, network or device access.
set -euo pipefail
umask 077
ulimit -c 0
export LC_ALL=C PYTHONDONTWRITEBYTECODE=1
unset FFREPORT
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
repo=$(realpath -e -- "$here/../../../..")
scratch=$(realpath -e -- "${TMPDIR:?Use the private project scratch wrapper.}")
[[ $# -le 1 && $(dirname -- "$scratch") == /var/tmp &&
   $(stat -c '%a:%u' "$scratch") == "700:$UID" ]] || exit 2
target=${1:-"$scratch/cues.mp4"}
folder=$(realpath -e -- "$(dirname -- "$target")")
out="$folder/$(basename -- "$target")"
[[ "$folder/" == "$scratch/"* && $out == *.mp4 && ! -e $out && ! -L $out ]] || exit 2

read -r sha bytes url < <(grep '/jellyfin-ffmpeg_' "$repo/tools/jellyfin.lock")
archive=$(realpath -e -- "${LUMO_SOURCES:-$repo/sources}/${url##*/}")
[[ -f $archive && $(stat -c %s "$archive") == "$bytes" ]] || exit 2
printf '%s  %s\n' "$sha" "$archive" | sha256sum --strict --check --quiet

work=$(mktemp -d "$scratch/cues.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
cd "$work"
bsdtar -xf "$archive" --no-same-owner ffmpeg ffprobe
python3 -BI - <<'PY'
from math import cos, pi, sin
from pathlib import Path
import struct

# Original test card in limited-range BT.709 I420. Read frame number
# 000..287 as nine bits at (64 + 24*i, 32), leftmost MSB, Y > 128.
# Each second's three-frame cue lights (48,90) or (272,90) at +0.5 s.
def box(x, y, w, h, luma, u=128, v=128):
    for plane, value, scale in ((Y, luma, 1), (U, u, 2), (V, v, 2)):
        row = bytes([value]) * (w // scale)
        for j in range(y // scale, (y + h) // scale):
            offset = (j * 320 + x) // scale
            plane[offset:offset + len(row)] = row


def number(x, digit):
    segments = ((6, 0, 32, 8), (36, 6, 8, 30), (36, 42, 8, 30), (6, 70, 32, 8),
                (0, 42, 8, 30), (0, 6, 8, 30), (6, 34, 32, 8))
    mask = (63, 6, 91, 79, 102, 109, 125, 7, 127, 111)[digit]
    for i, (dx, dy, width, height) in enumerate(segments):
        box(x + dx, 52 + dy, width, height, 227 if mask & (1 << i) else 43)


with open("card.yuv", "wb") as stream:
    for frame in range(288):
        Y = bytearray([30]) * (320 * 180)
        U, V = bytearray([134]) * (160 * 90), bytearray([125]) * (160 * 90)
        for x, y, color in ((0, 0, (74, 178, 142)), (288, 0, (119, 112, 187)),
                            (0, 148, (160, 156, 72)), (288, 148, (204, 65, 145))):
            box(x, y, 32, 32, *color)
        for i in range(9):
            box(56 + 24 * i, 24, 16, 16, 220 if frame & (256 >> i) else 53)
        for i, digit in enumerate(f"{frame:03}"):
            number(80 + i * 58, int(digit))
        second, step = divmod(frame, 24)
        for side in (0, 1):
            lit = 12 <= step < 15 and side == second % 2
            box(32 + 224 * side, 60, 32, 60, 227 if lit else 43)
        # A 24-position marker and a continuous bar expose skipped frames.
        for i in range(24):
            box(40 + i * 10, 142, 8, 10, 212 if i == step else 56)
        box(40, 162, 240, 4, 56)
        box(40, 162, 2 * ((frame + 1) * 120 // 288), 4, 160, 156, 72)
        stream.write(Y + U + V)

# Every picture spans exactly 2,000 stereo pairs. Left and right take
# turns sweeping 600..1200 Hz for 6,000 pairs. A 6 ms cosine ramp and
# a nominal peak of 56 / 32768 keep the cue quiet and limit clicks.
pcm = bytearray(12 * 48000 * 4)
for second in range(12):
    side = second % 2
    for j in range(6000):
        t = j / 48000
        ramp = (1 - cos(pi * min(j, 5999 - j, 288) / 288)) / 2
        cycles = (1200 * t - 2400 * t * t) if side else (600 * t + 2400 * t * t)
        sample = round(56 * ramp * sin(2 * pi * cycles))
        offset = (second * 48000 + 24000 + j) * 4 + side * 2
        struct.pack_into("<h", pcm, offset, sample)
Path("cue.pcm").write_bytes(pcm)
PY

./ffmpeg -nostdin -v error -cpuflags 0 -filter_threads 1 \
    -f rawvideo -pix_fmt yuv420p -video_size 320x180 -framerate 24 \
    -color_range tv -color_primaries bt709 -color_trc bt709 -colorspace bt709 -i card.yuv \
    -f s16le -ar 48000 -ac 2 -i cue.pcm -map 0:v:0 -map 1:a:0 \
    -pix_fmt yuv420p -color_range tv -color_primaries bt709 -color_trc bt709 -colorspace bt709 \
    -threads:v 1 -c:v libx264 -x264-params 'bframes=0:keyint=12:scenecut=0:asm=0:colorprim=bt709:transfer=bt709:colormatrix=bt709' \
    -qp 18 -preset veryfast -c:a aac -aac_ms 0 -b:a 96k \
    -movflags +faststart -map_metadata -1 clip.mp4

./ffprobe -v error -cpuflags 0 -show_streams -show_frames \
    -show_entries frame=media_type,pts,duration,nb_samples -of json clip.mp4 >frames.json
./ffmpeg -nostdin -v error -cpuflags 0 -threads 1 -i clip.mp4 \
    -map 0:v:0 -fps_mode passthrough -pix_fmt yuv420p -f rawvideo decoded.yuv \
    -map 0:a:0 -f s16le decoded.pcm
python3 -BI - <<'PY'
from array import array
from hashlib import sha256
import json
from math import log10, sqrt
from pathlib import Path
import struct
import sys

clip = Path("clip.mp4").read_bytes()
digest = sha256(clip).hexdigest()
assert len(clip) < 4_000_000 and digest == (
    "d7c8ec84780e2dbc6eed4698378438f1d061df88db41d9588ef21d4e54ab43d5")
probe = json.loads(Path("frames.json").read_text())
video, audio = probe["streams"]
assert all(stream["start_pts"] == 0 for stream in (video, audio))
assert dict(codec_name="h264", width=320, height=180, pix_fmt="yuv420p", color_range="tv",
            color_space="bt709", color_transfer="bt709", color_primaries="bt709",
            field_order="progressive", time_base="1/12288", duration_ts=147456,
            avg_frame_rate="24/1", has_b_frames=0).items() <= video.items()
assert dict(codec_name="aac", profile="LC", channels=2, channel_layout="stereo",
            sample_rate="48000", time_base="1/48000", duration_ts=576000).items() <= audio.items()
pictures = [f for f in probe["frames"] if f["media_type"] == "video"]
blocks = [f for f in probe["frames"] if f["media_type"] == "audio"]
assert [(f["pts"], f["duration"]) for f in pictures] == [(n * 512, 512) for n in range(288)]
assert [(f["pts"], f["duration"]) for f in blocks] == [
    (s, min(1024, 576000 - s)) for s in range(0, 576000, 1024)]

# Check the decoded image, including human-readable digits and the
# exact packet stream expected from the silent lab video sink.
tagged = sha256()
with open("decoded.yuv", "rb") as stream:
    for n in range(288):
        frame = stream.read(86400)
        assert len(frame) == 86400
        tagged.update(struct.pack("<4sHHBB", b"LWV1", 320, 180, 0, 0))
        tagged.update(frame)
        assert [frame[y * 320 + x] for y in (16, 164) for x in (16, 304)] == [74, 119, 160, 204]
        bits = [frame[32 * 320 + 64 + i * 24] > 128 for i in range(9)]
        assert sum(bit << (8 - i) for i, bit in enumerate(bits)) == n
        points = ((22, 4), (40, 20), (40, 56), (22, 74), (4, 56), (4, 20), (22, 38))
        for x, digit in zip((80, 138, 196), f"{n:03}"):
            mask = sum((frame[(52 + dy) * 320 + x + dx] > 128) << i
                       for i, (dx, dy) in enumerate(points))
            assert (63, 6, 91, 79, 102, 109, 125, 7, 127, 111).index(mask) == int(digit)
        for side, x in enumerate((48, 272)):
            assert (frame[90 * 320 + x] > 128) == (12 <= n % 24 < 15 and n // 24 % 2 == side)
    assert not stream.read(1)
assert tagged.hexdigest() == "01408e97e59228f5b4ca36b2ae43d31822fa2b955e5af171f3e87f583187cdfa"


def samples(path):
    values = array("h", Path(path).read_bytes())
    if sys.byteorder != "little":
        values.byteswap()
    return values


reference = samples("cue.pcm")
decoded = samples("decoded.pcm")
# The final AAC frame has 512 valid pairs. Raw decoders can include
# the other 512 pairs as padding. They must be silent.
assert len(reference) == 576000 * 2
assert len(decoded) in (len(reference), len(reference) + 1024)
assert not any(decoded[len(reference):])
for second in range(12):
    base = second * 96000
    active = slice(base + second % 2, base + 96000, 2)
    other = slice(base + 1 - second % 2, base + 96000, 2)
    actual, expected = decoded[active], reference[active]
    assert not any(decoded[other]) and 48 <= max(map(abs, actual)) <= 64
    # Allow 5 ms of compression ringing either side of each 125 ms cue.
    assert not any(actual[:23760]) and not any(actual[30240:])
    onset = next(i for i, value in enumerate(actual) if abs(value) >= 8)
    assert 24000 <= onset < 24144
    product = sum(a * b for a, b in zip(actual, expected))
    assert product / sqrt(sum(a*a for a in actual) * sum(b*b for b in expected)) > 0.99

peak = max(map(abs, decoded))
print(f"Checked 288 pictures, 12 alternating cues and silent intervals. Peak {20*log10(peak/32768):.2f} dBFS.")
print("LWV1 SHA-256", tagged.hexdigest())
print("MP4 SHA-256", digest)
PY
ln -T -- clip.mp4 "$out"
