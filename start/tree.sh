#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Makes the folder that lies over /system while Lumo runs. src/lib.rs says how it gets there.
#
#   tree.sh PROGRAMS TREE [OWNER]
#
# PROGRAMS has Lumo's programs for the TV, see tools/base.sh. TREE must not exist yet. The
# places are those where the locked `init` looks for a service. It finds only two there:
#
#   bin/run_plfapp.sh        lumo-base, which starts everything else of Lumo
#   bin/clean_debug_log.sh   first Lumo's own login for the owner, which stays. Then the original's
#                            script of the same name, as if Lumo were not there. It is where
#                            owners start their SSH server, so that login goes on too.
#
# OWNER is only for a TV that has nothing but Lumo, see docs/alone.md. This folder has what
# belongs to this one TV: `wifi`, the firmware for its radio chip, and `authorized_keys`, the
# owner's public keys. Then there is no script of the original to go on with. Never give such a
# release to anybody else.
#
# etc/version names the version by its own contents, so the same files always have the same name.
# `lumo-start status` says it, and install.sh compares it.
#
# The programs of its other services are missing. It says so once in the kernel's log and leaves
# them out.
set -euo pipefail
umask 022
[[ $# == [23] && ! -e $2 ]] ||
    { echo 'usage: tree.sh PROGRAMS TREE [OWNER], and TREE is new' >&2; exit 2; }
mkdir -p -- "$2"/{bin,etc,original}
install -m 755 -t "$2/bin" -- "$1"/lumo-{base,net,phone,cast,start,fallback,hostkey}
ln -s lumo-base "$2/bin/run_plfapp.sh"
# The shell of Lumo's own login, see src/login.rs.
ln -s lumo-start "$2/bin/lumo-shell"
# The terms of Dropbear and of its C library ask for their text beside the program.
mkdir "$2/etc/licenses"
install -m 644 -t "$2/etc/licenses" -- "$1"/{Dropbear-LICENSE,musl-COPYRIGHT}
if [[ $# == 3 ]]; then
    mkdir "$2/bin/wifi" "$2/owner"
    install -m 644 -t "$2/bin/wifi" -- "$3"/wifi/*
    install -m 644 -t "$2/owner" -- "$3/authorized_keys"
else
    # The firmware for the radio chip stays where the maker has put it.
    ln -s /system/original/bin/wifi "$2/bin/wifi"
fi
# lumo-net writes the name servers of the network there.
ln -s /tmp/lumo-net/resolv.conf "$2/etc/resolv.conf"
if [[ $# == 3 ]]; then
    printf '#!/sbin/ash\nexec /system/bin/lumo-start login\n'
else
    printf '#!/sbin/ash\n/system/bin/lumo-start login &\n'
    printf 'exec /system/bin/lumo-start inside /system/bin/clean_debug_log.sh\n'
fi > "$2/bin/clean_debug_log.sh"
chmod 755 -- "$2/bin/clean_debug_log.sh"
# Twelve digits are enough to tell two versions apart.
name=$(cd "$2" && export LC_ALL=C &&
    { find . -type f -print0 | sort -z | xargs -0 sha256sum; find . -type l -printf '%p %l\n' | sort; } |
    sha256sum)
echo "${name:0:12}" > "$2/etc/version"
