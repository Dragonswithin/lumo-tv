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
exec bwrap --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib /lib64 --symlink usr/bin /bin \
    --dev /dev --proc /proc --tmpfs /tmp --setenv HOME /work --setenv TMPDIR /work \
    --setenv PATH /ffmpeg:/usr/bin --setenv LC_ALL C.UTF-8 --setenv TZ UTC \
    --setenv OPENBLAS_NUM_THREADS 1 --setenv DOTNET_PROCESSOR_COUNT 6 --setenv DOTNET_EnableDiagnostics 0 \
    --ro-bind "$work/passwd" /etc/passwd --ro-bind "$work/server/jellyfin" /jellyfin \
    --ro-bind "$work/ffmpeg" /ffmpeg --ro-bind "$PWD/lab/jellyfin.py" /check.py \
    --ro-bind "$PWD/lab/delivery.py" /delivery.py --ro-bind "$PWD/lab/check_helpers.py" /check_helpers.py \
    "${options[@]}" --bind "$work/run" /work --chdir /work -- python3 -sB /check.py "${command[@]}"
