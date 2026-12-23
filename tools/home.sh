#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Offscreen development checks for Lumo Home. No TV or stock files.
set -euo pipefail
umask 077
ulimit -c 0
cd "$(dirname "$0")/.."
root=$PWD
work=$(mktemp -d /var/tmp/lumo-home.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
export TMPDIR="$work" CARGO_TARGET_DIR="$work/target" PYTHONDONTWRITEBYTECODE=1
sources=$(realpath -m "${LUMO_SOURCES:-$root/sources}")
flags=(--quiet --locked)
if [[ -d $sources/vendor ]]; then
    export CARGO_HOME="$work/cargo"
    mkdir "$CARGO_HOME"
    python3 -Bs - "$sources/vendor" > "$CARGO_HOME/config.toml" <<'PY'
import json
import sys
print('[source.crates-io]\nreplace-with = "vendor"\n[source.vendor]')
print('directory =', json.dumps(sys.argv[1], ensure_ascii=False))
PY
    flags+=(--offline)
fi
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET
export QT_QPA_PLATFORM=offscreen XDG_RUNTIME_DIR="$work"
builds=()
cd home
host="$CARGO_TARGET_DIR/release/lumo-home"
# Check one archive against the public lock.
locked() {
    awk -v name="/$1" -v file="$sources/$1" 'index($3, name) {print $1 "  " file}' "$root/tools/sources.lock" |
        sha256sum --quiet --strict --check
}
radio() {
    python3 -Bs "$root/tools/sources.py" "$sources" "$work" --radio
    [[ -d $sources/phone/bumble ]] || { echo 'Missing the locked Bumble sources' >&2; exit 1; }
    HOME="$work" PYTHONPATH="$sources/phone" python3 -Bsu "$@"
}
case "${1:-}" in
    test-home)
        cargo build "${flags[@]}" --release
        cargo test "${flags[@]}"
        python3 -Bs lab.py check "$host" ;;
    check-home-remote)
        cargo build "${flags[@]}" --release --example contract
        bash handset.sh ;;
    fetch-home-radio)
        python3 -Bs "$root/tools/sources.py" "$sources" "$work" --radio --fetch ;;
    fetch-home-assistant)
        python3 -Bs "$root/tools/sources.py" "$sources" "$work" --assistant --fetch ;;
    fetch-home-fallback)
        python3 -Bs "$root/tools/sources.py" "$sources" "$work" --fallback --fetch ;;
    check-home-accessories)
        cargo build "${flags[@]}" --release --example accessory_app
        radio hid_lab.py "$CARGO_TARGET_DIR/release/examples/accessory_app" ;;
    check-home-phone)
        cargo test "${flags[@]}" --manifest-path phone/Cargo.toml
        cargo build "${flags[@]}" --manifest-path phone/Cargo.toml
        radio phone_lab.py "$CARGO_TARGET_DIR/debug/lumo-home-phone-lab" ;;
    check-home-arm|check-home-phone-arm|check-home-rollback|check-home-fallback|check-home-starter|check-home-service|check-home-assistant)
        cpu=armv7-unknown-linux-musleabihf
        kit=rust-std-1.99.1-$cpu.tar.xz
        runner=$(command -v qemu-arm-static || command -v qemu-arm)
        opts="-C linker=ld.lld -C linker-flavor=ld.lld -C link-arg=-zmax-page-size=4096 -C target-feature=+crt-static"
        if [[ $(rustc --version | cut -d' ' -f2) == 1.99.1 && -f $sources/$kit ]]; then
            locked "$kit"
            mkdir "$work/arm"
            bsdtar -xf "$sources/$kit" --strip-components=2 -C "$work/arm" --include "*/rust-std-$cpu/lib/*"
            export RUSTDOCFLAGS="--sysroot $work/arm"
            opts="--sysroot $work/arm $opts"
        fi
        export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="$opts"
        export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUNNER="$runner -cpu cortex-a9"
        if [[ $1 != check-home-arm ]]; then
            export CC_armv7_unknown_linux_musleabihf=clang AR_armv7_unknown_linux_musleabihf=llvm-ar
            export CFLAGS_armv7_unknown_linux_musleabihf="-ffreestanding -nostdlibinc"
        fi
        if [[ $1 == check-home-rollback ]]; then
            cargo build "${flags[@]}" --release --target "$cpu" --bin lumo-home
            cargo build "${flags[@]}" --release --target "$cpu" --manifest-path ../manager/Cargo.toml
            cargo test "${flags[@]}" --lib --manifest-path package/Cargo.toml
            cargo test "${flags[@]}" --lib --target "$cpu" --manifest-path package/Cargo.toml
            cargo build "${flags[@]}" --release --manifest-path package/Cargo.toml --bin lumo-lab-seal
            cargo build "${flags[@]}" --release --target "$cpu" --manifest-path package/Cargo.toml \
                --bin lumo-lab-verify --bin lumo-lab-undo --bin lumo-lab-keep
            bash rollback.sh "$runner" "$CARGO_TARGET_DIR/$cpu/release" --control-receipt > "$work/receipt"
            printf 'UNDO C 0000000000000002\n' | cmp - "$work/receipt"
            rm -rf -- "$work/control" "$work/receipt"
            echo "Independent Control role recorded one approval from a new login and one undo. It refused a login from before the change, other requests and a shared directory."
            bash rollback.sh "$runner" "$CARGO_TARGET_DIR/$cpu/release"
            exit
        fi
        if [[ $1 == check-home-fallback ]]; then
            python3 -Bs "$root/tools/sources.py" "$sources" "$work" --fallback
            for copy in one two; do
                mkdir -p "$work/$copy/build" "$work/$copy/out"
                (cd "$work/$copy/build" && bash "$root/home/fallback/build.sh" "$sources" "$work/$copy/out") &
                builds+=($!)
            done
            for build in "${builds[@]}"; do wait "$build"; done
            diff -r "$work/one/out" "$work/two/out"
            printf 'Backup login bytes: %s, the same from two builds\n' "$(stat -c %s "$work/one/out/lumo-fallback")"
            cargo build "${flags[@]}" --release --target "$cpu" --manifest-path package/Cargo.toml \
                --bin lumo-lab-keep --bin lumo-lab-start
            cp "$CARGO_TARGET_DIR/$cpu/release/"lumo-lab-{keep,start} "$work/one/out/"
            timeout 90 unshare --map-auto --map-root-user --mount --net --pid --fork --mount-proc \
                python3 -IBs fallback/lab.py "$runner" "$work/one/out"
            exit
        fi
        if [[ $1 == check-home-starter ]]; then
            cargo test "${flags[@]}" --lib --manifest-path starter/Cargo.toml
            cargo build "${flags[@]}" --release --target "$cpu" --manifest-path starter/Cargo.toml \
                --bin lumo-starter --example line --example standin
            mkdir "$work/starter"
            cp "$CARGO_TARGET_DIR/$cpu/release/"{lumo-starter,examples/line,examples/standin} "$work/starter/"
            timeout 90 unshare --map-auto --map-root-user --mount --net --pid --fork --mount-proc \
                python3 -IBs starter/lab.py "$runner" "$work/starter"
            exit
        fi
        if [[ $1 == check-home-service ]]; then
            locked musl-1.2.5.tar.gz
            for copy in one two; do
                mkdir -p "$work/$copy/build" "$work/$copy/out"
                (cd "$work/$copy/build" && bash "$root/home/service/parts/build.sh" "$sources" "$work/$copy/out") &
                builds+=($!)
            done
            mkdir "$work/service"
            bash service/parts/lab.sh "$work/service" &
            builds+=($!)
            for build in "${builds[@]}"; do wait "$build"; done
            diff -r "$work/one/out" "$work/two/out"
            cargo test "${flags[@]}" --test '*' --manifest-path service/Cargo.toml
            cargo test "${flags[@]}" --test '*' --target "$cpu" --manifest-path service/Cargo.toml -- --test-threads=1
            cargo build "${flags[@]}" --release --target "$cpu" --manifest-path service/Cargo.toml
            cp "$CARGO_TARGET_DIR/$cpu/release/lumo-manager" "$work/service/"
            printf 'ARM bytes: manager %s, bridge %s, color %s, window %s\n' \
                "$(stat -c %s "$work/service/lumo-manager")" "$(stat -c %s "$work/one/out/lumo-bridge")" \
                "$(stat -c %s "$work/one/out/lumo-color")" "$(stat -c %s "$work/one/out/lumo-window")"
            timeout 180 unshare --map-auto --map-root-user --mount --net --pid --fork --mount-proc \
                python3 -IBsu service/lab.py "$runner" "$work/service"
            exit
        fi
        if [[ $1 == check-home-assistant ]]; then
            python3 -Bs "$root/tools/sources.py" "$sources" "$work" --assistant
            cargo test "${flags[@]}" --test extra
            cargo test "${flags[@]}" --lib --manifest-path assistant/Cargo.toml
            cargo build "${flags[@]}" --manifest-path phone/Cargo.toml --bin lumo-home-network-lab
            cargo build "${flags[@]}" --release --target "$cpu" --manifest-path assistant/Cargo.toml
            arm="$CARGO_TARGET_DIR/$cpu/release/lumo-assistant"
            printf 'ARM executable bytes: %s\n' "$(stat -c %s "$arm")"
            HOME="$work" PYTHONPATH="$sources/assistant" timeout 90 \
                unshare --map-auto --map-root-user --mount --net --pid --fork --mount-proc \
                python3 -Bsu assistant/lab.py "$CARGO_TARGET_DIR/debug/lumo-home-network-lab" "$runner" "$arm"
            exit
        fi
        if [[ $1 == check-home-phone-arm ]]; then
            cargo test "${flags[@]}" --release --target "$cpu" --manifest-path phone/Cargo.toml -- --test-threads=1
            cargo build "${flags[@]}" --release --target "$cpu" --manifest-path phone/Cargo.toml
            radio phone_lab.py "$runner" -cpu cortex-a9 "$CARGO_TARGET_DIR/$cpu/release/lumo-home-phone-lab"
            exit
        fi
        cargo test "${flags[@]}" --target "$cpu" -- --test-threads=1
        cargo build "${flags[@]}" --release --target "$cpu" --bin lumo-home --example accessory_app --example setup
        cargo build "${flags[@]}" --release --bin lumo-home --example setup
        arm="$CARGO_TARGET_DIR/$cpu/release/lumo-home"
        readelf -lWd "$arm" > "$work/elf"
        if grep -Eq 'INTERP|NEEDED' "$work/elf"; then
            echo 'Unexpected dynamic dependency' >&2
            exit 1
        fi
        printf 'ARM executable bytes: %s\n' "$(stat -c %s "$arm")"
        python3 -Bs lab.py arm "$host" "$runner" "$arm"
        "$CARGO_TARGET_DIR/release/examples/setup" > "$work/first-setup"
        [[ $(stat -c %s "$work/first-setup") == 8294400 ]]
        "$runner" -cpu cortex-a9 "$CARGO_TARGET_DIR/$cpu/release/examples/setup" | cmp - "$work/first-setup"
        printf 'The first setup screen also matches on ARM.\n'
        if [[ -d $sources/phone/bumble ]]; then
            radio hid_lab.py "$runner" -cpu cortex-a9 "$CARGO_TARGET_DIR/$cpu/release/examples/accessory_app"
        else
            echo 'Optional ARM accessory check skipped. Prepare the locked Bumble sources to include it.'
        fi ;;
    *) echo "Unknown Home check" >&2; exit 2 ;;
esac
