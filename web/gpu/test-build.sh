#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Host checks only. Run from the private ARM SDK build tree, or use
# "baseline" with HUB_BASE set to a verified software receiver release
# in a private project step. Use "rights" for the post-mount hand-off
# in a private Linux user namespace. Neither option uses an SDK or GPU.
set -euo pipefail
umask 077
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
sdk=$(pwd -P)
scratch=$(realpath -e -- "${TMPDIR:?Use a private build tree in /var/tmp.}")
[[ $(dirname -- "$scratch") == /var/tmp && $(stat -c '%a:%u' "$scratch") == "700:$UID" ]] || exit 2
case "${1:-}" in
    '') [[ $# == 0 && "$sdk/" == "$scratch/"* ]] || exit 2 ;;
    rights) [[ $# == 1 ]] || exit 2 ;;
    baseline) [[ $# == 1 && ${HUB_BASE:-} == /* ]] || exit 2 ;;
    *) exit 2 ;;
esac
work=$(mktemp -d "$scratch/graphics-check.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
if [[ ${1:-} == rights ]]; then
    clang -Wall -Wextra -Werror "$here/test-supervisor.c" -o "$work/supervisor"
    cd "$work"
    timeout --kill-after=2 20 unshare --map-root-user --map-auto --net --pid \
        --fork --mount-proc --kill-child ./supervisor
    echo 'The graphics supervisor and renderer dropped privileges and released both locks.'
    exit
fi
if [[ $# == 0 ]]; then
# Exercise only the supervisor wait logic on ordinary host children.
# Never enter the launcher or open a device. No target code runs here.
clang -Wall -Wextra -Werror -I"$here" -x c - -o "$work/supervisor" <<'TEST'
#define main unused_launcher
#include "boot.c"
#undef main
int constrain(int online) { (void)online; return -1; }
int main(void) {
    sigset_t events, previous;
    alarm(5);
    watch(&events, &previous);
    int first = open(".", O_RDONLY | O_DIRECTORY);
    int second = open(".", O_RDONLY | O_DIRECTORY);
    TRY(first);
    TRY(second);
    TRY(acquire(first));
    if (!acquire(second) || errno != EWOULDBLOCK)
        return 2;
    pid_t previous_owner = fork();
    TRY(previous_owner);
    if (!previous_owner) {
        close(second);
        usleep(50000);
        _exit(0);
    }
    close(first);
    TRY(acquire(second));
    close(second);
    TRY(waitpid(previous_owner, NULL, 0));
    for (int cancel = 0; cancel <= 1; ++cancel) {
        pid_t child = fork();
        TRY(child);
        if (!child) {
            TRY(sigprocmask(SIG_SETMASK, &previous, NULL));
            if (cancel)
                sleep(2);
            _exit(7);
        }
        if (cancel)
            TRY(kill(getpid(), SIGTERM));
        int status = supervise(child, &events);
        if (status != (cancel ? 35 : 7) || waitpid(child, NULL, WNOHANG) != -1 || errno != ECHILD)
            return 1;
    }
    return 0;
}
TEST
(cd "$work" && ./supervisor)
echo 'The graphics supervisor reaped both normal and cancelled children.'
for pass in one two; do
    mkdir "$work/$pass"
    cd "$work/$pass"
    for name in sysroot mini mesa; do ln -s "$sdk/$name" .; done
    bash "$here/build.sh" window
done
for name in boot renderer libMali.so liblumo_window.so; do
    cmp "$work/one/gpu/$name" "$work/two/gpu/$name"
done
bash "$here/build.sh" offscreen
# A measurement executable cannot replace a production program, even
# if it has been renamed. Unexpected extra files must also be rejected.
for name in boot samples timing measure; do
    cp -a gpu "$name"
    case $name in
        boot|measure) cp "gpu-offscreen/$name" "$name/$name" ;;
        *) cp "gpu-offscreen/$name" "$name/renderer" ;;
    esac
    if python3 -B "$here/verify.py" window "$name" >"$work/check" 2>&1; then
        echo "The window verifier accepted $name." >&2
        exit 1
    fi
    grep -q '^ValueError: ' "$work/check"
done
echo 'Two identical graphics builds. Mixed window and diagnostic files rejected.'
fi

# Exercise only the release wrapper's preflight. No fetcher or release
# tools are present in this scratch fixture, even if a guard regresses.
mkdir -p "$work"/{fixture/web,fixture/base/src,tree/bin,tree/etc/licenses}
cp "$here"/../{build.sh,baseline.py} "$work/fixture/web/"
echo 'original receiver' >"$work/tree/bin/lumo-cast"
chmod 755 "$work/tree/bin/lumo-cast"
touch "$work/tree/bin/libcast_lumo.so"
tar -cf "$work/input.tar" -C "$work" tree
stops_at() {
    local graphics=window
    if [[ $mode == baseline ]]; then graphics=off; fi
    if LUMO_WEB_GPU=$graphics WEB_SCOPE=runtime HUB_BASE="$work/input.tar" OUT="$work/support" \
       bash "$work/fixture/web/build.sh" >"$work/check" 2>&1; then
        echo 'The preflight fixture reached an actual release.' >&2
        exit 1
    fi
    grep -qF "$1" "$work/check" || { cat "$work/check" >&2; exit 1; }
}
mode=${1:-}
stops_at 'withdrawn Cast player'
touch "$work/SUPERSEDED"
stops_at 'Use a current, verified release archive.'
rm "$work/SUPERSEDED"
ln -s absent "$work/SUPERSEDED"
stops_at 'Use a current, verified release archive.'
rm "$work/SUPERSEDED" "$work/tree/bin/libcast_lumo.so"
mkdir "$work/retired"
mv "$work/input.tar" "$work/retired/"
ln -s retired/input.tar "$work/input.tar"
touch "$work/retired/SUPERSEDED"
stops_at 'Use a current, verified release archive.'
unlink "$work/input.tar"
tar -cf "$work/input.tar" -C "$work" tree
src="$work/fixture/base/src"
touch "$src/worker.rs"
echo 'mod media;' >"$src/lib.rs"
stops_at 'matching Web-only source snapshot'
echo 'pub mod player;' >"$src/lib.rs"
echo 'use crate::media::Player;' >"$src/worker.rs"
stops_at 'matching Web-only source snapshot'
echo 'use crate::player::Player;' >"$src/worker.rs"
echo 'raise SystemExit("fixture preflight passed")' >"$work/fixture/web/fetch.py"
stops_at 'fixture preflight passed'
echo 'A pre-bridge release still requires matching sources.'

if [[ $mode == baseline ]]; then
    # Use only the three common build products. Never unpack an owner's
    # archive or copy any settings, version file or access credentials.
    root=$(realpath -e "$here/../..")
    python3 -BI "$root/web/baseline.py" "$HUB_BASE"
    for name in bin/lumo-cast bin/libcast_lumo.so etc/licenses/FFmpeg-LICENSE; do
        tar -xOf "$HUB_BASE" "tree/$name" > "$work/tree/$name"
        chmod 644 "$work/tree/$name"
    done
    chmod 755 "$work/tree/bin/lumo-cast"
    tar -cf "$work/input.tar" -C "$work" tree
    stops_at 'matching software receiver'
    (
        cd "$root"
        cp -R --parents base/src line/src cast/{Cargo.toml,Cargo.lock,build.rs,codec.c,src} "$work/fixture"
    )
    stops_at 'fixture preflight passed'
    check=(python3 -BI "$work/fixture/web/baseline.py" "$work/input.tar")
    "${check[@]}" "$HUB_BASE"
    for name in base/src/worker.rs base/src/media/audio.rs cast/src/player.rs line/src/cast/media.rs; do
        printf '\n' >> "$work/fixture/$name"
        stops_at 'matching software receiver'
        cp "$root/$name" "$work/fixture/$name"
    done
    sed -i 's/^mod media;$/\/\/ mod media;/' "$src/lib.rs"
    stops_at 'matching software receiver'
    cp "$root/base/src/lib.rs" "$src/lib.rs"
    cp "$work/input.tar" "$work/saved.tar"
    for name in bin/lumo-cast bin/libcast_lumo.so etc/licenses/FFmpeg-LICENSE; do
        mv "$work/tree/$name" "$work/good"
        tar -cf "$work/input.tar" -C "$work" tree
        stops_at 'withdrawn Cast player'
        cp "$work/good" "$work/tree/$name"
        printf x >> "$work/tree/$name"
        tar -cf "$work/input.tar" -C "$work" tree
        stops_at 'withdrawn Cast player'
        mv "$work/good" "$work/tree/$name"
    done
    cp "$work/saved.tar" "$work/input.tar"
    tar -rf "$work/input.tar" -C "$work" tree/bin/libcast_lumo.so
    stops_at 'withdrawn Cast player'
    mv "$work/saved.tar" "$work/input.tar"
    rm "$work/tree/bin/libcast_lumo.so" "$work/tree/etc/licenses/FFmpeg-LICENSE"
    echo 'original receiver' > "$work/tree/bin/lumo-cast"
    tar -cf "$work/changed.tar" -C "$work" tree
    if "${check[@]}" "$work/changed.tar" >"$work/check" 2>&1; then exit 1; fi
    grep -qF 'Web build changed the saved Cast receiver.' "$work/check"
    echo 'Matching software receiver accepted. Mixed releases, sources and changed output rejected.'
fi
