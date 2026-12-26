#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Checks the base of Lumo TV (line, start, first, base, net, phone and cast) and builds it for the TV.
# The Makefile calls it with one of its targets:
#
#   test-base           format, lints and tests of the seven crates on this computer
#   build-base          the programs for the TV into the folder OUT, and lumo-system.tar, which
#                       is all of Lumo's system in the form that start/src/lib.rs describes. It
#                       has the owner's login from home/fallback.
#                       install.sh from start/ beside them brings it onto a TV, and alone.sh makes
#                       it the only system there
#   check-base-remote   the tests of Lumo Remote, the Android app, against lumo-phone
#   check-base-rights   whether lumo-phone gives up root and still keeps its files
#
# None of them needs a TV or a file of its maker. LUMO_SOURCES can name another folder than
# `sources` for what `make fetch` gets. LUMO_REMOTE can name another checkout of the app than
# the one beside this folder, and LUMO_REMOTE_REV another version of it. Everything in between
# is in a folder below /var/tmp that goes at the end, also after a failure.
set -euo pipefail
umask 077
ulimit -c 0
out=${OUT:+$(realpath -m -- "$OUT")}
cd "$(dirname "$0")/.."
root=$(pwd -P)
work=$(mktemp -d /var/tmp/lumo-base.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
export TMPDIR="$work" CARGO_TARGET_DIR="$work/target" PYTHONDONTWRITEBYTECODE=1
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4}
LUMO_SOURCES=$(realpath -m -- "${LUMO_SOURCES:-$root/sources}")
export LUMO_SOURCES
flags=(--quiet --locked)
if [[ -d $LUMO_SOURCES/vendor ]]; then
    flags+=(--offline)
    export CARGO_HOME="$work/cargo"
    mkdir "$CARGO_HOME"
    # Cargo looks for this folder beside its own.
    printf '%s\n' '[source.crates-io]' 'replace-with = "vendor"' '[source.vendor]' \
        'directory = "vendor"' > "$CARGO_HOME/config.toml"
    ln -s "$LUMO_SOURCES/vendor" "$work/vendor"
fi

stop() {
    echo "$*" >&2
    exit 2
}

