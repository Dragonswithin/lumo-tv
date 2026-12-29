#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# One four-minute MP4 with no playbin restarts, seeks or timestamp jumps.
# Keep the visible counter cyclic. The player and both clocks run continuously.
set -euo pipefail
umask 077
ulimit -c 0
export LC_ALL=C PYTHONDONTWRITEBYTECODE=1
unset FFREPORT
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
repo=$(realpath -e -- "$here/../..")
scratch=$(realpath -e -- "${TMPDIR:?Use project_step.py}")
[[ $# == 1 && $scratch == /var/tmp/project-step.* && $(dirname -- "$scratch") == /var/tmp &&
   $(stat -c '%a:%u' "$scratch") == "700:$UID" ]] || exit 2
out=$(realpath -e -- "$(dirname -- "$1")")/$(basename -- "$1")
[[ "$out" == "$scratch/"*.mp4 && ! -e $out && ! -L $out ]] || exit 2
work=$(mktemp -d "$scratch/drift.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
cd "$work"
bash "$here/../gpu/tests/gst/cues.sh" "$work/source.mp4"
read -r sha bytes url < <(grep '/jellyfin-ffmpeg_' "$repo/tools/jellyfin.lock")
archive=$(realpath -e -- "${LUMO_SOURCES:-$repo/sources}/${url##*/}")
[[ -f $archive && $(stat -c %s "$archive") == "$bytes" ]] || exit 2
printf '%s  %s\n' "$sha" "$archive" | sha256sum --strict --check --quiet
bsdtar -xf "$archive" --no-same-owner ffmpeg ffprobe
ff=(./ffmpeg -v error -nostdin -cpuflags 0 -threads 1 -filter_threads 1)
# Remove any decoder padding before repeating. Encode AAC just once,
# otherwise the encoder delay at every boundary would bias the clock test.
"${ff[@]}" -i source.mp4 -map 0:v:0 -c:v copy picture.mp4 \
    -map 0:a:0 -t 12 -f s16le stereo.pcm
[[ $(stat -c %s stereo.pcm) == 2304000 ]]
"${ff[@]}" -stream_loop 19 -i picture.mp4 -stream_loop 19 -ar 48000 -ac 2 -f s16le -i stereo.pcm \
    -map 0:v:0 -map 1:a:0 -c:v copy -c:a aac -threads:a 1 -aac_ms 0 -b:a 96k \
    -movflags +faststart -map_metadata -1 clip.mp4
for name in source clip; do
    ./ffprobe -v error -cpuflags 0 -show_packets -show_streams -show_data_hash sha256 \
        -show_entries 'packet=stream_index,pts,duration,data_hash:stream=index,time_base,duration_ts' \
        -of json "$name.mp4" >"$name.json"
done
"${ff[@]}" -i clip.mp4 -map 0:a:0 -f s16le check.pcm
python3 -BI - <<'PY'
from array import array
from hashlib import sha256
import json
from pathlib import Path
import sys

def packets(name):
    movie = json.loads(Path(name + ".json").read_text())
    v, a = movie["streams"]
    assert v["time_base"] == "1/12288" and a["time_base"] == "1/48000"
    return tuple([p for p in movie["packets"] if p["stream_index"] == s["index"]] for s in (v, a))

reference, _ = packets("source")
pictures, sound = packets("clip")
assert len(reference) == 288 and len(pictures) == 5760
for i, picture in enumerate(pictures):
    assert (picture["pts"], picture["duration"]) == (512*i, 512)
    assert picture["data_hash"] == reference[i % len(reference)]["data_hash"]
assert len(sound) == 11251
for i, packet in enumerate(sound, -1):
    assert (packet["pts"], packet["duration"]) == (1024*i, 1024)
with open("check.pcm", "rb") as audio:
    for second in range(240):
        block = array("h", audio.read(192000))
        if sys.byteorder != "little":
            block.byteswap()
        assert len(block) == 96000 and not any(block[1 - second % 2::2])
        active = block[second % 2::2]
        assert not any(active[:23760]) and not any(active[30240:])
        assert 42 <= max(map(abs, active)) <= 68
        assert 24000 <= next(i for i, x in enumerate(active) if abs(x) >= 8) < 24144
    assert not audio.read(1)
file = Path("clip.mp4").read_bytes()
assert len(file) == 3252160
assert sha256(file).hexdigest() == "44535d2a58daf4c0a2e703e90766694b9ac76f5425aba75e5b7d4104e9caf8cd"
print("Checked 5760 numbered pictures, 11520000 sample pairs and 240 alternating cues.")
print("Drift MP4 SHA-256", sha256(file).hexdigest())
PY
ln -T -- clip.mp4 "$out"
