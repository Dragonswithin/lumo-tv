#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Two unsigned ARM readers, original first. All owner data and the TV are synthetic.
set -euo pipefail
umask 077
here=$(cd "$(dirname "$0")/.." && pwd)
old=$(realpath -e "$1")
new=$(realpath -e "$2")
! cmp -s "$old" "$new" || exit 1
scratch=$(mktemp -d "$TMPDIR/reader.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
cd "$scratch"
mkdir sample drive
bash "$here/tests/release.sh" sample body dummy >/dev/null
export OWNER="$scratch/owner" PROGRAMS="$scratch/sample/programs"
export PATH="$scratch:$PATH" SSH=mock-reader-tv
# Only the script under test calls sleep, while waiting for a simulated restart.
printf '#!/bin/sh\nexit 0\n' >sleep
cat >mock-reader-tv <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
status() {
    echo 'only system yes'
    echo "version $(tar -xOf "$OWNER/release.tar" tree/etc/version)"
    echo 'another version waits no'
    echo 'kept yes'
}
case "$*" in
    *"root@tv.invalid "*) ;;
    *) exit 1 ;;
esac
case "${!#}" in
    *"cat /system/bin/wifi/"*) echo stub ;;
    *"cat /system/lumo/access/"*) echo 'test dummy' ;;
    *"boot_id"*"status"*) echo two; status ;;
    *"boot_id"*) echo one ;;
    *"lumo-start status")
        if [[ -f before-first ]]; then echo 'only system no'; else status; fi ;;
    *"lumo-start check > /dev/null") cat >/dev/null ;;
    *"keys=/system/etc/"*) ;;
    *"/tmp/lumo-first check")
        cat >checked
        [[ ! -f fail-check ]] ;;
    *"lumo-start first")
        cat >received
        [[ ! -f lost-reply ]] ;;
    *"lumo-base focus") echo '{"focus":{"page":"menu"}}' ;;
    *"lumo-start release") cat >/dev/null ;;
    *"lumo-start restart") ;;
    *) exit 1 ;;
esac
MOCK
chmod 700 mock-reader-tv sleep
operate() { bash "$here/alone.sh" root@tv.invalid "$@" >report 2>&1; }
drive() { SSH=false operate drive drive; }
refuse() {
    if drive; then echo 'A drive used the wrong reader.' >&2; exit 1; fi
    cmp drive/lumo-restore.bin previous
}
# Before the first installation the only possible reader is the planned one.
install -m 700 "$old" "$PROGRAMS/lumo-first"
touch before-first
operate prepare
[[ ! -e owner/lumo-first ]]
cp owner/lumo-first.next planned
drive
grep -q 'planned reader' report
cmp owner/lumo-restore.bin drive/lumo-restore.bin
touch fail-check
if operate first; then exit 1; fi
[[ ! -e received && ! -e owner/lumo-first && ! -e owner/lumo-first.pending ]]
cmp planned checked
rm fail-check
operate first
cmp planned checked
cmp planned received
cmp received owner/lumo-first
[[ ! -e owner/parts/awaiting-first && ! -e owner/lumo-first.next ]]
rm before-first
echo 'Verified the planned drive, failed preflight and acknowledged first installation.'

# The ordinary update calls prepare too. Neither installs a reader.
install -m 700 "$new" "$PROGRAMS/lumo-first"
SSH=false operate prepare
cmp planned owner/lumo-first
cp owner/lumo-first.next candidate
! cmp -s planned candidate || exit 1
operate update
cmp planned owner/lumo-first
cmp candidate owner/lumo-first.next
# A bad candidate is irrelevant. A bad or missing installed record is decisive.
echo wrong >owner/lumo-first.next
drive
cp drive/lumo-restore.bin previous
cp candidate owner/lumo-first.next
mv owner/lumo-first installed
refuse
echo wrong >owner/lumo-first
refuse
mv installed owner/lumo-first
(
    flock -n 8
    refuse
    if SSH=false operate prepare; then exit 1; fi
) 8<owner
echo 'Verified preparation, update, both choices of invalid reader and owner locking.'

# An uncertain transfer blocks the drive. Acknowledgement promotes exactly
# what was sent, including on a TV with only Lumo and no stock utilities.
touch lost-reply
if operate first; then exit 1; fi
cmp candidate received
cmp received owner/lumo-first.pending
cmp planned owner/lumo-first
refuse
rm lost-reply
operate first
cmp received owner/lumo-first
cmp candidate owner/lumo-first
[[ ! -e owner/lumo-first.pending ]]
drive
cmp owner/lumo-restore.bin drive/lumo-restore.bin
# An older folder with only a saved reader is still usable.
operate first
cmp candidate received
echo 'Verified lost confirmation, exact promotion, the new drive and the legacy layout.'
