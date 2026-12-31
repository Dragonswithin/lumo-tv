#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Signs a file for the owner's TV and writes it onto a USB drive, for desktop/package.sh and web/drive.sh.
#
#   start/drive_file.sh NAME KIND TEXT FILE FOLDER
#
# FOLDER can be a mounted USB drive and gets NAME. A file of an earlier version there stays until the new
# one is whole and has been read back. KIND is the first line, 14 letters, and TEXT has the size and the
# SHA-256 of FILE. start/src/usb.rs has the form and checks it on the TV. The file is signed with the key of
# start/alone.sh, so a TV takes it only from its own owner. OWNER is ~/.local/share/lumo-tv/owner if it is
# not set. This program never makes a key.
set -euo pipefail
umask 077
stop() { printf '%s\n' "$@" >&2; exit 1; }
[[ $# == 5 ]] || { sed -n '5p' "$0" >&2; exit 2; }

name=$1 kind=$2 text=$3
file=$(realpath -e -- "$4")
folder=$(realpath -e -- "$5")
owner=${OWNER:-${XDG_DATA_HOME:-$HOME/.local/share}/lumo-tv/owner}
# The size of the field with the text.
field=176

[[ ${#kind} == 14 && ${#text} -lt $field ]] || stop 'The kind or the text has the wrong length.'
[[ -d $folder ]] || stop "$5 is no folder."
[[ ! -L $folder/$name && ( ! -e $folder/$name || -f $folder/$name ) ]] || stop "$name there is no file."
[[ -f $owner/owner.pem ]] || stop "The key that signs is missing in $owner."
if [[ -f $owner/lumo-first ]]; then
    # The TV has the public half at the end of this program.
    cmp -s <(tail -c 32 -- "$owner/lumo-first") \
        <(openssl pkey -in "$owner/owner.pem" -pubout -outform DER | tail -c 32) ||
        stop 'The TV knows another key than this one.'
fi

work=$(mktemp -d "${TMPDIR:-/var/tmp}/lumo-drive-file.XXXXXXXX")
draft=
trap 'rm -rf -- "$work"; [[ -z $draft ]] || rm -f -- "$draft"' EXIT
printf '%s\n' "$text" > "$work/text"
truncate -s "$field" "$work/text"
{ printf '%s\n\0' "$kind"; cat "$work/text"; } > "$work/signed"
openssl pkeyutl -sign -rawin -in "$work/signed" -inkey "$owner/owner.pem" -out "$work/signature"

draft=$(mktemp -- "$folder/.${name%.bin}.XXXXXXXX")
whole() { printf '%s\n\0' "$kind"; cat -- "$work/signature" "$work/text" "$file"; }
whole > "$draft"
sync -- "$draft"
whole | cmp -- - "$draft" || stop 'The copy is not what was written.'
mv -T -- "$draft" "$folder/$name"
draft=
sync -- "$folder"
echo "$name is ready, $(stat -c %s -- "$folder/$name") bytes. Unmount the drive before you pull it out."
