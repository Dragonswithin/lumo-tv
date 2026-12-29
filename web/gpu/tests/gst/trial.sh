#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# One closed, synthetic MP4. Make only a lab tree in a foreground scratch
# step. Neither this tree nor its controller belongs in a release.
set -euo pipefail
umask 077
ulimit -c 0
export LC_ALL=C PYTHONDONTWRITEBYTECODE=1
unset FFREPORT
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
web=$(realpath -e "$here/../../..")
scratch=$(realpath -e "--" "${TMPDIR:?Use the private project scratch wrapper.}")
normal=$(pwd -P)
[[ $(dirname -- "$scratch") == /var/tmp && $(stat -c '%a:%u' "$scratch") == "700:$UID" &&
   "$normal/" == "$scratch/"* && -f "$normal/payload/gpu/renderer" ]] || exit 2
mode=${1:-}
loopback=false
if [[ $mode == platform-clock-litefin-https || $mode == platform-clock-litefin-stream ||
      $mode == platform-clock-litefin-info ]]; then
    loopback=true
fi
# Keep the same fixture for both sink selection routes. Only external
# uses a media hook. Autoplug uses the ordinary SDK. Platform uses the
# same autoplug path on the local ARM build without the media hook.
sample=${mode#*-}
tracks=false
if [[ $mode == platform-preview-* || $mode == platform-tracks-* || $mode == platform-clock-* ]]; then
    sample=${sample#*-}
    case "$mode" in
        platform-clock-captions|platform-clock-drift|platform-clock-range|platform-clock-mse|platform-clock-mse-managed|\
        platform-clock-mse-delay|platform-clock-mse-refill|platform-clock-mse-timeout) sample=cues ;;
    esac
    if [[ $mode == platform-clock-litefin-direct ]] || $loopback; then
        sample=litefin-ui
    fi
    [[ $sample == cues || $sample == litefin-ui || $sample == size ]] || exit 2
    tracks=true
fi
case "$mode" in
    control) options=(-DLUMO_MEDIA_CONTROL) ;;
    sink) options=() ;;
    diagnostic) options=(-DLUMO_MEDIA_LOG) ;;
    timed) options=(-DLUMO_TIMED_AUDIO) ;;
    external) options=(-DLUMO_MEDIA_EXTERNAL) ;;
    external-timed) options=(-DLUMO_MEDIA_EXTERNAL -DLUMO_TIMED_AUDIO) ;;
    external-*|autoplug-*|platform-*)
        case "$sample" in
            ahead|cues|pcm|controls|size|litefin|litefin-pcm|litefin-ui|litefin-ui-pcm|\
            litefin-seek|litefin-ui-seek) ;;
            *) echo "Unknown private playback fixture." >&2; exit 2 ;;
        esac
        options=(-DLUMO_TIMED_AUDIO -DLUMO_AUDIO_AHEAD)
        if [[ $mode == external-* ]]; then
            options+=(-DLUMO_MEDIA_EXTERNAL)
        else
            options+=(-DLUMO_MEDIA_AUTOPLUG)
        fi
        if [[ $sample == litefin* ]]; then options+=(-DLUMO_LITEFIN_TEST); fi
        if [[ $sample == litefin-ui* ]]; then options+=(-DLUMO_PLAYER_CONTROLS); fi
        if [[ $sample == *-seek ]]; then options+=(-DLUMO_PCM_TEST -DLUMO_LITEFIN_SEEK); fi
        if [[ $sample == controls ]]; then options+=(-DLUMO_PCM_TEST -DLUMO_PCM_CONTROLS); fi
        if [[ $sample == pcm || $sample == *-pcm ]]; then options+=(-DLUMO_PCM_TEST); fi ;;
    *) echo "Unknown private window experiment." >&2; exit 2 ;;
