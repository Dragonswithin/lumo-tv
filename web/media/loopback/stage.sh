#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Install only into a private virtual card before sealing its filesystem.
set -euo pipefail
umask 077
ulimit -c 0
scratch=$(realpath -e -- "${TMPDIR:?Use project_step.py}")
assets=$(realpath -e -- "${LUMO_LOOP_ASSETS:-$scratch/loop-assets}")
other=$(dirname -- "$assets")
for step in "$scratch" "$other"; do
    [[ "$step" == /var/tmp/project-step.* && $(dirname -- "$step") == /var/tmp &&
       $(stat -c '%a:%u' "$step") == "700:$UID" ]] || exit 2
done
[[ $assets == "$other/loop-assets" && $# == 1 && ( $1 == --trusted || $1 == --untrusted ) &&
   $(pwd -P) == "$scratch" && $(realpath -e os/lab) == "$scratch/os/lab" &&
   -f os/lab/fixture.lwa && ! -e os/lab/loop && ! -L os/lab/loop &&
   ! -e os/bin/lumo-net && ! -e os/bin/lumo-phone && ! -e os/bin/lumo-cast ]] || exit 2
work=$(mktemp -d "$scratch/loop-stage.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
cd "$work"
mkdir loop
mkdir -m755 loop/root loop/root/dev
touch loop/root/dev/{random,urandom}
install -m755 "$assets/fixture" loop/root/fixture
install -m444 "$assets/clip.mp4" loop/root/clip.mp4

# The guest has no clock sync and starts at Unix epoch. Both this
# temporary issuer and the leaf expire on the first virtual day.
period=(-not_before 19700101000001Z -not_after 19700101235959Z)
issuer() {
    openssl req -new -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 \
        -noenc -sha256 -keyout "$1.key" -out "$1.pem" -subj "/CN=Disposable movie issuer" \
        -addext 'basicConstraints=critical,CA:TRUE,pathlen:0' \
        -addext 'keyUsage=critical,keyCertSign' "${period[@]}" 2>issuer.log
}
issuer source
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -noenc -sha256 \
    -subj '/CN=127.0.0.1' -keyout leaf.key -out leaf.csr 2>request.log
printf '%s\n' 'subjectAltName=IP:127.0.0.1' 'basicConstraints=critical,CA:FALSE' \
    'keyUsage=critical,digitalSignature' 'extendedKeyUsage=serverAuth' >usage
openssl x509 -req -in leaf.csr -CA source.pem -CAkey source.key -set_serial 7 \
    -extfile usage -out leaf.pem -sha256 "${period[@]}" 2>issue.log
verify=(openssl verify -attime 60 -verify_ip 127.0.0.1 -purpose sslserver -no-CApath -no-CAstore)
"${verify[@]}" -CAfile source.pem leaf.pem >/dev/null
if [[ $1 == --untrusted ]]; then
    issuer other
    if "${verify[@]}" -CAfile other.pem leaf.pem >/dev/null 2>&1; then exit 3; fi
    cp other.pem loop/ca.crt
else
    cp source.pem loop/ca.crt
fi
openssl x509 -in leaf.pem -outform DER -out loop/root/server.der
openssl pkcs8 -topk8 -nocrypt -in leaf.key -outform DER -out loop/root/server-key.der
# Only root can cross loop/. After chroot the separate unprivileged
# helper can read its leaf. Browser workers see neither this root nor
# the private key. The issuing key never leaves the host scratch.
chmod 444 loop/ca.crt loop/root/*.der
mv -T loop "$scratch/os/lab/loop"
echo "Staged one-day virtual test issuer ($1)."
