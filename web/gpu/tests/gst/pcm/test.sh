#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Run in project_step.py. Only host unit tests in a new, private source copy.
set -euo pipefail
umask 077
ulimit -c 0
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
repo=$(realpath -e -- "$here/../../../../..")
scratch=$(realpath -e -- "${TMPDIR:?Use project_step.py}")
[[ "$scratch" == /var/tmp/project-step.* && $(dirname -- "$scratch") == /var/tmp &&
   $(stat -c '%a:%u' "$scratch") == "700:$UID" ]] || exit 2
root="$scratch/audioguest"
mkdir "$root"
cd "$root"
cp -R -- "$repo/base" "$repo/start" "$repo/line" .
mkdir -p home/src/settings
cp -- "$repo/home/src/settings/m60-d1.txt" home/src/settings/
export CARGO_HOME="$root/cargo" CARGO_TARGET_DIR="$root/target" CARGO_BUILD_JOBS=3
mkdir "$CARGO_HOME"
ln -s -- "${LUMO_SOURCES:-$repo/sources}/vendor" vendor
printf '%s\n' '[source.crates-io]' 'replace-with = "vendor"' '[source.vendor]' \
    'directory = "vendor"' > "$CARGO_HOME/config.toml"
inject=(python3 -BI "$here/link.py" "$root")
reject() {
    if "${inject[@]}" 2> expected-error; then
        echo "Unexpected injection into an unverified copy" >&2
        exit 1
    fi
    grep -Fq -- "$1" expected-error
    [[ ! -e base/src/media/guest.rs && ! -e base/src/cue.rs ]]
    cmp -- base/src/media.rs "$repo/base/src/media.rs"
}
mv base/src/worker.rs saved.rs
ln -s ../../saved.rs base/src/worker.rs
reject 'private regular copy'
unlink base/src/worker.rs
ln saved.rs base/src/worker.rs
reject 'private regular copy'
unlink base/src/worker.rs
printf 'unrecognized source\n' > base/src/worker.rs
reject 'Unexpected guest source'
mv saved.rs base/src/worker.rs
for name in web.rs main.rs tv/hub/web.rs; do
    mv "base/src/$name" saved.rs
    printf 'unrecognized source\n' > "base/src/$name"
    reject 'Unexpected guest source'
    mv saved.rs "base/src/$name"
done
reject_combination() {
    if "${inject[@]}" "$@" 2> expected-error; then
        echo "Independent fixtures must never be combined." >&2
        exit 1
    fi
    grep -Fq 'not allowed with argument' expected-error
}
reject_combination --controls --litefin
reject_combination --controls --litefin-seek
reject_combination --litefin --litefin-seek
flags=(--quiet --locked --offline --manifest-path base/Cargo.toml)
for variant in default --litefin --controls --litefin-seek; do
    echo "Checking $variant"
    if [[ $variant == default ]]; then
        "${inject[@]}"
        cmp -- "$here/visit.rs" base/src/cue.rs
    else
        # Reset only the changed files of this private copy.
        unlink base/src/cue.rs
        unlink base/src/media/guest.rs
        cp -R "$repo/base/src" base/
        "${inject[@]}" "$variant"
    fi
    cmp -- "$here/guest.rs" base/src/media/guest.rs
    if [[ $variant == --controls ]]; then
        cmp -- "$here/controls.rs" base/src/cue.rs
    elif [[ $variant == --litefin-seek ]]; then
        grep -Fxq 'const LITEFIN_SEEK: bool = true;' base/src/cue.rs
        grep -Fq 'cue::Trial::new(id == "litefin"' base/src/web.rs
        grep -Fq 'trial.wake_on_load = Some(self.events.clone());' base/src/web.rs
        grep -Fq 'visit.id == "litefin"' base/src/tv/hub/web.rs
        grep -Fq 'pub fn cue_shown(' base/src/tv/hub/web.rs
    fi
    rustfmt --edition 2024 --check base/src/media/guest.rs base/src/cue.rs "$here/retire.rs"
    cargo clippy "${flags[@]}" --lib --tests -- -D warnings
    cargo test "${flags[@]}" --lib -- media:: worker:: tv::hub::web::tests
    cargo test "${flags[@]}" --bin lumo-base -- web::
done
