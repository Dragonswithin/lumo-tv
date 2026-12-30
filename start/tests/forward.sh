#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Two app builds, a single delivery and no device, network or production files.
set -euo pipefail
umask 077
room=$1
mkdir -p "$room"/{original,other,bin}
room=$(realpath "$room")
export room SSH="$room/recorder" RELEASE_READER
unset LUMO_RELEASE_PAIR

fake_build() {
    local name=$1 mode=$2
    echo "changed $name" >"$room/bin/lumo-$name"
    bash tools/hub-release.sh "$source" "$room/original/parts" "$room/bin" - "$room/$name" "--$mode" >/dev/null
    [[ ! -e $room/$name/rollback ]]
}
refuse() {
    if "$@" >"$room/out" 2>&1; then echo "Accepted a bad update" >&2; exit 1; fi
    [[ ! -e $room/contact ]]
}

start=$room/original/release.tar
bash start/tests/release.sh "$room/original" base original >"$start"
bash start/tests/release.sh "$room/other" replacement different >"$room/other/release.tar"
original=$(sha256sum <"$start")
source=$start
fake_build base base
source=$room/base/release.tar
fake_build phone phone
final=$room/phone/release.tar
stage() { python3 -BI start/release.py "$1" --installed "$start" --stage-update "$room/ready"; }

refuse stage "$room/other/release.tar"
grep -q 'different owner' "$room/out"
refuse stage "$start"
[[ ! -e $room/ready ]]
stage "$final" >/dev/null
refuse stage "$source"
cmp "$room/ready/release.tar" "$final"
[[ ! -e $room/ready/rollback ]]
export old target
read -r old target _ <"$room/ready/release.txt"
[[ "$old" == "$(tar -xOf "$start" tree/etc/version)" && "$target" == "$(tar -xOf "$final" tree/etc/version)" ]]
for name in base phone; do tar -xOf "$final" "tree/bin/lumo-$name" | cmp - "$room/bin/lumo-$name"; done

cat >"$SSH" <<'RECORDER'
#!/usr/bin/env bash
set -euo pipefail
cd "$room"
touch contact
status() {
    echo 'only system yes'
    if [[ -e started ]]; then echo "version $target"; else echo "version $old"; fi
    if [[ -e modern ]]; then echo 'checked update yes'; fi
    if [[ -e modern && -e started ]]; then echo 'kept no'; else echo 'kept yes'; fi
    if [[ -e late ]]; then echo 'another version waits yes'; else echo 'another version waits no'; fi
}
case ${!#} in
    *'lumo-start status') status ;;
    *'lumo-base focus')
        if [[ -f dark ]]; then echo '{"focus":{"page":"dark"}}'; else echo '{"focus":{"page":"menu"}}'; fi ;;
    *'lumo-start can-update') echo preflight >>actions; test -s modern; cat modern ;;
    *'lumo-start deploy standby')
        cmp - ready/release.tar
        touch started
        echo deploy >>actions ;;
    *'lumo-start trial-check') echo verified >>actions; echo standby ;;
    *'lumo-start release') cmp - ready/release.tar; echo sent >>actions ;;
    *'lumo-start restart')
        if [[ -f refuse-restart ]]; then touch late; exit 1; fi
        touch started; echo restart >>actions ;;
    *'read v < /system/original/lumo/next/etc/version'*"= '$target' && /system/bin/lumo-start settle")
        rm late; echo discarded >>actions ;;
    *'echo $start') echo initial ;;
    *'echo $start;'*) echo following; status ;;
    *) exit 71 ;;
esac
RECORDER
chmod 700 "$SSH"
update() {
    sleep() { :; }
    export -f sleep
    bash start/alone.sh tv.invalid update "$room/ready" --from "$1"
}
refuse update "$source"
for entry in components.json release.tar release.txt; do
    cp "$room/ready/$entry" "$room/intact"
    echo changed >>"$room/ready/$entry"
    refuse update "$start"
    mv "$room/intact" "$room/ready/$entry"
done
touch "$room/ready/SUPERSEDED"
refuse update "$start"
rm "$room/ready/SUPERSEDED"
# A withdrawn build can still identify the system being replaced.
touch "$room/original/SUPERSEDED"
update "$start" >/dev/null
[[ "$(cat "$room/actions")" == $'sent\nrestart' && "$(sha256sum <"$start")" == "$original" ]]
echo "One direct update and restart. Source archive unchanged. Wrong owner, wrong source and tampering refused."

# Neither the initial bridge nor an explicit refusal may send a byte.
rm "$room"/{started,actions}
touch "$room/refuse-restart"
if update "$start" >"$room/out" 2>&1; then exit 1; fi
[[ ! -e $room/late && $(cat "$room/actions") == $'sent\ndiscarded' ]]
rm "$room"/{actions,refuse-restart}
touch "$room/dark"
if update "$start" >"$room/out" 2>&1; then exit 1; fi
grep -q 'Switch on' "$room/out"
[[ ! -e $room/actions ]]
touch "$room/modern"
if update "$start" >"$room/out" 2>&1; then exit 1; fi
[[ $(cat "$room/actions") == preflight ]]
rm "$room/actions"
echo standby >"$room/modern"
update "$start" >"$room/out"
grep -q 'on trial' "$room/out"
[[ $(cat "$room/actions") == $'preflight\ndeploy\nverified' ]]
echo "An old sleeping TV and a refusal get no release. A standby update stays on trial."
