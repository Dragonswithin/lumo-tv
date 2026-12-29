#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
set -euo pipefail
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
scratch=$(realpath -e -- "${TMPDIR:?Use private foreground scratch.}")
[[ $(dirname -- "$scratch") == /var/tmp && $(stat -c '%a:%u' "$scratch") == "700:$UID" &&
    "$PWD/" == "$scratch/"* && -d webkit/Source && -d sysroot/usr/lib/arm-linux-gnueabihf ]] || exit 2
source "$here/environment.sh"
mkdir -p native home
cat > native/ruby <<'RUBY'
#!/usr/bin/env bash
set -eu
prefix="$WPE_WORK/host/sysroot/usr"
export LD_LIBRARY_PATH="$prefix/lib/x86_64-linux-gnu"
export RUBYLIB="$prefix/lib/ruby/3.3.0:$prefix/lib/x86_64-linux-gnu/ruby/3.3.0:$prefix/lib/ruby/vendor_ruby"
exec "$prefix/bin/ruby3.3" --disable=gems,did_you_mean "$@"
RUBY
chmod 700 native/ruby
cmake -S webkit -B build -G Ninja --toolchain "$here/arm.cmake" \
    -DPORT=WPE -DFORCE_32BIT=ON -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX=/usr -DCMAKE_INSTALL_LIBDIR=lib/arm-linux-gnueabihf \
    -DCMAKE_INSTALL_LIBEXECDIR=lib/arm-linux-gnueabihf -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON \
    -DCMAKE_C_FLAGS_RELEASE="-O2 -DNDEBUG -DG_DISABLE_CAST_CHECKS -D_FORTIFY_SOURCE=2" \
    -DCMAKE_CXX_FLAGS_RELEASE="-O2 -DNDEBUG -DG_DISABLE_CAST_CHECKS -D_FORTIFY_SOURCE=2" \
    -DRuby_EXECUTABLE="$PWD/native/ruby" -DUSE_SYSTEM_UNIFDEF=ON \
    -DENABLE_BUBBLEWRAP_SANDBOX=ON -DBWRAP_EXECUTABLE=/usr/bin/bwrap \
    -DDBUS_PROXY_EXECUTABLE=/usr/bin/xdg-dbus-proxy -DUSE_LIBBACKTRACE=OFF \
    -DENABLE_WPE_PLATFORM=ON -DENABLE_WPE_PLATFORM_HEADLESS=ON \
    -DENABLE_WPE_PLATFORM_DRM=OFF -DENABLE_WPE_PLATFORM_WAYLAND=OFF \
    -DENABLE_WPE_1_1_API=OFF -DENABLE_WPE_QT_API=OFF \
    -DENABLE_INTROSPECTION=OFF -DENABLE_DOCUMENTATION=OFF -DENABLE_WEBDRIVER=OFF \
    -DENABLE_MINIBROWSER=OFF -DENABLE_PDFJS=OFF -DENABLE_SPEECH_SYNTHESIS=OFF \
    -DENABLE_JOURNALD_LOG=OFF -DUSE_ATK=OFF -DUSE_LIBHYPHEN=OFF -DUSE_JPEGXL=OFF \
    -DENABLE_XSLT=OFF -DENABLE_SPELLCHECK=OFF -DENABLE_GAMEPAD=OFF \
    -DENABLE_WEBGL=OFF -DENABLE_WEB_RTC=OFF -DUSE_GSTREAMER=ON -DENABLE_VIDEO=ON \
    -DUSE_GSTREAMER_GL=ON -DUSE_SYSPROF_CAPTURE=OFF
