#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Makes lumo-desktop.bin from an image of the desktop. The TV installs it from a USB drive with
# System, Apps, Desktop in its menu.
#
#   desktop/package.sh IMAGE FOLDER
#
# FOLDER can be a mounted USB drive. A file of an earlier version there stays until the new one is
# whole and has been read back. The file is signed with the key of start/alone.sh, so a TV takes it
# only from its own owner. OWNER is ~/.local/share/lumo-tv/owner if it is not set. This program
# never makes a key.
#
# IMAGE has to be built from this checkout: the number of the interface comes from here.
# src/install/package.rs has the form of the file.
set -euo pipefail
umask 077
stop() { printf '%s\n' "$@" >&2; exit 1; }
[[ $# == 2 ]] || { sed -n '6,14p' "$0" >&2; exit 2; }

here=$(cd "$(dirname "$0")" && pwd)
owner=${OWNER:-${XDG_DATA_HOME:-$HOME/.local/share}/lumo-tv/owner}
image=$(realpath -e -- "$1")
folder=$(realpath -e -- "$2")
name=lumo-desktop.bin
magic='Lumo desktop 1\n\0'
# The size of the field with the stamp.
field=176

[[ -f $image && $(head -c 4 -- "$image") == hsqs ]] || stop "$1 is no squashfs image."
[[ -d $folder ]] || stop "$2 is no folder."
[[ ! -L $folder/$name && ( ! -e $folder/$name || -f $folder/$name ) ]] || stop "$name there is no file."
[[ -f $owner/owner.pem ]] || stop "The key that signs is missing in $owner."
if [[ -f $owner/lumo-first ]]; then
    # The TV has the public half at the end of this program.
    cmp -s <(tail -c 32 -- "$owner/lumo-first") \
        <(openssl pkey -in "$owner/owner.pem" -pubout -outform DER | tail -c 32) ||
        stop 'The TV knows another key than this one.'
fi
interface=$(sed -n 's/^pub const INTERFACE: u32 = \([0-9]*\);$/\1/p' "$here/src/store.rs")
[[ $interface =~ ^[0-9]+$ ]] || stop 'src/store.rs has no interface number.'

work=$(mktemp -d "${TMPDIR:-/var/tmp}/lumo-desktop-package.XXXXXXXX")
draft=
trap 'rm -rf -- "$work"; [[ -z $draft ]] || rm -f -- "$draft"' EXIT
sum=$(sha256sum < "$image")
printf 'interface %s\nbytes %s\nsha256 %s\n' "$interface" "$(stat -c %s -- "$image")" "${sum%% *}" \
    > "$work/stamp"
truncate -s "$field" "$work/stamp"
{ printf "$magic"; cat "$work/stamp"; } > "$work/signed"
openssl pkeyutl -sign -rawin -in "$work/signed" -inkey "$owner/owner.pem" -out "$work/signature"

draft=$(mktemp -- "$folder/.lumo-desktop.XXXXXXXX")
whole() { printf "$magic"; cat -- "$work/signature" "$work/stamp" "$image"; }
whole > "$draft"
sync -- "$draft"
whole | cmp -- - "$draft" || stop 'The copy is not what was written.'
mv -T -- "$draft" "$folder/$name"
draft=
sync -- "$folder"
echo "$name is ready, $(stat -c %s -- "$folder/$name") bytes. Unmount the drive before you pull it out."
