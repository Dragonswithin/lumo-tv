#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Called from lab.sh after verifying the two optional archives.
set -euo pipefail
work=$1
sources=$2
mkdir "$work"/{server,ffmpeg,run}
options=()
command=()
if [[ ${3:-} == tv || ${3:-} == hd || ${3:-} == transcode || ${3:-} == uhd || ${3:-} == uhd-long || ${3:-} == uhd-seek || ${3:-} == sender || ${3:-} == stream ]]; then
    mkdir "$work/link"
    options=(--bind "$work/link" /link --ro-bind "$PWD/m60/ui/first_light.py" /film.py
        --ro-bind "$PWD/lab/night_flight.py" /night_flight.py --ro-bind "$PWD/lab/blue_hour.py" /blue_hour.py
        --ro-bind "$PWD/m60/ui/first-light.srt" /first-light.srt --ro-bind "$PWD/lab/blue-hour.srt" /blue-hour.srt)
    command=("--$3")
elif [[ ${3:-} == player ]]; then
    app=$work/target/debug/examples/delivery
    if [[ ${4:-} =~ ^(discovery|service|change|interruption|seek|access|hub|captions)$ ]]; then app=$work/target/debug/lumo-player; fi
    options=(--ro-bind "$app" /player --ro-bind "$PWD/lab/player_service.py" /player_service.py
        --ro-bind "$PWD/lab/player_access.py" /player_access.py
        --ro-bind "$PWD/lab/player_library.py" /player_library.py
        --ro-bind "$PWD/lab/player_music.py" /player_music.py
        --ro-bind "$PWD/lab/player_books.py" /player_books.py
        --ro-bind "$PWD/lab/player_pictures.py" /player_pictures.py
        --ro-bind "$PWD/lab/player.py" /player_client.py --setenv LUMO_TEST_LIBRARY isolated
        --setenv LUMO_PLAYER_CHECK "${4:-server}")
    if [[ ${4:-} == interruption ]]; then
        case ${PLAYER_INTERRUPTION:-disconnect} in
            disconnect) ;;
            short) options+=(--setenv LUMO_PLAYER_CHECK short) ;;
            *) echo 'Choose PLAYER_INTERRUPTION=disconnect or short' >&2; exit 2 ;;
        esac
    fi
    if [[ ${4:-} == hub ]]; then
        case ${PLAYER_HUB:-visit} in
            visit) ;;
            return) options+=(--setenv LUMO_PLAYER_RETURN 1) ;;
            finish) options+=(--setenv LUMO_PLAYER_FINISH 1) ;;
            litefin)
                # Installation metadata alone. No Web runtime or login.
                appdir=$work/extra/web-apps/litefin
                mkdir -p "$work/extra/web" "$appdir/assets"
                printf '%064d' 1 > "$work/extra/web/installed"
                printf '%064d' 2 > "$appdir/digest"
                printf '%s' Litefin > "$appdir/title"
                touch "$appdir/online" "$work/marker"
                printf '{"format":1,"id":"litefin","title":"Litefin","online":true,"files":[["index.html",1,false,"%064d"]],"remember":"https://127.0.0.1:8920"}' 3 > "$appdir/receipt"
                options+=(--ro-bind "$work/extra" /data/lumo-extras --ro-bind "$work/marker" /system/bin/lumo-web
                    --setenv LUMO_PLAYER_LITEFIN 1) ;;
            *) echo 'Choose PLAYER_HUB=visit, return, litefin or finish' >&2; exit 2 ;;
        esac
    fi
    if [[ ${4:-} == discovery ]]; then
        case ${PLAYER_DISCOVERY:-direct} in
            direct) ;;
            alias) options+=(--setenv LUMO_DISCOVERY_ALIAS 1) ;;
            web) options+=(--setenv LUMO_DISCOVERY_WEB 1) ;;
            *) echo 'Choose PLAYER_DISCOVERY=direct, alias or web' >&2; exit 2 ;;
        esac
    fi
    if [[ ${4:-} == uhd ]]; then
        sample=$(realpath -e -- "${PLAYER_UHD:?Name the 40 second clear HEVC lab MP4}")
        [[ -f $sample && -r $sample ]] || exit 2
        options+=(--ro-bind "$sample" /sample.mp4)
    fi
    if [[ ${4:-} == hub || ${4:-} == captions ]]; then
        options+=(--ro-bind "$work/target/debug/lumo-hub" /hub --ro-bind "$work/base-test" /base-test)
    fi
    command=(--player)
fi
while read -r hash length url; do
    name=${url##*/}
    case "$name" in
        jellyfin_*) target=server ;;
        jellyfin-ffmpeg_*) target=ffmpeg ;;
        *) exit 1 ;;
    esac
    bsdtar -xf "$sources/$name" -C "$work/$target" --no-same-owner --no-same-permissions
done < tools/jellyfin.lock

# No host LAN, user directories, GPU, audio device, installed server or
# media folders. Even the account name inside the namespace is synthetic.
printf 'lumo:x:%s:%s:Lumo:/work:/bin/false\n' "$(id -u)" "$(id -g)" > "$work/passwd"
run=(bwrap --unshare-all)
if [[ ${3:-} == player && ${4:-} == discovery ]]; then
    # This one test needs a broadcast-capable interface. Create it in a
    # NEW network namespace with no physical links, peer or default route.
    # Drop the temporary capabilities before entering the file sandbox.
    run=(unshare --user --map-current-user --keep-caps --net -- bash -euc '
        ip link set lo up
        ip link add playerlab type dummy
        ip addr add 192.168.73.3/24 broadcast + dev playerlab
        ip link set playerlab up
        exec setpriv --ambient-caps=-all --inh-caps=-all "$@"
    ' lab bwrap --unshare-all --share-net)
fi
exec "${run[@]}" --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib /lib64 --symlink usr/bin /bin \
    --dev /dev --proc /proc --tmpfs /tmp --setenv HOME /work --setenv TMPDIR /work \
    --setenv PATH /ffmpeg:/usr/bin --setenv LC_ALL C.UTF-8 --setenv TZ UTC \
    --setenv OPENBLAS_NUM_THREADS 1 --setenv DOTNET_PROCESSOR_COUNT 6 --setenv DOTNET_EnableDiagnostics 0 \
    --ro-bind "$work/passwd" /etc/passwd --ro-bind "$work/server/jellyfin" /jellyfin \
    --ro-bind "$work/ffmpeg" /ffmpeg --ro-bind "$PWD/lab/jellyfin.py" /check.py \
    --ro-bind "$PWD/lab/delivery.py" /delivery.py --ro-bind "$PWD/lab/check_helpers.py" /check_helpers.py \
    "${options[@]}" --bind "$work/run" /work --chdir /work -- python3 -sB /check.py "${command[@]}"
