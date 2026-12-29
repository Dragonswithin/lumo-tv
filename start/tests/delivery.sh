#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Run by distribution.sh with its disposable key, release and receipts.
# Real OpenSSH over pipes and file delivery via a FAT32 image. The server
# runs the actual verifier and models only the TV's login and restart.
# distribution.sh tests the latter separately in a private mount namespace.
set -euo pipefail
umask 077
here=$(cd "$(dirname "$0")/.." && pwd)
[[ $(id -u) != 0 && $PWD == "$TMPDIR"/delivery.* && -O $PWD ]]
mkdir -m 700 accounts fixture checks
cp "$here"/{install.sh,release.py,withdrawn.txt,distribute.py} checks/
cp package version verified damaged checks/
printf 'lumotest:x:%s:%s:Lab:/fixture:/bin/sh\nsshd:x:3999:3999:ssh:/fixture:/bin/false\n' \
    "$(id -u)" "$(id -g)" >accounts/passwd
printf 'lumotest:x:%s:\nsshd:x:3999:\n' "$(id -g)" >accounts/group
printf 'passwd: files\ngroup: files\nhosts: files\n' >accounts/nsswitch.conf
truncate -s 128M scratch.fat
mkfs.fat -F 32 scratch.fat >/dev/null
mcopy -i scratch.fat package ::lumo-install.bin
mcopy -i scratch.fat ::lumo-install.bin checks/lumo-install.bin
cmp package checks/lumo-install.bin
rm scratch.fat
printf '#!/bin/sh\nexit 0\n' >checks/sleep
cat >checks/session <<'SERVER'
#!/usr/bin/env bash
set -euo pipefail
cd /fixture
line=$SSH_ORIGINAL_COMMAND
line=${line#*; }
echo "$1" >> logins
state() {
    if [[ -f started ]]; then
        echo 'runs lumo'
        if [[ -f kept ]]; then echo 'next lumo'; echo 'later lumo'
        else echo 'next original'; echo 'later original'; fi
        cat /checks/version
        echo 'own login on'
        echo 'keys for the own login 1'
        echo 'new version no'
        echo 'signed release yes'
        if [[ ! -f kept ]]; then printf 'trial %064d\n' 1; fi
    elif [[ -f returned ]]; then
        printf '%s\n' 'runs original' 'next original' 'later original'
        cat /checks/version
        echo 'new version no'
        echo 'signed release yes'
    else
        printf '%s\n' 'runs original' 'next original' 'later original' 'version unknown' \
            'own login on' 'keys for the own login 1' 'new version yes'
    fi
}
if [[ $1 = 2222 ]]; then
    [[ -f started && $line = '/system/lumo/lumo-start status' ]]
    if [[ -f disagree ]]; then state | sed 's/^version .*/version older/'
    elif [[ -f rebooted ]]; then state | sed '/^trial /s/1$/2/'
    else state; fi
    exit
fi
t=/tmp/lumo-trial.
case $line in
    'umask 077 && mktemp -d /tmp/lumo-trial.XXXXXXXXXX')
        mktemp -d "$t"XXXXXXXXXX >location
        cat location
        exit ;;
esac
place=$(cat location)
[[ $place == "$t"?????????? ]]
program=$place/lumo-start
case $line in
    "umask 077 && cat > '$program' && chmod 700 '$program'")
        cat > "$program"
        cmp "$program" /checks/verified
        chmod 700 "$program" ;;
    "cat '$program'") cat "$program" ;;
    "rm -f '$program' && rmdir '$place'") rm -f "$program"; rmdir "$place" ;;
    "$program stage-signed '-'")
        "$program" inspect-signed -
        echo stream >received ;;
    "$program stage-signed '/checks/lumo-install.bin'")
        "$program" inspect-signed /checks/lumo-install.bin
        echo drive >received ;;
    "$program stage-signed '/fixture/lumo-install.bin'")
        "$program" inspect-signed /fixture/lumo-install.bin
        exit 91 ;;
    'wifi=/data/wifi/wpa_supplicant.conf'*'lumo-net carry='*) test -f received ;;
    "$program install") cmp "$program" /checks/verified; touch installed ;;
    '/system/lumo/lumo-start allow')
        test -f installed
        cmp - owner.pub
        cp owner.pub allowed ;;
    *'cat /system/lumo/access/host_key.pub') cat host2222.pub ;;
    'cat /proc/sys/kernel/random/boot_id') cat boot ;;
    '/system/lumo/lumo-start next lumo original') test -f allowed; touch armed ;;
    '/system/lumo/lumo-start next original') touch returning ;;
    '/system/lumo/lumo-start restart')
        if [[ -f returning ]]; then
            test -f started
            rm started returning
            echo back >boot
            touch returned
        else
            test -f armed
            echo after >boot
            touch started
        fi ;;
    'for at in /data/lumo-cast /data/lumo-extras /data/lumo-hub /data/lumo-player;'*)
        test -f installed
        printf '4K\t/data/lumo-player\n' ;;
    "$program remove && rm -rf /data/lumo-system /data/lumo /data/lumo-net /data/lumo-phone && sync")
        test ! -e erase
        test -f returned
        test ! -f started
        cmp "$program" /checks/verified
        touch removed ;;
    "$program remove && rm -rf /data/lumo-system /data/lumo /data/lumo-net /data/lumo-phone /data/lumo-cast /data/lumo-extras /data/lumo-hub /data/lumo-player && sync")
        test -f erase
        test -f returned
        test ! -f started
        cmp "$program" /checks/verified
        touch removed ;;
    'cat /proc/sys/kernel/random/boot_id; /system/lumo/lumo-start status')
        cat boot
        state ;;
    'test ! -x /system/lumo/lumo-start || /system/lumo/lumo-start status') state ;;
    "/system/lumo/lumo-start approve-signed $(printf '%064d' 1)")
        test -f started
        test ! -e changing
        touch kept ;;
    *) echo 'Unexpected test operation' >&2; exit 64 ;;