case "${1:-}" in
    test-base)
        for crate in line start first base net phone cast; do
            echo "== $crate"
            manifest=(--manifest-path "$crate/Cargo.toml")
            cargo fmt "${manifest[@]}" --check
            cargo clippy "${flags[@]}" "${manifest[@]}" --all-targets -- -D warnings
            cargo test "${flags[@]}" "${manifest[@]}"
        done
        [[ -f $LUMO_SOURCES/$(grep -o 'tzdata.*' tools/sources.lock) ]] ||
            echo 'The time zones were not compared. make fetch gets the database for that.' ;;
    build-base)
        [[ -n $out ]] || stop 'Name a folder for the programs: make build-base OUT=FOLDER'
        if [[ $out/ == "$root"/* ]] && ! git check-ignore --quiet -- "$out/lumo-base"; then
            stop "Git would see the programs in $out. Name a folder outside the repository."
        fi
        cpu=armv7-unknown-linux-musleabihf
        read -r sum _ url < <(grep "rust-std-.*-$cpu" tools/sources.lock)
        kit=$LUMO_SOURCES/${url##*/}
        rust=$(cut -d- -f3 <<< "${url##*/}")
        [[ $(rustc --version) == "rustc $rust "* ]] ||
            stop "The programs for the TV need Rust $rust, and this is $(rustc --version)."
        [[ -d $LUMO_SOURCES/vendor && -f $kit ]] ||
            stop 'The locked crates or the locked toolchain are missing. Run make fetch first.'
        echo "$sum  $kit" | sha256sum --quiet --strict --check
        while read -r sum _ url; do
            [[ -f $LUMO_SOURCES/${url##*/} ]] ||
                stop "${url##*/} for the owner's login is missing. Run make fetch-home-fallback first."
            echo "$sum  $LUMO_SOURCES/${url##*/}" | sha256sum --quiet --strict --check
        done < tools/fallback.lock
        mkdir -p -- "$out"
        # Cargo mixes the folders of the source into a program. So this build has a view of its
        # own, with everything that it needs in /mnt. The same source gives the same programs
        # in every checkout, and no name of a folder of this computer gets into them.
        rm "$work/vendor"
        mkdir "$work"/{arm,source,vendor}
        bsdtar -xf "$kit" --strip-components=2 -C "$work/arm" --include "*/rust-std-$cpu/lib/*"
        export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_RUSTFLAGS="--sysroot /mnt/arm \
            -C linker=ld.lld -C linker-flavor=ld.lld -C link-arg=-zmax-page-size=4096 \
            -C target-feature=+crt-static"
        # The crate ring brings some C for its arithmetic. It needs no C library.
        export CC_armv7_unknown_linux_musleabihf=clang AR_armv7_unknown_linux_musleabihf=llvm-ar
        export CFLAGS_armv7_unknown_linux_musleabihf="-ffreestanding -nostdlibinc"
        for copy in one two; do
            unshare --user --map-root-user --mount bash -euo pipefail -s \
                "$root" "$LUMO_SOURCES/vendor" "$work" "$copy" "$cpu" "${flags[@]}" <<'VIEW'
mount --bind "$1" "$3/source"
mount --bind "$2" "$3/vendor"
mount --rbind "$3" /mnt
cd /mnt/source
export CARGO_HOME=/mnt/cargo CARGO_TARGET_DIR=/mnt/$4 TMPDIR=/mnt
for crate in start first base net phone cast; do
    # The library in cast is for another C library, and only that receiver needs it.
    cargo build "${@:6}" --bins --release --target "$5" --manifest-path "$crate/Cargo.toml" < /dev/null
done
VIEW
        done
        # The owner's own way in is Dropbear, see start/src/login.rs. Under Lumo the system
        # partition is in this place.
        export LUMO_ACCESS=/system/original/lumo/access LUMO_SHELL=/system/bin/lumo-shell
        for copy in one two; do
            release=$work/$copy/$cpu/release
            mkdir "$work/login"
            # The same folder each time, because its name could get into the program.
            (cd "$work/login" && JOBS=$CARGO_BUILD_JOBS bash "$root/home/fallback/build.sh" \
                "$LUMO_SOURCES" "$release")
            rm -rf "$work/login"
        done
        cd "$work/one/$cpu/release"
        programs=(lumo-base lumo-net lumo-phone lumo-cast lumo-start lumo-first lumo-fallback lumo-hostkey)
        notices=(Dropbear-LICENSE musl-COPYRIGHT)
        for program in "${programs[@]}"; do
            cmp "$program" "$work/two/$cpu/release/$program" ||
                stop "The second build of $program is another one."
            readelf -lWd "$program" > "$work/elf"
            ! grep -Eq 'INTERP|NEEDED' "$work/elf" || stop "$program needs a library."
        done
        install -m 755 -t "$out" -- "${programs[@]}" "$root"/start/{install,alone,tree}.sh
        install -m 644 -t "$out" -- "${notices[@]}"
        umask 022
        bash "$root/start/tree.sh" "$out" "$work/tree"
        # Everything belongs to root on the TV, and the same programs give the same archive.
        tar --create --format=ustar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
            --file "$out/lumo-system.tar" --directory "$work" tree
        echo "Built twice with Rust $rust, the same bytes both times. In $out:"
        cd "$out"
        stat -c '%9s  %n' "${programs[@]}" lumo-system.tar install.sh ;;
    check-base-remote)
        LUMO_REMOTE=$(realpath -m -- "${LUMO_REMOTE:-$root/../lumo-remote}")
        export LUMO_REMOTE LUMO_REMOTE_REV=${LUMO_REMOTE_REV:-v1.7.0}
        git -C "$LUMO_REMOTE" cat-file -e "$LUMO_REMOTE_REV^{commit}" 2> /dev/null ||
            stop "There is no Lumo Remote $LUMO_REMOTE_REV in $LUMO_REMOTE." \
                'Clone the app there, or name its checkout in LUMO_REMOTE.'
        cargo build "${flags[@]}" --release --manifest-path phone/Cargo.toml \
            --bin lumo-phone --example neighbors
        mkdir "$work/programs"
        cp "$CARGO_TARGET_DIR/release/"{lumo-phone,examples/neighbors} "$work/programs"
        bash phone/handset.sh "$work/programs" "$work/handset" ;;
    check-base-rights)
        cargo build "${flags[@]}" --manifest-path phone/Cargo.toml
        bash phone/tests/rights.sh "$CARGO_TARGET_DIR/debug/lumo-phone" ;;
    *) stop 'Unknown check of the base' ;;
esac
