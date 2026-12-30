#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Send one verified extra to a matching Lumo Hub release using existing owner SSH."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
from tempfile import TemporaryFile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "start"))
import release as support


# Mirror the controller's bounded list for early host-side rejection.
# The TV never reads a list of paths from the transfer.
LIB = "foreground/usr/lib/arm-linux-gnueabihf/"
# Hands the films of apps to the TV's own player. Only an engine that plays films has it.
FILMS = LIB + "gstreamer-1.0/libgstlumomovie.so"
FONTS = "foreground/usr/share/fonts/truetype/dejavu/"
MONO = FONTS + "DejaVuSansMono.ttf"
FONT_CACHE = "foreground/usr/share/fontconfig-cache/d589a48862398ed80a3d6066f4f56f4c-le32d8.cache-9"
RETIRED = {
    LIB + name for name in (
        "libXRes.so.1", "libXext.so.6", "libXi.so.6", "libatk-1.0.so.0",
        "libatk-bridge-2.0.so.0", "libatspi.so.0", "libbrotlienc.so.1", "libdbus-1.so.3",
        "libenchant-2.so.2", "libevdev.so.2", "libhyphen.so.0", "libinput.so.10",
        "libjxl.so.0.13", "libjxl_cms.so.0.13", "libmtdev.so.1", "libwacom.so.9",
        "libwayland-server.so.0", "libxslt.so.1")}


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def check_sources(files):
    """A withdrawn kit cannot supply any part of an owner transfer."""
    folders = set()
    for path in files:
        # Either a folder or an individual archive can be a local link.
        folders.update((path.absolute().parent, path.parent.resolve(), path.resolve().parent))
    # Private releases can include their app packages one level down.
    folders.update([p.parent for p in folders if p.name == "apps"])
    for folder in folders:
        try:
            (folder / "SUPERSEDED").lstat()
        except FileNotFoundError:
            continue
        raise ValueError("superseded package, use a current verified release")


def changed_files(before, after, payload, output):
    """Write only changed files, in the controller's order, to a private stream."""
    old = {row[0]: row for row in before["files"]}
    current = after["files"]
    names = {row[0] for row in current}
    check(len(old) == len(before["files"]) and len(names) == len(current)
          and set(old) <= names, "different runtime layout")
    return write_changes(before, after, payload, output)


def write_changes(before, after, payload, output):
    old = {row[0]: row for row in before["files"]}
    check(re.fullmatch("[a-f0-9]{64}", before["sha256"]) and
          before["sha256"] != after["sha256"], "invalid previous receipt")
    selected = []
    for i, row in enumerate(after["files"]):
        name, length, _, digest = row
        check(type(length) is int and 0 <= length <= 96 << 20, "bad file size")
        if row == old.get(name):
            payload.seek(length, os.SEEK_CUR)
            continue
        data = payload.read(length)
        check(len(data) == length and hashlib.sha256(data).hexdigest() == digest, "changed file")
        output.write(data)
        selected.append(str(i))
    # A font-only undo can have no writes. The TV still removes both members
    # and checks the remaining tree against its compiled previous receipt.
    font_undo = old.keys() - {row[0] for row in after["files"]} == {MONO, FONT_CACHE}
    check((selected or font_undo) and payload.tell() == payload.seek(0, os.SEEK_END), "wrong payload length")
    output.seek(0)
    return ",".join(selected)


def verified_engine(folder, *, reference=False):
    """Read back the whole owner package before authorizing any layout change."""
    def unique(pairs):
        check(len(dict(pairs)) == len(pairs), "duplicate receipt field")
        return dict(pairs)

    header, body = folder / "engine.json", folder / "engine.bin"
    if not reference:
        check_sources([header, body])
    check(folder.resolve(strict=True) == folder.absolute(), "linked engine folder")
    raw = support.read(header, 192 << 10, single=True, reference=reference)
    receipt = json.loads(raw, object_pairs_hook=unique)
    check(isinstance(receipt, dict) and set(receipt) - {"viewer"} == {"format", "engine", "sha256", "files"}
          and type(receipt["format"]) is int and receipt["format"] == 1 and receipt["engine"] == "2.54.6"
          and type(receipt.get("viewer", 0)) is int and isinstance(receipt["files"], list)
          and 0 < len(receipt["files"]) <= 768, "invalid engine receipt")
    names = set()
    fonts = {}
    whole = hashlib.sha256()
    with support.checked_file(body, 224 << 20, single=True, reference=reference) as source:
        for name, length, executable, digest in receipt["files"]:
            check(re.fullmatch(r"[a-zA-Z0-9_@/+.-]{1,220}", name) and ".." not in name
                  and not {"", "."}.intersection(name.split("/")) and name.count("/") < 32 and name not in names
                  and type(length) is int and 0 <= length <= 96 << 20 and type(executable) is bool,
                  "invalid engine member")
            names.add(name)
            if name.startswith(("foreground/usr/share/fonts/", "foreground/usr/share/fontconfig-cache/")):
                check(not executable and length > 0, "invalid font or cache")
                fonts[name] = length
            member = hashlib.sha256()
            while length:
                data = source.read(min(length, 65536))
                check(data, "short engine member")
                length -= len(data)
                member.update(data)
                whole.update(data)
            check(member.hexdigest() == digest, "engine member changed")
        check(not source.read(1) and whole.hexdigest() == receipt["sha256"], "wrong engine payload")
    faces = {FONTS + "DejaVuSans.ttf", FONTS + "DejaVuSans-Bold.ttf"}
    check(fonts.keys() <= faces or (receipt.get("viewer") == 3
          and fonts.keys() == faces | {MONO, FONT_CACHE}
          and fonts[MONO] == 343140 and fonts[FONT_CACHE] == 8208), "wrong font set")
    return receipt, raw


