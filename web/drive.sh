#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Makes lumo-app.bin from a package of web/pack.py. The TV installs it from a USB drive with System, Apps,
# Web Apps in its menu, or updates the app with it.
#
#   web/drive.sh PACKAGE FOLDER
#
# FOLDER can be a mounted USB drive. start/drive_file.sh signs and writes the file. A package for the TV has
# to say who made it and which version it is, so that people can read that before they install it.
set -euo pipefail
stop() { printf '%s\n' "$@" >&2; exit 1; }
[[ $# == 2 ]] || { sed -n '6p' "$0" >&2; exit 2; }

here=$(cd "$(dirname "$0")" && pwd)
package=$(realpath -e -- "$1")
missing=$(python3 -I -c '
import json, sys
about = json.loads(open(sys.argv[1], "rb").readline(196609))
print(next((name for name in ("publisher", "version") if not isinstance(about.get(name), str)), ""))
' "$package") || stop "$1 is no package of web/pack.py."
[[ -z $missing ]] || stop "The package has no $missing. Make it with web/pack.py --$missing."
sum=$(sha256sum < "$package")
printf -v text 'bytes %s\nsha256 %s' "$(stat -c %s -- "$package")" "${sum%% *}"
exec bash "$here/../start/drive_file.sh" lumo-app.bin 'Lumo web app 1' "$text" "$package" "$2"
