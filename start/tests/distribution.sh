#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Disposable keys, a synthetic release and two empty simulated sets.
# Run inside project_step.py with the usual offline Cargo configuration.
set -euo pipefail
umask 077
here=$(cd "$(dirname "$0")/.." && pwd)
[[ -n $TMPDIR && -n $CARGO_TARGET_DIR ]]
work=$(mktemp -d "$TMPDIR/delivery.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd "$work"

reject() {
    if "$@" >report 2>&1; then
        echo "Unexpected acceptance by $1" >&2
        exit 1
    fi
}
tool() { python3 -BI "$here/distribute.py" "$@"; }
sign() { openssl pkeyutl -sign -inkey ephemeral.key -rawin -in "$1" -out "$2"; }
openssl genpkey -algorithm Ed25519 -out ephemeral.key
key=$(openssl pkey -in ephemeral.key -pubout -outform der | tail -c 32 | od -An -tx1 | tr -d ' \n')
[[ "$key" =~ ^[0-9a-f]{64}$ ]]
export LUMO_RELEASE_NUMBER=7 LUMO_RELEASE_PUBLIC_KEY="$key"
cargo build -q --manifest-path "$here/Cargo.toml" --bin lumo-start --locked --offline
start="$CARGO_TARGET_DIR/debug/lumo-start"
mkdir sample
bash "$here/tests/release.sh" sample synthetic >untrusted.tar
rm -r sample/tree
cp "$start" sample/programs/lumo-start
# A private mount exercises the actual approval state machine. Only
# host-key creation is simulated. The transport test uses OpenSSH.
cat >sample/programs/lumo-hostkey <<'KEY'
#!/bin/sh
if [ "$1" = -y ]; then exec grep -q synthetic "$3"; fi
echo synthetic > "$4"
echo public > "$4.pub"
KEY
build_tar() {
    bash "$here/tree.sh" sample/programs "$1"
    (cd "$(dirname "$1")"; tar --format=ustar --numeric-owner --mtime=@0 --owner=0 --group=0 --sort=name -cf - tree)
}
build_tar sample/tree >reversible.tar
mkdir copy
build_tar copy/tree >rebuilt.tar
cmp reversible.tar rebuilt.tar
mkdir owner
bash "$here/tests/release.sh" owner synthetic private >owner.tar
reject tool request owner.tar forbidden --number 7
[[ ! -e forbidden ]]
tool request reversible.tar request --number 7 >contents
sign request signature
tool finish request signature package --key "$key" --number 7 >checked
cmp checked contents
tool verify package --key "$key" --number 7 --starter verified >received
cmp contents received
cmp verified "$start"
[[ -x verified ]]
reject tool verify package --key "$key" --number 7 --starter verified
reject tool verify package --key "$key" --number 6
"$start" inspect-signed package >version
"$start" inspect-signed - <package | cmp version -
grep -Eq '^version [0-9a-f]{12}$' version
echo 'Public archive and exact starter verified through both readers.'

# Corruption in transit, wrong trust anchor, incomplete transfers and
# untrusted paths. An environment variable cannot retarget this starter.
openssl genpkey -algorithm Ed25519 -out other.key
other=$(openssl pkey -in other.key -pubout -outform der | tail -c 32 | od -An -tx1 | tr -d ' \n')
reject tool verify package --key "$other" --number 7
reject tool verify package --key "$key" --number 07
reject tool verify package --key "$key" --number 18446744073709551616
openssl pkeyutl -sign -rawin -inkey other.key -in request -out other.sig
cat request other.sig >wrong-key
tool request reversible.tar earlier --number 6 >/dev/null
sign earlier earlier.sig
cat earlier earlier.sig >wrong-number
head -c -1 package >interrupted
cp package damaged
printf 'broken' | dd of=damaged bs=1 seek=100 conv=notrunc status=none
ln -s package link
mkfifo pipe
for bad in wrong-key wrong-number interrupted damaged reversible.tar link pipe; do
    reject tool verify "$bad" --key "$key" --number 7 --starter refused
    [[ ! -e refused ]]
    reject env LUMO_RELEASE_PUBLIC_KEY="$other" LUMO_RELEASE_NUMBER=6 "$start" inspect-signed "$bad"
done
reject "$start" inspect-signed - <interrupted
# Even an authentic signature cannot change the layout or allow a
# different starter. Use a valid but unrelated one from release.sh.
reject tool finish request other.sig forged --key "$key" --number 7
[[ ! -e forged ]]
tool request untrusted.tar foreign --number 7 >/dev/null
sign foreign foreign.sig
cat foreign foreign.sig >different
reject "$start" inspect-signed different
cp reversible.tar appended
echo 'extra member' >unexpected
tar --format=ustar --numeric-owner --mtime=@0 --owner=0 --group=0 -rf appended unexpected
for invalid in owner.tar appended; do
    head -c "$(($(stat -c %s request)-$(stat -c %s reversible.tar)))" request >header
    cat header "$invalid" >message
    sign message proof
    cat message proof >sealed
    reject tool verify sealed --key "$key" --number 7
    reject "$start" inspect-signed sealed
done
echo 'Both readers refused incomplete, changed, misplaced and unauthenticated releases.'

if [[ ${LUMO_CHECK_TRANSPORT:-} = 1 ]]; then
    bash "$here/tests/delivery.sh"
fi
export -f reject
unshare --user --map-root-user --mount bash -euo pipefail -s "$start" <<'WORLD'
umask 022
for path in mounted stream; do
    tv=$PWD/$path
    mkdir -p "$tv"/{system,dev,tmp,proc,data}
    at=$tv/data/lumo-system
    start() { "$start_bin" "root=$tv" "$@"; }
    start_bin=$1
    echo '0x68 ' > "$tv/tmp/boardid"
    echo '0x27 ' > "$tv/tmp/panelid"
    echo 'Linux version 3.10.0 #1 SMP Mon Dec 7 11:31:25 CST 2020' > "$tv/proc/version"
    mount -t tmpfs system "$tv/system"
    mkdir "$tv/system/bin"
    printf '#!/bin/sh\necho reports > /dev/null\n' > "$tv/system/bin/process_coredump.sh"
    chmod 755 "$tv/system/bin/process_coredump.sh"
    echo unrelated > "$tv/system/bin/process_coredump.new"
    touch -d @1234567890.123456789 "$tv/system/bin/process_coredump.sh"
    echo original > "$tv/system/bin/run_plfapp.sh"
    chmod 755 "$tv/system/bin/run_plfapp.sh"
    mount --options-source disable -o remount,ro "$tv/system"
    before() { (cd "$tv/system"; find . -type f -exec stat -c '%n %a %u %y' {} + -exec sha256sum {} + | sort); }
    before >saved
    stage() {
        if [[ $path == mounted ]]; then start stage-signed "$PWD/package"
        else start stage-signed - <package; fi
    }
    reject start update <reversible.tar
    reject start stage-signed - <interrupted
    reject start stage-signed wrong-key
    [[ ! -e $at ]]
    echo '0x17 ' > "$tv/tmp/panelid"
    reject stage
    echo '0x27 ' > "$tv/tmp/panelid"
    [[ ! -e $at ]]
    mount -t tmpfs -o size=64k data "$tv/data"
    reject stage
    [[ ! -e $at/new && ! -e $at/new.part ]]
    umount "$tv/data"
    mkdir -p "$at/new.part/bin"
    echo owner > "$at/new.part/bin/other"
    reject stage
    grep -qx owner "$at/new.part/bin/other"
    rm "$at/new.part/bin/other"
    ln -s "$PWD/package" "$at/new.part/bin/lumo-base"
    reject stage
    [[ -L $at/new.part/bin/lumo-base ]]
    rm "$at/new.part/bin/lumo-base"
    echo other > "$at/new.part/bin/lumo-base"
    reject stage
    head -c3 sample/tree/bin/lumo-base > "$at/new.part/bin/lumo-base"
    stage | cmp version -
    stage | cmp version -
    diff -r --no-dereference sample/tree "$at/new"
    [[ ! -e $at/new.part ]]
    touch "$at/new/foreign"
    reject stage
    rm "$at/new/foreign"
    before | diff -u saved -
    # An independent owner login adds a one-shot trial. The following
    # start automatically loads the preserved system without Lumo.
    start install
    # A dropped SSH session here can repeat only this same first setup.
    stage | cmp version -
    reject start next lumo
    reject start next original lumo
    reject start next lumo lumo
    reject start approve-signed none
    mkdir -p "$tv/proc/sys/kernel/random"
    boot="$tv/proc/sys/kernel/random/boot_id"
    echo 00000000-0000-4000-8000-000000000001 > "$boot"
    echo 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB user@test' | start allow
    start next lumo original
    reject stage
    start choose
    # With -q, grep would leave at the first match, and the starter could not write the rest.
    start status | grep '^version ' | cmp version -
    start status | grep -x 'next original' >/dev/null
    grep -qx original "$tv/system/original/bin/run_plfapp.sh"
    start status | grep -x 'signed release yes' >/dev/null
    reject start next lumo
    reject start next original lumo
    trial=$(start status | sed -n 's/^trial //p')
    [[ "$trial" =~ ^[a-f0-9]{64}$ ]]
    reject start approve-signed wrong
    echo malformed > "$boot"
    reject start approve-signed "$trial"
    echo 00000000-0000-4000-8000-000000000002 > "$boot"
    reject start approve-signed "$trial"
    next=$(start status | sed -n 's/^trial //p')
    [[ "$next" =~ ^[a-f0-9]{64}$ && $next != "$trial" ]]
    mv "$at/plan" "$at/plan.test"
    reject start approve-signed "$next"
    mv "$at/plan.test" "$at/plan"
    mkdir "$at/new"
    reject start approve-signed "$next"
    rmdir "$at/new"
    start status | grep -x 'next original' >/dev/null
    if [[ $path = stream ]]; then
        # Two healthy logins alone cannot approve an unresponsive
        # Base. An answer on another boot cannot approve it either.
        reject start approve-signed "$next"
        grep -q 'Base did not respond' report
        start status | grep -x 'next original' >/dev/null
        python3 -BI - "$start_bin" "$tv" "$next" "$boot" <<'BASE'
import pathlib, socket, subprocess, sys

binary, tv, trial, name = sys.argv[1:]
boot = pathlib.Path(name)
previous = boot.read_bytes()
base = pathlib.Path(tv, 'tmp', 'lumo-base')
base.mkdir()
place = base / 'socket'
with socket.socket(socket.AF_UNIX) as server:
    server.bind(str(place))
    server.listen(1)
    server.settimeout(4)
    for case in ('truncated', 'changed', 'live'):
        with subprocess.Popen([binary, 'root=' + tv, 'approve-signed', trial],
                              stderr=subprocess.PIPE) as command:
            with server.accept()[0] as client:
                client.settimeout(4)
                assert client.makefile('rb').readline() == b'{"order":"nothing"}\n'
                if case == 'changed':
                    boot.write_text('00000000-0000-4000-8000-000000000003\n')
                if case == 'truncated':
                    client.sendall(b'{"failed":')
                else:
                    client.sendall(b'{"failed":"nothing"}\n')
            _, message = command.communicate(timeout=4)
            if case == 'live':
                assert command.returncode == 0
            else:
                expected = b'no longer running' if case == 'changed' else b'Base did not respond'
                assert command.returncode != 0 and expected in message
                status = subprocess.check_output([binary, 'root=' + tv, 'status'])
                assert b'next original\n' in status
                boot.write_bytes(previous)
place.unlink()
base.rmdir()
BASE
        start status | grep -x 'next lumo' >/dev/null
        reject start approve-signed "$next"
        start next original
    fi
    umount -l "$tv/system"
    start choose
    reject stage
    grep -qx original "$tv/system/bin/run_plfapp.sh"
    start remove
    before | diff -u saved -
    umount "$tv/system"
    echo "Verified $path delivery, interrupted attempts, storage refusal and exact return to original."
done
WORLD