def upgrade_pair(previous, runtime, *, undo=False):
    before, original = verified_engine(previous)
    after, _ = verified_engine(runtime, reference=undo)
    old = {name: run for name, _, run, _ in before["files"]}
    new = {name: run for name, _, run, _ in after["files"]}
    retired = old.keys() - new.keys()
    added = {name: new[name] for name in new.keys() - old.keys()}
    viewers = before.get("viewer", 0), after.get("viewer")
    if viewers == (3, 3):
        # Permit either film libraries or exactly the checked font pair.
        known = (not retired and FILMS in new
                 and (all(p.startswith(LIB) and not run for p, run in added.items())
                      or added == {MONO: False, FONT_CACHE: False}))
    else:
        known = (viewers in ((0, 3), (2, 3))
                 and retired == RETIRED and all(not old[p] for p in retired)
                 and LIB + "libWPEWebKit-2.0.so.1" in new
                 and not any(p.startswith("gpu/") for p in old)
                 and added == {"gpu/boot": True, "gpu/renderer": True,
                               "gpu/libMali.so": False, "gpu/liblumo_window.so": False})
    check(known and before["sha256"] != after["sha256"], "unexpected Web Engine upgrade layout")
    return before, after, original


def upgrade(run, current, before, after, path, check_only):
    pair = before["sha256"] + " " + after["sha256"]
    plan = json.loads(run("lumo-web upgrade-check " + pair))
    old = {row[0]: row for row in before["files"]}
    size = sum(row[1] for row in after["files"] if old.get(row[0]) != row)
    retry = 0
    if not plan["pending"] and not plan["complete"]:
        # Match Upgrade::retry_reserve. Count every growing member without
        # relying on a specific rename order or any space from removals.
        retry = 1 << 20
        for name, length, _, _ in after["files"]:
            growth = max(0, length - old[name][1]) if name in old else length
            retry += ((growth + 4095) // 4096) * 4096
    check(plan["from"] == before["sha256"] and plan["to"] == after["sha256"]
          and plan["state"] in ("enabled", "disabled")
          and type(plan["complete"]) is bool and type(plan["pending"]) is bool
          and not (plan["complete"] and plan["pending"])
          and all(type(plan[key]) is int and plan[key] >= 0
                  for key in ("bytes", "required", "available", "reclaimable", "retry_reserve"))
          and plan["bytes"] == (0 if plan["complete"] else size)
          and plan["retry_reserve"] == retry
          and plan["required"] == (0 if plan["complete"] else size + (32 << 20) + retry),
          "unexpected upgrade")
    if check_only:
        print(json.dumps(plan, sort_keys=True))
    check(plan["available"] + plan["reclaimable"] >= plan["required"],
          "insufficient space for the engine change")
    if check_only:
        return
    with TemporaryFile(dir="/var/tmp") as changes:
        if not plan["complete"]:
            with support.checked_file(path, 224 << 20, single=True) as payload:
                write_changes(before, after, payload, changes)
        state = json.loads(run("lumo-web upgrade " + pair, changes))
    check(state["apps"] == current["apps"] and state["state"] == plan["state"]
          and state["payload_sha256"] == after["sha256"], "engine or app inventory changed")
    check(run("lumo-web verify-upgrade " + pair) == "verified " + after["sha256"],
          "upgraded engine readback failed")
    print(f"Verified WebKit {state['webkit']} with {len(state['apps'])} installed web apps.")


def app_pair(package, source, target):
    check(all(isinstance(s, str) and re.fullmatch("[a-f0-9]{64}", s)
              for s in (source, target)) and source != target, "bad application update pair")
    with support.checked_file(package, 13 << 20, single=True) as f:
        header = f.readline((192 << 10) + 2)
        check(len(header) <= (192 << 10) + 1 and header.endswith(b"\n"), "bad application receipt")
        app = json.loads(header)
        check(isinstance(app, dict) and app.get("id") in ("litefin", "immich-lite")
              and app.get("online") is True and app.get("format") == 1, "unexpected TV app")
        f.seek(0)
        check(hashlib.file_digest(f, "sha256").hexdigest() == target, "application changed")
    return app["id"]


def send(host, folder, app=None, expected=None, previous=None, runtime=None, *,
         direction=None, check_only=False, replace_app=None, source_release=None):
    check(re.fullmatch(r"root@[a-zA-Z0-9.:_-]+", host), "expected root@HOST")
    runtime = runtime or folder
    if direction and previous is None:
        previous = folder / "rollback"
    sources = [folder / "release.txt", folder / "release.tar", runtime / "engine.json",
               app if app is not None else runtime / "engine.bin"]
    if source_release is not None:
        check(app is not None and not direction and previous is None, "use --from for an app transfer only")
        sources.append(source_release)
    if previous is not None:
        sources.extend([previous / "engine.json", previous / "engine.bin"])
    undo = direction == "undo"
    # The installed controller authorizes an engine downgrade before
    # the system rollback. Only the older payload can be sent.
    check_sources(sources[-2:] if undo else sources)
    check(not check_only or direction, "check-only needs an upgrade")
    if replace_app is not None:
        check(not direction and previous is None and app is not None, "expected one app update")
        identity = app_pair(app, replace_app, expected)
    if direction:
        check(previous is not None and app is None and direction in ("upgrade", "undo"),
              "invalid upgrade choice")
        before, engine, original = upgrade_pair(previous, runtime, undo=undo)
        bundled = folder / "rollback" / "engine.json"
        if os.path.lexists(bundled):
            check(support.read(bundled, 192 << 10) == original, "different previous engine")
    elif app is None:
        engine, _ = verified_engine(runtime)
        if previous is not None:
            before, _ = verified_engine(previous)
    else:
        check(previous is None and isinstance(expected, str) and re.fullmatch("[a-f0-9]{64}", expected),
              "expected the reviewed SHA-256")
        check(hashlib.sha256(support.read(app, 13 << 20)).hexdigest() == expected,
              "application changed")
        engine = json.loads(support.read(runtime / "engine.json", 192 << 10))
    if replace_app is not None:
        check(engine.get("viewer") in (2, 3), "incompatible app viewer")
    login = [*shlex.split(os.environ.get("SSH", "ssh")), "-oBatchMode=yes",
             "-oStrictHostKeyChecking=yes", "-oConnectTimeout=8", "-oServerAliveInterval=5",
             "-oServerAliveCountMax=3", host]

    def run(command, stream=None):
        p = subprocess.run([*login, "/system/bin/" + command], check=True, timeout=480,
                           stdin=subprocess.DEVNULL if stream is None else stream,
                           stdout=subprocess.PIPE)
        return p.stdout.decode().strip()

    if undo:
        inverse = folder / "rollback"
        system, destination = support.paired(inverse / "release.txt", inverse / "release.tar")
        check("web" in destination and
              destination["web"]["receipt"] == hashlib.sha256(original).hexdigest(),
              "rollback engine differs from the previous controller")
    elif source_release is not None:
        # The controller is already installed. Bind its manifest to the
        # archive from which the TV took this update.
        _, system = support.forward(folder / "release.txt", folder / "release.tar", source_release)
    else:
        _, system = support.prepared(folder / "release.txt", folder / "release.tar")
    release = system["version"]
    raw = support.read(runtime / "engine.json", 192 << 10, reference=undo)
    check("web" in system and system["web"]["receipt"] == hashlib.sha256(raw).hexdigest()
          and engine == json.loads(raw), "engine receipt differs from the controller")
    status = run("lumo-start status").splitlines()
    check(all(s in status for s in ("only system yes", "version " + release, "kept yes",
                                    "another version waits no")), "expected the matching settled Hub release")
    current = json.loads(run("lumo-web status"))
    check(current["payload_sha256"] == engine["sha256"], "different Web Engine build")
    if direction == "upgrade":
        return upgrade(run, current, before, engine, runtime / "engine.bin", check_only)
    if direction == "undo":
        return upgrade(run, current, engine, before, previous / "engine.bin", check_only)
    if previous is not None:
        check(current["state"] == "incompatible", "expected a runtime awaiting its new files")
        expected = engine["sha256"]
        path = runtime / "engine.bin"
    elif app is None:
        check(current["state"] == "absent", "engine already present")
        expected = engine["sha256"]
        path = runtime / "engine.bin"
        command = "lumo-web install"
    else:
        check(current["state"] == "enabled" or
              (replace_app is not None and current["state"] == "disabled"),
              "expected the matching engine")
        path = app
        command = (f"lumo-web update-app {identity} {replace_app} {expected}"
                   if replace_app is not None else "lumo-web add " + expected)
    check(re.fullmatch("[a-f0-9]{64}", expected), "expected the reviewed SHA-256")
    with support.checked_file(path, (13 if app is not None else 224) << 20, single=True) as f:
        check(hashlib.file_digest(f, "sha256").hexdigest() == expected, "payload changed")
        f.seek(0)
        if previous is None:
            state = json.loads(run(command, f))
        else:
            with TemporaryFile(dir="/var/tmp") as changes:
                indexes = changed_files(before, engine, f, changes)
                state = json.loads(run(f"lumo-web refresh {before['sha256']} {indexes}", changes))
            check(state["apps"] == current["apps"], "app inventory changed")
    allowed = ("enabled", "disabled") if previous is not None else ("enabled",)
    if replace_app is not None:
        allowed = (current["state"],)
    check(state["state"] in allowed, "unexpected engine state")
    if app is not None:
        installed = {item["id"]: item for item in current["apps"]}
        after = {item["id"]: item for item in state["apps"]}
        if replace_app is None:
            added = after.keys() - installed.keys()
            check(len(added) == 1 and after[next(iter(added))]["enabled"] and
                  all(after.get(k) == v for k, v in installed.items()), "unexpected app inventory")
        else:
            # A retry can find the old app already out of the inventory.
            # Only the TV can verify that exact, pending update.
            prior = installed.pop(identity, None)
            updated = after.pop(identity, None)
            check(installed == after and updated is not None and updated["online"] is True
                  and (prior is None or all(updated[k] == prior[k] for k in ("enabled", "title"))),
                  "unexpected app change")
    check(run("lumo-web verify") == "verified " + engine["sha256"], "installed readback failed")
    print(f"Verified WebKit {state['webkit']} with {len(state['apps'])} installed web apps.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host")
    parser.add_argument("release", type=Path)
    parser.add_argument("--from", dest="source_release", type=Path, metavar="ARCHIVE",
                        help="for an app on a one-way release, give its starting release.tar")
    parser.add_argument("--runtime-folder", type=Path,
                        help="use a separate matching engine folder with a system-only release")
    parser.add_argument("--check-only", action="store_true",
                        help="verify an upgrade and report TV storage without changing files")
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--engine", action="store_true")
    group.add_argument("--refresh", type=Path, metavar="PREVIOUS_ENGINE_FOLDER")
    group.add_argument("--upgrade", type=Path, nargs="?", const=True, metavar="PREVIOUS_ENGINE_FOLDER",
                       help="upgrade using the bundled rollback or the specified previous engine")
    group.add_argument("--undo-upgrade", type=Path, nargs="?", const=True, metavar="PREVIOUS_ENGINE_FOLDER",
                       help="restore the previous engine before reverting the support release")
    group.add_argument("--app", nargs=2, metavar=("PACKAGE", "SHA256"))
    group.add_argument("--update-app", nargs=3, metavar=("PACKAGE", "FROM_SHA256", "TO_SHA256"),
                       help="replace a reviewed Litefin or Immich Lite package without a saved session")
    args = parser.parse_args()
    if args.source_release and not (args.app or args.update_app):
        parser.error("--from requires --app or --update-app")
    if args.check_only and not (args.upgrade or args.undo_upgrade):
        parser.error("--check-only requires --upgrade or --undo-upgrade")
    try:
        if args.upgrade or args.undo_upgrade:
            previous = args.upgrade or args.undo_upgrade
            send(args.host, args.release, previous=None if previous is True else previous,
                 runtime=args.runtime_folder, direction="upgrade" if args.upgrade else "undo",
                 check_only=args.check_only)
        elif args.update_app:
            path, original, replacement = args.update_app
            send(args.host, args.release, Path(path), replacement, runtime=args.runtime_folder,
                 replace_app=original, source_release=args.source_release)
        elif args.app:
            send(args.host, args.release, Path(args.app[0]), args.app[1], runtime=args.runtime_folder,
                 source_release=args.source_release)
        else:
            send(args.host, args.release, previous=args.refresh, runtime=args.runtime_folder)
    except (ValueError, OSError, KeyError, TypeError, IndexError, subprocess.SubprocessError) as e:
        sys.exit(f"Web installation stopped ({type(e).__name__}). " +
                 (str(e) if type(e) is ValueError else "Check the TV and package status before retrying."))
