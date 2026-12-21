#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Private, unprivileged test shell. No TV command, login, block device or mount.
set -euo pipefail
umask 077
ulimit -c 0
[[ $# == 2 || ( $# == 3 && $3 == --control-receipt ) ]]
[[ ( $1 == /usr/bin/qemu-arm-static || $1 == /usr/bin/qemu-arm ) && -x $1 ]]
[[ $TMPDIR == /var/tmp/lumo-home.* && -O $TMPDIR && ! -L $TMPDIR ]]
[[ $2 == "$TMPDIR/target/armv7-unknown-linux-musleabihf/release" ]]
[[ $(id -u) != 0 ]]
args=()
if [[ $# == 3 ]]; then
    # Separate namespace for the receiver alone. No app, package or
    # controller files are available to this invocation.
    export TMPDIR="$TMPDIR/control"
    mkdir -m 700 "$TMPDIR"
    args+=(--control-receipt)
fi
mkdir -m 700 "$TMPDIR"/{store,accounts,checks}
cp lab.py rollback_lab.py "$TMPDIR/checks/"
cp "$2/lumo-lab-undo" "$2/lumo-lab-keep" "$TMPDIR/checks/"
if [[ $# == 2 ]]; then
    cp "$2/lumo-manager" "$2/lumo-home" "$2/lumo-lab-verify" "$TMPDIR/checks/"
    # Only the verifier, public test identity and signed files enter the lab.
    (cd "$TMPDIR/checks" && "$CARGO_TARGET_DIR/release/lumo-lab-seal")
fi
# Synthetic unprivileged account. No host user database is exposed.
printf 'lumotest:x:%d:%d:Lab:/fixture:/bin/sh\nsshd:x:3999:3999:ssh:/fixture:/bin/false\n' \
    "$(id -u)" "$(id -g)" > "$TMPDIR/accounts/passwd"
printf 'lumotest:x:%d:\nsshd:x:3999:\n' "$(id -g)" > "$TMPDIR/accounts/group"
printf 'passwd: files\ngroup: files\nhosts: files\n' > "$TMPDIR/accounts/nsswitch.conf"
exec bwrap --unshare-all --new-session --die-with-parent --clearenv \
    --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib /lib64 --symlink usr/bin /bin \
    --dev /dev --proc /proc --dir /var --dir /var/empty --dir /run --dir /run/sshd \
    --bind "$TMPDIR/store" /fixture --ro-bind "$TMPDIR/accounts" /etc \
    --ro-bind "$TMPDIR/checks" /checks --setenv HOME /fixture --setenv PATH /usr/bin \
    --setenv TMPDIR /fixture --setenv LANG C --chdir /fixture -- \
    timeout 90 python3 -Bs /checks/rollback_lab.py "$1" "${args[@]}"
