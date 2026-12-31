#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-or-later
# Makes the files of the release "web-apps", from which a TV gets web apps: the signed list lumo-web-apps.bin
# and one file for each app. It publishes nothing. web/src/online.rs reads them on the TV.
#
#   web/list.sh KEY FOLDER [PACKAGE...]
#
# KEY is the folder with the private key of this list, owner.pem. Its public half has to be in web/list.pub,
# because that is what the TV knows. FOLDER is new or empty. A package comes from web/pack.py and has to say
# who made it, its version, its license and where its source is. One with an owner's server in it is refused.
# web/README.md says which apps belong in the list. While it has none, no TV mentions it. The list always has all apps: one that is left out here is gone from the TV's list,
# and it stays on the TVs that have it. The number of the list is the time in seconds, so a later one is higher.
set -euo pipefail
umask 077
stop() { printf '%s\n' "$@" >&2; exit 1; }
[[ $# -ge 2 ]] || { sed -n '6p' "$0" >&2; exit 2; }

here=$(cd "$(dirname "$0")" && pwd)
key=$(realpath -e -- "$1") folder=$2
shift 2
[[ -f $key/owner.pem ]] || stop "$key has no owner.pem."
public=$(openssl pkey -in "$key/owner.pem" -pubout -outform DER | tail -c 32 | od -An -v -tx1 | tr -d ' \n')
[[ $public == "$(< "$here/list.pub")" ]] || stop 'The TV knows another key than this one, see web/list.pub.'
mkdir -p -- "$folder"
[[ -z $(ls -A -- "$folder") ]] || stop "$folder is not empty."

work=$(mktemp -d "${TMPDIR:-/var/tmp}/lumo-web-list.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
python3 -I - "$work/list" "$folder" "$@" <<'PY'
import hashlib, json, sys, time
from pathlib import Path

out, folder, *packages = map(Path, sys.argv[1:])
apps = {}
for path in packages:
    data = path.read_bytes()
    about = json.loads(data.split(b"\n", 1)[0])
    missing = [name for name in ("publisher", "version", "license", "source") if not about.get(name)]
    if missing:
        sys.exit(f"{path} has no {', '.join(missing)}. web/pack.py can add that.")
    if about.get("remember"):
        sys.exit(f"{path} is for one owner's server.")
    if about["id"] in apps:
        sys.exit(f"{about['id']} is there twice.")
    sha = hashlib.sha256(data).hexdigest()
    size = sum(file[1] for file in about.pop("files"))
    apps[about["id"]] = about | {"sha256": sha, "size": len(data), "bytes": size}
    (folder / f"{about['id']}-{sha[:12]}.lwa").write_bytes(data)
    print(f"{about['title']} {about['version']}, {about['license']}, {len(data):,} bytes")
apps = sorted(apps.values(), key=lambda app: app["title"].casefold())
out.write_text(json.dumps({"format": 1, "number": int(time.time()), "apps": apps}, ensure_ascii=False,
                          separators=(",", ":")), encoding="utf-8")
PY
printf -v text 'bytes %s\nsha256 %s' "$(stat -c %s "$work/list")" "$(sha256sum < "$work/list" | cut -d' ' -f1)"
OWNER=$key bash "$here/../start/drive_file.sh" lumo-web-apps.bin 'Lumo weblist 1' "$text" "$work/list" "$folder" > /dev/null
echo "The files are in $folder. Upload the apps first and lumo-web-apps.bin last."
