#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# One fresh Android phone. ADB, the emulator and a relay to the disposable
# library share only private loopback. The desktop displays its scanout.
set -euo pipefail
umask 077
work=$1
sources=$2
library=$3
sdk=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-"$HOME/Android/Sdk"}}
image=system-images/android-37.0/google_apis_ps16k/x86_64
read -r _ _ url <tools/sender.lock
apk="$sources/${url##*/}"
[[ -x "$sdk/emulator/emulator" && -x "$sdk/platform-tools/adb" && -f "$sdk/$image/system.img" ]] || {
    echo 'The sender needs Android Emulator, platform-tools and the API 37 x86_64 16 KiB Google APIs image.' >&2
    exit 1
}
[[ -r /dev/kvm && -w /dev/kvm && -x /usr/bin/socat && -S "$library" && -f "$apk" ]] || {
    echo 'The sender needs KVM, socat, the private library and make fetch-sender.' >&2
    exit 1
}
printf 'lumo:x:%s:%s:Lumo:/work:/bin/false\n' "$(id -u)" "$(id -g)" >"$work/passwd"
exec bwrap --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib /lib64 --symlink usr/bin /bin \
    --dev /dev --dev-bind /dev/kvm /dev/kvm --proc /proc --dir /tmp \
    --ro-bind "$sdk/emulator" /sdk/emulator --ro-bind "$sdk/platform-tools" /sdk/platform-tools \
    --ro-bind "$sdk/$image" "/sdk/$image" --ro-bind "$work/passwd" /etc/passwd \
    --ro-bind "$library" /jellyfin.sock --ro-bind "$apk" /jellyfin.apk \
    --ro-bind "$PWD/lab/sender_device.py" /device.py --bind "$work" /work --bind "$work/tmp" /tmp \
    --setenv HOME /work --setenv TMPDIR /tmp --setenv ANDROID_HOME /sdk --setenv ANDROID_SDK_ROOT /sdk \
    --setenv ANDROID_AVD_HOME /work/avd --setenv ANDROID_USER_HOME /work/.android \
    --setenv PATH /sdk/platform-tools:/usr/bin --setenv LC_ALL C.UTF-8 --setenv TZ UTC \
    --chdir /work -- python3 -IuB /device.py
