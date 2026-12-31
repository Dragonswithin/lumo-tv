#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Bring the folder of the streaming apps to a TV with Lumo, as /data/lumo-extras/streaming:
#
#     streaming_put.sh root@TV FOLDER
#
# FOLDER is OUT/folder of tools/streaming.sh, or `streaming` beside a prepared release. SSH can have
# more options, such as SSH="ssh -i KEY". The TV has no tar, so each file goes over by itself and is
# read back and compared. All of it arrives beside the old folder and takes its place in one step at the end.
# If the copy stops before that, the old folder stays, and the next run starts again. Close a
# streaming app first. `home` and `home-cobalt` move into the new folder: the services keep their
# sign-ins there. Programs, releases and the parts of the original are not touched.
set -euo pipefail
[[ $# == 2 && -f $2/apps && -f $2/oem/libstreaming.so ]] || { sed -n '3,12s/^# \{0,1\}//p' "$0" >&2; exit 2; }
tv=$1 from=$(realpath -e "$2") to=/data/lumo-extras/streaming
on_tv() {
    # shellcheck disable=SC2086 # SSH can have options.
    ${SSH:-ssh} -o ConnectTimeout=5 "$tv" "PATH=/sbin; $1" <"${2:-/dev/null}"
}
cd "$from"
# The names go into commands for the TV.
if find . | grep -qv '^[A-Za-z0-9._/-]*$'; then echo 'The folder has a name that this cannot send.' >&2; exit 1; fi
folders=$(find . -mindepth 1 -type d | sort) links=$(find . -type l -printf '%l %p\n' | sort)
# Its shell has no `test` there, so `cd` finds out whether a folder is there.
on_tv "set -e; (cd /data/lumo-extras) 2>/dev/null || toolbox mkdir /data/lumo-extras
for h in home home-cobalt; do (cd $to.new/\$h) 2>/dev/null && toolbox mkdir -p $to && toolbox mv $to.new/\$h $to/\$h; done
(cd $to.new) 2>/dev/null && toolbox rm -r $to.new
toolbox mkdir $to.new; cd $to.new; for f in $(echo $folders); do toolbox mkdir \$f; done"
find . -type f | sort | while read -r file; do
    on_tv "cat >$to.new/$file" "$file"
    on_tv "cat $to.new/$file" | cmp - "$file"
done
on_tv "set -e; cd $to.new
while read -r target name; do toolbox ln -s \$target \$name; done <<'END'
$links
END
toolbox chmod 755 . $(echo $folders); toolbox chmod 644 $(find . -type f | sort | tr '\n' ' ')
toolbox sync; cd /data
for h in home home-cobalt; do (cd $to/\$h) 2>/dev/null && toolbox mv $to/\$h $to.new/\$h; done
(cd $to) 2>/dev/null && toolbox rm -r $to
toolbox mv $to.new $to; toolbox sync"
echo "The TV has the streaming apps: $(sed 's/.*"name":"\([^"]*\)".*/\1/' apps | paste -sd, | sed 's/,/, /g')."