esac
audio_lib=()
if $tracks; then
    # The two pid namespaces share a visit-private directory. Never
    # publish this experiment to a network or credential-enabled viewer.
    options+=(-DLUMO_MEDIA_TRACKS -DLUMO_ONE_WEB_NAMESPACE)
    if [[ $mode == platform-preview-* ]]; then options+=(-DLUMO_TRACK_PREVIEW); fi
    if [[ $mode == platform-clock-* ]]; then
        options+=(-DLUMO_MEDIA_CLOCK)
        if [[ $mode == platform-clock-captions ]]; then
            options+=(-DLUMO_CAPTION_TEST -DLUMO_PLAYER_CONTROLS)
            case "${LUMO_CAPTION_WAIT_MS-0}" in
                0) ;;
                125) options+=(-DLUMO_CAPTION_COALESCE) ;;
                *) echo "Choose 0 or 125 ms for the subtitle comparison." >&2; exit 2 ;;
            esac
        fi
        if [[ $mode == platform-clock-range || $mode == platform-clock-litefin-direct ]] || $loopback; then
            options+=(-DLUMO_MEDIA_RANGE)
        fi
        if [[ $mode == platform-clock-litefin-stream || $mode == platform-clock-litefin-info ]]; then
            options+=(-DLUMO_LAB_STREAM)
        fi
        # Compare the same clip at different presentation leads. Keep
        # this private offset out of the playback policy and WPE itself.
        lead=${LUMO_VIDEO_LEAD_MS:-0}
        [[ $lead =~ ^([0-9]|[123][0-9]|40)$ ]] || exit 2
        options+=("-DLUMO_VIDEO_LEAD_MS=$lead")
        audio_lib=(-lgstaudio-1.0)
    fi
