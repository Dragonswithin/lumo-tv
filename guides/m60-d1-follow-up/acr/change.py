"""Build the six replacement files in memory, then check or change one ACR state."""

import hashlib
import json
from pathlib import Path
import re
import xml.etree.ElementTree as ET

HERE = Path(__file__).resolve().parent
FILES = json.loads((HERE / "files.json").read_text())
OLD, NEW, KEPT = (FILES[key] for key in ("original", "new", "kept"))
START, STOP = "bin/start_monitor_acr.sh", "bin/stop_monitor_acr.sh"
XML, MOUNT = "misc/ApplicationList.xml", "bin/dcp_sys.sh"
CONFIG, TYPES = "bin/vzservices/bin/config.json", "misc/vizio_typename_default.conf"
REMOVED = ["bin/acr/inscape_acr", "bin/acr/acrctl"]
ORDER = [START, STOP, XML, MOUNT, CONFIG, TYPES] + REMOVED


def require(ok, message):
    if not ok:
        raise ValueError(message)


def check(name, data, meta):
    require(len(data) == meta["size"] and hashlib.sha256(data).hexdigest() == meta["sha256"]
            and hashlib.sha1(data).hexdigest() == meta["sha1"], "Wrong version of " + name)


def prepare(original):
    require(set(OLD) == set(ORDER) and set(NEW) == set(ORDER[:-2]), "Wrong file list")
    for name in OLD:
        check(name, original[name], OLD[name])
    stub = b"#!/bin/sh\n# The TV interface still calls this path. ACR is uninstalled.\nexit 0\n"
    changed = {START: stub, STOP: stub}

    xml = original[XML]
    records = re.finditer(rb"(?ms)^[ \t]*<Application>.*?</Application>\r?\n", xml)
    record, = [r for r in records if b"/system/bin/acr/inscape_acr " in r.group()]
    app = ET.fromstring(record.group().strip())
    require(app.find("Index").get("Val") == "4" and app.find("AppName").get("Val") == "main",
            "Unexpected launch entry")
    changed[XML] = xml[:record.start()] + xml[record.end():]
    require(len(ET.fromstring(changed[XML]).findall("./Application")) == 17, "Wrong application count")

    script = original[MOUNT]
    start = script.index(b"apps_remount.sh acr\n")
    end = script.index(b"apps_remount.sh viziondk\n", start)
    require(b"dhcpcd.exit-hook" in script[:start], "Expected the previous update hook")
    changed[MOUNT] = script[:start] + script[end:]

    cfg = original[CONFIG]
    start = cfg.index(b'\t{\n\t\t"name": "ACR"')
    end = cfg.index(b"\t},\n", start) + 4
    changed[CONFIG] = cfg[:start] + cfg[end:]
    require(json.loads(changed[CONFIG]) == [r for r in json.loads(cfg) if r["name"] != "ACR"],
            "Unexpected service list")
    changed[TYPES] = original[TYPES].replace(b"ACR /data/apps/acr;", b"")
    for name in NEW:
        check(name, changed[name], NEW[name])
    return changed


def reg(path, meta):
    return f"reg {path} {meta['sha1']} {meta['mode']} {meta['size']}\n"


def verify(group, allow_manager_fixes=False):
    text = ""
    for name, meta in {**group, **KEPT}.items():
        path = "/system/" + name
        if allow_manager_fixes and name == "bin/scpl/bin/manage":
            # The final read-only audit can run after either SmartCast reboot.
            text += f'case "$(sha1sum {path} | cut -c1-40)" in\n'
            for digest in (meta["sha1"], "9d673a710f62f61d127719debd3bc08d58534ad9",
                           "10f8135ad2c10873f1f8a9b1da71db41a7da3ae8"):
                text += " " + digest + ") " + reg(path, dict(meta, sha1=digest)).rstrip() + ";;\n"
            text += " *) exit 64;;\nesac\n"
        else:
            text += reg(path, meta)
    for name in REMOVED:
        if name not in group:
            text += f"absent /system/{name} || exit 64\n"
    return text


def command(action, original):
    """Return a fixed shell program and a separate binary input stream."""
    changed = prepare(original)
    src = NEW if action in ("verify", "restore") else OLD
    shell = (HERE / "checks.sh").read_text() + verify(src, allow_manager_fixes=(action == "verify"))
    stable = 'test "$(services)" = "$before"\n'
    if action in ("before", "restored", "stop", "check", "verify"):
        if action in ("before", "restored"):
            shell += "verify_pair\n"
        elif action == "stop":
            shell += "stop_pair\n"
        else:
            shell += "quiet\n"
        return shell + stable + 'echo "ACR checks passed. System is read-only."\n', b""

    require(action in ("install", "restore"), "Choose install or restore")
    dest, data = (OLD, original) if action == "restore" else (NEW, changed)
    order = ORDER if action == "install" else list(reversed(ORDER))
    shell += """quiet
command -v dd >/dev/null
set -- $(df -k /system | tail -n1)
test "$6" = /system
test "$4" -gt 2048
made=0
switching=0
finish(){
 rc=$?
 trap - 0 1 2 15
 set +e
 if rw; then
  failed=0
  if test "$switching" = 1; then
   echo "Restoring pre-change files."
"""
    for i, name in enumerate(ORDER):
        if name in src:
            shell += f'   mv "$R/b{i}" /system/{name} || failed=1\n'
        else:
            shell += f'   /bin/rm -f /system/{name} || failed=1\n'
    shell += """  fi
  if test "$failed" = 1; then
   echo "Incomplete rollback. Retaining staging directory."; rc=79
  elif test "$made" = 1; then
   /bin/rm -f "$R"/b[0-7] "$R"/n[0-7] || rc=72
   rmdir "$R" || rc=73
  fi
  /bin/sync
  /bin/mount -o remount,ro -t ext4 "$S" /system || rc=74
 fi
 ro || exit 75
 echo "System is read-only."
 exit "$rc"
}
trap finish 0
trap 'exit 76' 1 2 15
/bin/mount -o remount,rw -t ext4 "$S" /system
rw
mkdir "$R"
made=1
"""
    for i, name in enumerate(ORDER):
        if name in src:
            path = f'"$R/b{i}"'
            shell += f'cat /system/{name} > {path}\nchmod {src[name]["mode"]} {path}\n'
            shell += reg(path, src[name])
    # Read small files byte-exactly even if SSH splits the input unpredictably.
    # Leave the largest one for cat, so an overlong transfer fails verification.
    payload = bytearray()
    for name in sorted(dest, key=lambda name: name == XML):
        path = f'"$R/n{ORDER.index(name)}"'
        meta = dest[name]
        payload.extend(data[name])
        read = "cat" if name == XML else f'dd bs=1 count={meta["size"]} 2>/dev/null'
        shell += f'{read} > {path}\nchmod {meta["mode"]} {path}\n' + reg(path, meta)
    shell += "/bin/sync\n" + verify(src) + stable + "quiet\nswitching=1\n"
    for name in order:
        if name in dest:
            shell += f'mv "$R/n{ORDER.index(name)}" /system/{name}\n'
        else:
            shell += f"/bin/rm /system/{name}\n"
    shell += verify(dest) + "/bin/sync\n" + stable + "quiet\nswitching=0\n"
    return shell + 'echo "All eight ACR paths and 16 retained files verified."\n', bytes(payload)