esac
SERVER
chmod 755 checks/{sleep,session}
exec bwrap --unshare-all --new-session --die-with-parent --clearenv \
    --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/lib /lib64 --symlink usr/bin /bin \
    --dev /dev --proc /proc --dir /var --dir /var/empty --dir /run --dir /run/sshd --dir /tmp \
    --bind "$PWD/fixture" /fixture --ro-bind "$PWD/accounts" /etc --ro-bind "$PWD/checks" /checks \
    --setenv HOME /fixture --setenv PATH /checks:/usr/bin --setenv TMPDIR /fixture --setenv LANG C \
    --setenv LUMO_RELEASE_PUBLIC_KEY "$LUMO_RELEASE_PUBLIC_KEY" --setenv LUMO_RELEASE_NUMBER "$LUMO_RELEASE_NUMBER" \
    --chdir /fixture -- timeout 140 bash -euo pipefail <<'LAB'
for file in host22 host2222 owner; do
    ssh-keygen -q -t ed25519 -N '' -C test -f "$file"
done
printf 'test-set ' >known
cat host22.pub >>known
for port in 22 2222; do
    auth=owner.pub
    if [[ $port = 2222 ]]; then auth=allowed; fi
    cat >"server$port" <<EOF
HostKey /fixture/host$port
AuthorizedKeysFile /fixture/$auth
AllowUsers lumotest
DisableForwarding yes
PermitTTY no
PermitRootLogin no
UsePAM no
PasswordAuthentication no
KbdInteractiveAuthentication no
AuthenticationMethods publickey
LogLevel ERROR
ForceCommand /checks/session $port
EOF
done
cat >config <<'EOF'
Host test-set
    User lumotest
    BatchMode yes
    StrictHostKeyChecking yes
    IdentitiesOnly yes
    IdentityAgent none
    GlobalKnownHostsFile /dev/null
    UserKnownHostsFile /fixture/known
    IdentityFile /fixture/owner
    ProxyCommand /usr/bin/sshd -ei -f /fixture/server%p
EOF
# An existing multiplexed connection must never count as a fresh login.
export SSH='ssh -F /fixture/config -o ControlPath=/fixture/preexisting' KEYS=/fixture/owner.pub
install_trial() { sh /checks/install.sh test-set "$@"; }
refuse() {
    if install_trial "$@" >response 2>&1; then echo "Invalid trial accepted: $1"; exit 1; fi
    [[ ! -e kept ]]
}
echo before >boot
cp /checks/damaged lumo-install.bin
refuse try-usb /checks/package '/fixture/../fixture/lumo-install.bin'
refuse try-usb /checks/package '/fixture/bad name/lumo-install.bin'
refuse try-signed /checks/damaged
KEYS=/fixture/owner refuse try-signed /checks/package
[[ ! -e logins ]]
refuse try-usb /checks/package /fixture/lumo-install.bin
[[ ! -e received ]]
refuse try-usb /checks/package /checks/lumo-install.bin <<<no
[[ ! -e installed && ! -e armed && $(cat received) == drive ]]
for method in drive stream; do
    rm -f installed allowed armed started kept received returned removed
    echo before >boot
    if [[ $method = drive ]]; then
        install_trial try-usb /checks/package /checks/lumo-install.bin <<<removed
    else
        install_trial try-signed /checks/package
    fi
    [[ -f started && ! -e kept && $(cat received) == "$method" ]]
    cmp owner.pub allowed
    [[ ! -d $(cat location) ]]
    # A connection from before this trial and a different version of
    # the fallback cannot make it permanent.
    refuse keep
    refuse keep /checks/damaged
    refuse lumo
    mv allowed withheld
    refuse keep /checks/package
    mv withheld allowed
    for fault in disagree rebooted changing; do
        touch "$fault"
        refuse keep /checks/package
        rm "$fault"
    done
    mv owner.pub primary
    refuse keep /checks/package
    mv primary owner.pub
    install_trial keep /checks/package
    [[ -f kept ]]
    command=(remove-signed /checks/package)
    rm -f erase
    if [[ $method == stream ]]; then
        touch erase
        command+=(--with-data)
        expect="These go as well"
    else
        expect="These stay on the TV"
    fi
    if install_trial "${command[@]}" <<<no >response 2>&1; then exit 1; fi
    grep -F "$expect" response | grep -qF /data/lumo-player
    [[ ! -e removed && -f started ]]
    install_trial "${command[@]}" <<<yes
    [[ -f returned && -f removed && ! -d $(cat location) ]]
    echo "Verified both fresh logins and a return with a signed package for $method."
done
[[ $(grep -cx 2222 logins) -ge 6 ]]
[[ ! -e preexisting && -z $(ls -A /tmp) ]]
LAB