fi
python3 -BI "$here/build.py" --check
out="$scratch/media-$1"
[[ ! -e $out && ! -L $out ]] || exit 2
work=$(mktemp -d "$scratch/movie.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
cd "$work"
mkdir test
cp -a --reflink=auto "$normal/payload" test/
cp -a "$scratch/gst/payload/foreground/." test/payload/foreground/
v=arm-linux-gnueabihf
root=$scratch/gst/sysroot
p=$root/usr/lib/$v
h=$root/usr/include
cc=(clang --target="$v" -mcpu=cortex-a9 -mfpu=neon -mfloat-abi=hard
    --sysroot="$root" --gcc-toolchain="$root/usr" -fuse-ld=lld
    -std=gnu11 -Os -ffunction-sections -fstack-protector-strong
    -D_FORTIFY_SOURCE=2 -Wl,--gc-sections,-z,relro,-z,now,-z,noexecstack
    -s -Wall -Wextra -Werror -Wno-unused-parameter)
testflags=(-DLUMO_MEDIA_TEST "${options[@]}" -fPIE)
glib=(-I"$h/glib-2.0" -I"$p/glib-2.0/include" -L"$p" -Wl,-rpath-link,"$p")
sink="$here/sinks/lumolab.c"
plugin="test/payload/foreground/usr/lib/$v/gstreamer-1.0/libgstlumolab.so"
if $tracks; then
    sink="$web/media/sink/lumomedia.c"
    [[ ! -e $plugin ]]
    plugin="${plugin%/*}/libgstlumomedia.so"
fi
"${cc[@]}" "${options[@]}" -fPIC -shared -Wl,-z,defs "${glib[@]}" -I"$h/gstreamer-1.0" \
    "$sink" -o "$plugin" -lgstvideo-1.0 -lgstbase-1.0 -lgstreamer-1.0 \
    "${audio_lib[@]}" -lgobject-2.0 -lglib-2.0
chmod 644 "$plugin"
launcher=("$web/runtime/launch.c")
if $loopback; then
    python3 -BI "$web/media/loopback/prepare.py"
    launcher=(-iquote "$web/runtime" -iquote "$web/media/loopback" fixture-launch.c)
fi
"${cc[@]}" "${testflags[@]}" -static "${launcher[@]}" "$web/runtime/filter.c" \
    -o test/payload/launch -lseccomp
if [[ $sample == litefin* ]]; then
    python3 -BI -c 'import json, sys; print(json.dumps(sys.stdin.read()))' \
        <"$here/player.js" >player.h
fi
"${cc[@]}" "${testflags[@]}" -pie "${glib[@]}" -I"$normal" -I"$work" \
    -I"$h/wpe-1.0" -I"$h/wpe-webkit-2.0" -I"$h/wpe-webkit-2.0/wpe-platform" \
    -I"$h/libsoup-3.0" -Wl,-rpath-link,"$normal/mini/usr/lib/$v" \
    "$web/runtime/view.c" -o test/payload/foreground/view \
    -lWPEWebKit-2.0 -lgobject-2.0 -lglib-2.0 -lgio-2.0 -lsoup-3.0
chmod 755 test/payload/{launch,foreground/view}
if [[ "$1" == external* ]]; then
    python3 -BI "$here/engine.py"
elif [[ $mode == platform-* ]]; then
    python3 -BI "$here/engine.py" --platform
elif [[ $mode == autoplug-* ]]; then
    # A passing run must be reproducible without the external sink patch.
    sdk="$normal/sysroot/usr/lib/$v"
    for file in libWPEWebKit-2.0.so.1 wpe-webkit-2.0/injected-bundle/libWPEInjectedBundle.so; do
        cmp "$sdk/$file" "test/payload/foreground/usr/lib/$v/$file"
    done
    for file in WPEWebProcess WPENetworkProcess; do
        cmp "$sdk/wpe-webkit-2.0/$file" "test/payload/child-bin/$file"
    done
    echo "Verified ordinary WPE library, bundle and both child processes."
fi

mkdir app
cp "$here/index.html" app/
if [[ $sample == litefin* ]]; then
    fixture=(--tv --play)
    if [[ $mode == platform-clock-litefin-direct ]]; then fixture+=(--direct); fi
    if $loopback; then fixture+=(--direct --loopback); fi
    if [[ $mode == platform-clock-litefin-info ]]; then fixture+=(--playback-info); fi
    python3 -BI "$here/../litefin/build.py" "${fixture[@]}" \
        "$scratch/Litefin-2.12.0-webOS-Modern.ipk" test/fixture.lwa
elif [[ $mode == platform-clock-mse* ]]; then
    control=control
    if [[ $mode != platform-clock-mse ]]; then control=${mode#platform-clock-mse-}; fi
    sed "s/data-test=\"control\"/data-test=\"$control\"/" "$web/media/mse/index.html" >app/index.html
    grep -Fq "data-test=\"$control\"" app/index.html
    cp "$web/media/mse/buffer.js" app/
    python3 -BI "$web/media/mse/build.py" "$PWD/app/clip.mp4"
elif [[ $mode == platform-clock-drift || $mode == platform-clock-range ]]; then
    if [[ $mode == platform-clock-range ]]; then
        cp "$web/media/range/index.html" app/
    fi
    bash "$web/media/drift.sh" "$PWD/app/clip.mp4"
elif [[ $sample == size ]]; then
    bash "$here/resolution.sh" "${LUMO_PATTERN_WIDTH:?Choose 320, 640, 1280 or 1920}" "$PWD/app/clip.mp4"
elif [[ $sample == cues || $sample == pcm || $sample == controls ]]; then
    if [[ $mode == platform-clock-captions ]]; then
        cp "$here/captions.js" app/
        sed -i 's|</html>|<script src="captions.js"></script></html>|' app/index.html
        grep -Fq 'src="captions.js"' app/index.html
    fi
    if [[ $sample == controls ]]; then
        cp "$here/controls.js" app/
        echo '<script src="controls.js"></script>' >>app/index.html
    fi
    bash "$here/cues.sh" app/clip.mp4
else
    read -r sha bytes url < <(grep '/jellyfin-ffmpeg_' "$web/../tools/jellyfin.lock")
    archive="${LUMO_SOURCES:-$web/../sources}/${url##*/}"
    [[ $(stat -Lc %s "$archive") == "$bytes" ]]
    printf '%s  %s\n' "$sha" "$archive" | sha256sum --check --quiet
    bsdtar -xf "$archive" --no-same-owner ffmpeg
    ./ffmpeg -nostdin -v error -cpuflags 0 -filter_threads 1 \
        -f lavfi -i 'testsrc2=size=320x180:rate=24:duration=3' \
        -f lavfi -i 'sine=frequency=440:sample_rate=48000:duration=3' \
        -vf 'scale=in_color_matrix=bt601:out_color_matrix=bt709:flags=bitexact+accurate_rnd' \
        -pix_fmt yuv420p -color_range tv -color_primaries bt709 -color_trc bt709 -colorspace bt709 \
        -threads:v 1 -c:v libx264 -x264-params 'bframes=0:keyint=12:scenecut=0:asm=0' \
        -qp 18 -preset veryfast -af 'volume=0.015625' -ac 2 -c:a aac -b:a 96k \
        -movflags +faststart -map_metadata -1 app/clip.mp4
    echo "95b7b4cb646f74b968d2aba81e36377976f3e90652c3eb2878c227f361b2a4ee  app/clip.mp4" |
        sha256sum -c --strict --quiet
fi
if [[ $sample != litefin* ]]; then
    python3 -BI "$web/pack.py" app film-lab "Video check" test/fixture.lwa
    sha256sum app/clip.mp4
fi
sha256sum test/fixture.lwa |cut -d' ' -f1 >test/sum
cd test
PYTHONPATH="$web" python3 -BP -c 'import stage;stage.pack(3)'
rm engine.bin
cd ..
mv test "$out"
echo "Guest fixture only. Compile a temporary controller against media-$1/engine.json."
