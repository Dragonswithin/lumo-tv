#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Makes lumo-desktop.bin from an image of the desktop. The TV installs it from a USB drive with
# System, Apps, Desktop in its menu.
#
#   desktop/package.sh IMAGE FOLDER
#
# FOLDER can be a mounted USB drive. start/drive_file.sh signs and writes the file, so a TV takes it
# only from its own owner. OWNER is ~/.local/share/lumo-tv/owner if it is not set.
#
# IMAGE has to be built from this checkout: the number of the interface comes from here.
# ../start/src/usb.rs has the form of the file.
set -euo pipefail
stop() { printf '%s\n' "$@" >&2; exit 1; }
[[ $# == 2 ]] || { sed -n '6,12p' "$0" >&2; exit 2; }

here=$(cd "$(dirname "$0")" && pwd)
image=$(realpath -e -- "$1")
[[ -f $image && $(head -c 4 -- "$image") == hsqs ]] || stop "$1 is no squashfs image."
interface=$(sed -n 's/^pub const INTERFACE: u32 = \([0-9]*\);$/\1/p' "$here/src/store.rs")
[[ $interface =~ ^[0-9]+$ ]] || stop 'src/store.rs has no interface number.'
sum=$(sha256sum < "$image")
printf -v text 'interface %s\nbytes %s\nsha256 %s' "$interface" "$(stat -c %s -- "$image")" "${sum%% *}"
exec bash "$here/../start/drive_file.sh" lumo-desktop.bin 'Lumo desktop 1' "$text" "$image" "$2"
