#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Cross-build the no-LLVM renderer and Bubblewrap with its Linux 3.10 support.
set -euo pipefail
umask 022
export SOURCE_DATE_EPOCH=0
ln -s usr/lib sysroot/lib
export HOME="$PWD/measurement" XDG_CACHE_HOME="$PWD/cache" XDG_DATA_HOME="$PWD/data"
mkdir -p "$HOME" "$XDG_CACHE_HOME" "$XDG_DATA_HOME"
root="$PWD/sysroot";p=usr/lib/arm-linux-gnueabihf
export PYTHONPATH="$root/usr/lib/python3/dist-packages";export PYTHONDONTWRITEBYTECODE=1
cat > arm.cross <<EOF
[binaries]
c = ['clang', '--target=arm-linux-gnueabihf', '-mcpu=cortex-a9', '-mfpu=neon', '-mfloat-abi=hard', '--sysroot=$root', '--gcc-toolchain=$root/usr','-Wno-unused-command-line-argument']
cpp = ['clang++', '--target=arm-linux-gnueabihf', '-mcpu=cortex-a9', '-mfpu=neon', '-mfloat-abi=hard', '--sysroot=$root', '--gcc-toolchain=$root/usr','-Wno-unused-command-line-argument']
c_ld = 'lld'
cpp_ld = 'lld'
ar = 'llvm-ar'
strip = 'llvm-strip'
pkg-config = 'pkg-config'
[host_machine]
system = 'linux'
cpu_family = 'arm'
cpu = 'cortex-a9'
endian = 'little'
[properties]
sys_root = '$root'
pkg_config_libdir = ['$root/$p/pkgconfig', '$root/usr/share/pkgconfig']
needs_exe_wrapper = true
[built-in options]
c_args = ['-ffile-prefix-map=$PWD=/build']
cpp_args = ['-ffile-prefix-map=$PWD=/build']
EOF
meson setup --wrap-mode=nodownload --cross-file=arm.cross --buildtype=minsize --prefix=/usr --libdir=lib/arm-linux-gnueabihf -Dgallium-drivers=softpipe -Dplatforms= -Dllvm=disabled -Dglx=disabled -Degl=enabled -Degl-native-platform=surfaceless -Dgles2=enabled -Dgles1=disabled -Dopengl=false -Dgbm=enabled -Dvulkan-drivers= -Dgallium-va=disabled -Dlibunwind=disabled -Dvalgrind=disabled -Dbuild-tests=false -Dglvnd=disabled -Dzstd=disabled -Dvideo-codecs= -Dstrip=true thin mesa >configure 2>&1 || { tail -9 configure;exit 1; }
tail -9 configure
ninja -C thin -j6 >n.log 2>&1 || { grep -m 5 -E 'FAILED:|error:|Error:|not found|Error ' n.log | cut -c1-185;exit 1; }
DESTDIR="$PWD/mini" meson install -C thin --no-rebuild > install.log
meson setup --wrap-mode=nodownload bubble-test bubblewrap --cross-file=arm.cross --prefix=/usr --buildtype=release -Dtests=false -Ddebug_logging=false -Dassume_kernel=3.10.0 -Dman=disabled -Dbash_completion=disabled -Dzsh_completion=disabled >bb-build 2>&1 || { tail -15 bb-build; exit 1; }
ninja -j4 -C bubble-test bwrap >>bb-build 2>&1 || { tail -9 bb-build; exit 2; }
