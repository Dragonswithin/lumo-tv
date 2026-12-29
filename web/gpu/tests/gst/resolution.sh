#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Guest transport test only. Reuse the first 72 numbered pictures from
# cues.sh at integer scale. No higher-detail content or playback test.
set -euo pipefail
umask 077
ulimit -c 0
export LC_ALL=C PYTHONDONTWRITEBYTECODE=1
unset FFREPORT
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
scratch=$(realpath -e -- "${TMPDIR:?Use private foreground scratch.}")
[[ $# == 2 && $1 =~ ^(320|640|1280|1920)$ && $2 == /*.mp4 &&
   $(dirname -- "$scratch") == /var/tmp && $(stat -c '%a:%u' "$scratch") == "700:$UID" ]] || exit 2
folder=$(realpath -e -- "$(dirname -- "$2")")
out="$folder/$(basename -- "$2")"
[[ "$folder/" == "$scratch/"* && ! -e $out && ! -L $out ]] || exit 2
work=$(mktemp -d "$scratch/scale.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

bash "$here/cues.sh" "$work/source.mp4" >/dev/null
repo=$(realpath -e -- "$here/../../../..")
read -r sha bytes url < <(grep '/jellyfin-ffmpeg_' "$repo/tools/jellyfin.lock")
archive=$(realpath -e -- "${LUMO_SOURCES:-$repo/sources}/${url##*/}")
[[ -f $archive && $(stat -c %s "$archive") == "$bytes" ]] || exit 2
printf '%s  %s\n' "$sha" "$archive" | sha256sum --strict --check --quiet
cd "$work"
bsdtar -xf "$archive" --no-same-owner ffmpeg ffprobe

# Copying AAC packets leaves 384 extra stereo pairs on the timeline.
# Encode the precise 3 s interval identically at every resolution.
ff=(./ffmpeg -nostdin -v error -cpuflags 0 -filter_threads 1 -threads 1)
"${ff[@]}" -i source.mp4 -t 3 -map 0:v:0 -map 0:a:0 \
    -vf "scale=$1:$(( $1 * 9 / 16 )):flags=neighbor+bitexact,setsar=1/1" \
    -pix_fmt yuv420p -color_range tv -color_primaries bt709 -color_trc bt709 -colorspace bt709 \
    -threads:v 1 -c:v libx264 -x264-params \
    'bframes=0:keyint=12:scenecut=0:asm=0:colorprim=bt709:transfer=bt709:colormatrix=bt709' \
    -qp 18 -preset veryfast -c:a aac -aac_ms 0 -b:a 96k \
    -movflags +faststart -map_metadata -1 clip.mp4
./ffprobe -v error -threads 1 -cpuflags 0 -show_streams -show_frames \
    -show_entries frame=media_type,pts,duration,width,height -of json clip.mp4 >frames.json
"${ff[@]}" -i clip.mp4 -map 0:v:0 -fps_mode passthrough \
    -vf scale=320:180:flags=neighbor+bitexact -pix_fmt yuv420p -f rawvideo card.yuv \
    -map 0:a:0 -f s16le cue.pcm
python3 -BI - "$1" <<'PY'
from hashlib import sha256
from pathlib import Path
import json
import sys

w = int(sys.argv[1])
h = w * 9 // 16
expected = {
    320: (42952, "c367382a51ec6c6588bd3c6220a12828bb9b206ce8e608930d59021146d65027"),
    640: (46025, "c3d051da5ea6a6fcf446d232c4c8c440b034caa9949a20a51f0b5ceb92c9e3a5"),
    1280: (64256, "abf931011289a83887e4a319703567ddcd95da40253f7e39b646368ae5509f4b"),
    1920: (111625, "7a7ba674830418a1749a3f7528c63b85dca6cf96d7ffff64d01f9a916ac5d329"),
}
clip = Path("clip.mp4").read_bytes()
assert (len(clip), sha256(clip).hexdigest()) == expected[w]
info = json.loads(Path("frames.json").read_text())
video, audio = info["streams"]
assert dict(codec_name="h264", width=w, height=h, pix_fmt="yuv420p", sample_aspect_ratio="1:1",
            field_order="progressive", color_range="tv", color_space="bt709", color_transfer="bt709",
            color_primaries="bt709", start_pts=0, time_base="1/12288", duration_ts=36864,
            avg_frame_rate="24/1", has_b_frames=0).items() <= video.items()
assert dict(codec_name="aac", profile="LC", channels=2, channel_layout="stereo",
            sample_rate="48000", start_pts=0, time_base="1/48000", duration_ts=144000).items() <= audio.items()
images = [f for f in info["frames"] if f["media_type"] == "video"]
sound = [f for f in info["frames"] if f["media_type"] == "audio"]
assert [(f["width"], f["height"], f["pts"], f["duration"]) for f in images] == [
    (w, h, n * 512, 512) for n in range(72)]
assert [(f["pts"], f["duration"]) for f in sound] == [
    (p, min(1024, 144000 - p)) for p in range(0, 144000, 1024)]
with open("card.yuv", "rb") as raw:
    for n in range(72):
        frame = raw.read(86400)
        assert len(frame) == 86400
        assert sum((frame[32 * 320 + 64 + i * 24] > 128) << (8 - i) for i in range(9)) == n
        for side, x in enumerate((48, 272)):
            assert (frame[90 * 320 + x] > 128) == (12 <= n % 24 < 15 and n // 24 % 2 == side)
    assert not raw.read(1)
# Identical reference stereo at all sizes. The optional final AAC
# padding lies outside the 144,000-pair presentation interval.
pcm = Path("cue.pcm").read_bytes()
assert len(pcm) in (576000, 577536) and not any(pcm[576000:])
assert sha256(pcm[:576000]).hexdigest() == "7cb958345bc956f88c097e326766c186b41d9e212cc2c7a713a3109858d206b4"
print(f"Verified {w}x{h}, 72 tagged frames, three alternating cues, {len(clip)} bytes.")
print("MP4 SHA-256", expected[w][1])
PY
ln -T -- clip.mp4 "$out"
