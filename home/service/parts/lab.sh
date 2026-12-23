#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Build lumo-bridge, lumo-color and lumo-window for this PC, for home/service/lab.py.
#
# usage: lab.sh OUTPUT, an empty private directory.
# The sources are those of build.sh. The libraries in OUTPUT/lib come from lab.c
# instead of the TV. The compiler adds checks for memory errors and undefined
# behavior, and lab.py looks for their reports.
set -euo pipefail
umask 077
[[ $# == 1 && -d $1 && -z $(ls -A "$1") ]]
out=$(realpath "$1")
cd "$(dirname "$0")"
cc=(clang -std=gnu11 -D_GNU_SOURCE -g -O1 -Wall -Wextra -Werror
    -fsanitize=address,undefined -fno-sanitize-recover=all)
mkdir "$out/lib"
program() {
    "${cc[@]}" "-D$2" -fPIC -shared "-Wl,-soname,$3" lab.c -o "$out/lib/$3"
    "${cc[@]}" -DCHECKS "$1.c" lab.c "$out/lib/$3" -o "$out/lumo-$1"
}
program bridge SERVICE libDslRestClient.so
program window GRAPHICS libdirectfb-1.4.so.0
program color PICTURE libtplfavctrlClient.so
