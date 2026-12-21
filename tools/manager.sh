#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Build one local user process. No TV, stock image or board simulator required.
set -euo pipefail
umask 077
ulimit -c 0
cd "$(dirname "$0")/.."
root=$PWD
work=$(mktemp -d /var/tmp/lumo-manager.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
export TMPDIR="$work" CARGO_TARGET_DIR="$work/target" PYTHONDONTWRITEBYTECODE=1
sources=$(realpath -m "${LUMO_SOURCES:-$root/sources}")
mode=${1:?expected a manager Make target}
flags=(--quiet --locked)
if [[ -d $sources/vendor ]]; then
    export CARGO_HOME="$work/cargo"
    mkdir -p "$CARGO_HOME"
    python3 -Bs - "$sources/vendor" > "$CARGO_HOME/config.toml" <<'PY'
import json
import sys
print('[source.crates-io]\nreplace-with = "vendor"\n[source.vendor]')
print('directory =', json.dumps(sys.argv[1], ensure_ascii=False))
PY
    flags+=(--offline)
fi

cd manager
case "$mode" in
    test-manager|manager-demo|manager-replay|manager-status|manager-view|install-manager-view)
        if [[ $mode == test-manager ]]; then
            cargo test "${flags[@]}"
        fi
        cargo build "${flags[@]}" --release
        binary="$CARGO_TARGET_DIR/release/lumo-manager"
        case "$mode" in
            test-manager)
                python3 -Bs lab.py native "$binary"
                python3 -Bs test_view.py "$binary" ;;
            manager-demo) python3 -Bs lab.py demo "$binary" ;;
            manager-replay) "$binary" --from-status ;;
            manager-status|manager-view)
                cp status_view.py status_window.py status.svg "$CARGO_TARGET_DIR/release/"
                opts=()
                if [[ $mode == manager-status ]]; then opts+=(--text); fi
                python3 -Bs "$CARGO_TARGET_DIR/release/status_view.py" "${opts[@]}" ;;
            install-manager-view)
                python3 -Bs install_view.py --install "$binary" ;;
        esac ;;
    check-manager-arm)
        target=armv7-unknown-linux-musleabihf
        kit=rust-std-1.99.1-$target.tar.xz
        runner=$(command -v qemu-arm-static || command -v qemu-arm) || {
            echo 'Install QEMU user-mode ARM for this check.' >&2
            exit 2
        }
        opts="-C linker=ld.lld -C linker-flavor=ld.lld -C link-arg=-zmax-page-size=4096 -C target-feature=+crt-static"
        if [[ $(rustc --version | cut -d' ' -f2) == 1.99.1 && -f $sources/$kit ]]; then
            sha=$(awk -v name="/$kit" 'index($3, name) {print $1}' "$root/tools/sources.lock")
            echo "$sha  $sources/$kit" | sha256sum --quiet --check
            mkdir "$work/arm"
            bsdtar -xf "$sources/$kit" --strip-components=2 -C "$work/arm" --include "*/rust-std-$target/lib/*"
            export RUSTDOCFLAGS="--sysroot $work/arm"
            opts="--sysroot $work/arm $opts"
        fi
        export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="$opts"
        export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUNNER="$runner -cpu cortex-a9"
        cargo test "${flags[@]}" --target "$target" -- --test-threads=1
        cargo build "${flags[@]}" --release --target "$target"
        binary="$CARGO_TARGET_DIR/$target/release/lumo-manager"
        file "$binary"
        readelf -lWd "$binary" > "$work/elf"
        if grep -Eq 'INTERP|NEEDED' "$work/elf"; then
            echo 'Unexpected dynamic dependency' >&2
            exit 1
        fi
        printf 'ARM executable bytes: %s\n' "$(stat -c %s "$binary")"
        python3 -Bs lab.py arm "$runner" -cpu cortex-a9 "$binary" ;;
    *) echo "Unknown manager check" >&2; exit 2 ;;
esac
