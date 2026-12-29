#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Called from base.sh for `make check-player-navidrome` after verifying the optional archive.
# lab/navidrome.py runs in a namespace without any network, with a disposable server, the client from
# player/examples/delivery and the stand-in for Jellyfin. FFmpeg is the one of this computer.
set -euo pipefail
work=$1
sources=$2
mkdir "$work"/{server,run}
read -r _ _ url < tools/navidrome.lock
bsdtar -xf "$sources/${url##*/}" -C "$work/server" --no-same-owner --no-same-permissions navidrome

# No host LAN, user directories, installed server or music. Even the account name is synthetic.
printf 'lumo:x:%s:%s:Lumo:/work:/bin/false\n' "$(id -u)" "$(id -g)" > "$work/passwd"
exec bwrap --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib /lib64 --symlink usr/bin /bin \
    --dev /dev --proc /proc --tmpfs /tmp --setenv HOME /work --setenv TMPDIR /work \
    --setenv PATH /usr/bin --setenv LC_ALL C.UTF-8 --setenv TZ UTC \
    --setenv LUMO_TEST_LIBRARY isolated --setenv LUMO_PLAYER_CHECK navidrome \
    --ro-bind "$work/passwd" /etc/passwd --ro-bind "$work/server/navidrome" /navidrome \
    --ro-bind "$work/target/debug/examples/delivery" /player \
    --ro-bind "$work/target/debug/examples/server" /stand-in \
    --ro-bind "$PWD/lab/navidrome.py" /check.py --ro-bind "$PWD/lab/player_music.py" /player_music.py \
    --ro-bind "$PWD/lab/player_pictures.py" /player_pictures.py \
    --ro-bind "$PWD/lab/check_helpers.py" /check_helpers.py \
    --bind "$work/run" /work --chdir /work -- python3 -sB /check.py
