#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-or-later
# Run on the TV as root: sh run.sh /path/to/the/installed/web/engine
# Measures the graphics chip for WebGL (measure.c). First with the C library of Web Engine. Only if
# that fails, with the TV's own. The first try ends by itself after 11 seconds, the second after 8.
# It writes nothing, shows nothing and changes nothing. The folder can be deleted afterwards.
here=$(cd "$(dirname "$0")" && pwd) || exit 2
lib=$1/foreground/usr/lib
[ -x "$lib/ld-linux-armhf.so.3" ] || { echo "Name the folder of the web engine."; exit 2; }
echo "with the web engine's C library"
"$lib/ld-linux-armhf.so.3" --library-path "$here:$lib/arm-linux-gnueabihf" "$here/new" && exit
echo "that ended with $?. Now with the TV's own C library"
LD_PRELOAD="$here/liblumo_window.so" LD_LIBRARY_PATH="$here/old:/system/lib:/lib" "$here/old/measure"
echo "ended with $?"
