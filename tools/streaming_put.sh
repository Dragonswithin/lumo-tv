#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Bring the folder of the streaming apps to a TV with Lumo, as /data/lumo-extras/streaming:
#
#     streaming_put.sh root@TV FOLDER
#
# FOLDER is OUT/folder of tools/streaming.sh, or `streaming` beside a prepared release. SSH can have
# more options, such as SSH="ssh -i KEY". Only the files of FOLDER are replaced, each by its complete
# path. Everything else in the TV's folder stays as it is, above all the folders in which the services
# keep who is signed in, whatever they are called. A FOLDER with anything that is not in `ours` is
# refused, so it cannot reach them either. A file that a later release no longer has stays too.
#
# The TV has no tar, so each file goes over by itself, as a draft `NAME.new` beside its place, and is
# read back and compared. The drafts take their places only when all have arrived, the list of apps
# last. If the copy stops, run it again. Close a streaming app first.
#
# FOLDER can also have `addresses` from tools/streaming_addresses.py, for a TV that no longer has the
# maker's list. It is the owner's and never in a release. Without it, the TV keeps the one it has.
set -euo pipefail
[[ $# == 2 && -f $2/apps && -f $2/oem/libstreaming.so ]] || { sed -n '3,18s/^# \{0,1\}//p' "$0" >&2; exit 2; }
tv=$1 from=$(realpath -e "$2") to=/data/lumo-extras/streaming
ours=' apps addresses oem etc fonts programs netflix '
on_tv() {
    # shellcheck disable=SC2086 # SSH can have options.
    ${SSH:-ssh} -o ConnectTimeout=5 "$tv" "PATH=/sbin; $1" <"${2:-/dev/null}"
}
cd "$from"
# The names go into commands for the TV.
if find . | grep -qv '^[A-Za-z0-9._/-]*$'; then echo 'The folder has a name that this cannot send.' >&2; exit 1; fi
for name in $(find . -mindepth 1 -maxdepth 1 -printf '%f\n'); do
    [[ $ours == *" $name "* ]] || { echo "$name is not a part of a release. Nothing was sent." >&2; exit 1; }
done
# Its shell has no `test` there, so `cd` finds out whether a folder is there.
make='set -e' take=()
for folder in /data/lumo-extras "$to" $(find . -mindepth 1 -type d -printf "$to/%P\n" | sort); do
    make+="; (cd $folder) 2>/dev/null || { toolbox mkdir $folder; toolbox chmod 755 $folder; }"
done
on_tv "$make"
while read -r file; do
    on_tv "cat >$to/$file.new" "$file"
    on_tv "cat $to/$file.new" | cmp - "$file"
    take+=("toolbox chmod 644 $to/$file.new")
done < <(find . -type f -printf '%P\n' | sort)
# A link of a copy that stopped is in the way of the same one now.
while read -r target link; do
    take+=("toolbox rm $to/$link.new 2>/dev/null || :; toolbox ln -s $target $to/$link.new")
done < <(find . -type l -printf '%l %P\n' | sort)
take+=('toolbox sync')
for name in $(find . -mindepth 2 ! -type d -printf '%P\n' | sort) $(find . -maxdepth 1 -name addresses -printf '%P\n') apps; do
    take+=("toolbox mv $to/$name.new $to/$name")
done
# Dropbear on the TV ends the connection at a command of more than 9000 characters.
part='set -e'
for step in "${take[@]}"; do
    if ((${#part} + ${#step} > 8000)); then
        on_tv "$part"
        part='set -e'
    fi
    part+="; $step"
done
on_tv "$part; toolbox sync"
echo "The TV has the streaming apps: $(sed 's/.*"name":"\([^"]*\)".*/\1/' apps | paste -sd, | sed 's/,/, /g')."
