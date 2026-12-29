#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Pass a reproducible unsigned ARM lumo-first, with no device material.
set -euo pipefail
umask 077
here=$(cd "$(dirname "$0")/.." && pwd)
program=$(realpath -e "$1")
scratch=$(mktemp -d "$TMPDIR/owner-drive.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
cd "$scratch"
export OWNER="$scratch/owner" SSH=false
mkdir owner drive sample
openssl genpkey -algorithm Ed25519 -out owner/owner.pem
{
    cat "$program"
    printf 'Lumo owner key\n\0'
    openssl pkey -in owner/owner.pem -pubout -outform DER | tail -c32
} >owner/lumo-first
TEST_ADDITIONS=yes bash "$here/tests/release.sh" sample body dummy >owner/release.tar
printf 'Lumo restore 1\n\0' >magic
cat magic owner/release.tar >message
openssl pkeyutl -sign -rawin -in message -inkey owner/owner.pem -out signature
cat magic signature owner/release.tar >owner/lumo-restore.bin
write_drive() { bash "$here/alone.sh" root@tv.invalid drive drive; }
reject() {
    if write_drive >report 2>&1; then echo 'Invalid restore drive accepted.' >&2; exit 1; fi
    cmp expected drive/lumo-restore.bin
    [[ $(find drive -maxdepth 1 -type f | wc -l) == 1 ]]
}
write_drive
cp owner/lumo-restore.bin expected
cmp expected drive/lumo-restore.bin
# Simulate a drive that runs out of space in the middle of the copy.
(ulimit -f 4; reject)
for file in owner/lumo-first owner/release.tar owner/lumo-restore.bin; do
    cp "$file" clean
    truncate -s -1 "$file"
    reject
    mv clean "$file"
done
cp owner/lumo-restore.bin clean
printf 'untrusted bytes' | dd of=owner/lumo-restore.bin bs=1 seek=16 conv=notrunc status=none
reject
truncate -s 67108865 owner/lumo-restore.bin
reject
mv clean owner/lumo-restore.bin
cp owner/lumo-first clean
{ head -c 64 clean; tail -c 48 clean; } >owner/lumo-first
reject
mv clean owner/lumo-first
touch owner/SUPERSEDED
reject
rm owner/SUPERSEDED
mv drive/lumo-restore.bin saved
ln -s ../saved drive/lumo-restore.bin
if write_drive >report 2>&1; then exit 1; fi
cmp saved expected
[[ -L drive/lumo-restore.bin ]]
echo 'Refused the wrong reader, altered files, wrong signature, withdrawal, oversize and a linked destination.'

mkdir next batch
TEST_ADDITIONS=yes bash "$here/tests/release.sh" next updated dummy >next/release.tar
python3 -BI "$here/release.py" next/release.tar --installed owner/release.tar --stage-update candidate >/dev/null
bash "$here/alone.sh" root@tv.invalid drive batch candidate --from owner/release.tar
cmp next/release.tar <(tail -c +81 batch/lumo-restore.bin)
cmp saved expected
echo 'Signed the forward package with the saved reader and left the previous drive alone.'
