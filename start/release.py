#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Validate an M60-D1 release without extracting files or contacting a TV.

The owner archive is a canonical, uncompressed ustar tree. A receipt binds its
bytes and direction. The inventory below is also used by the Web builder.
"""
import argparse
from contextlib import contextmanager
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import stat
import tarfile
from tempfile import TemporaryDirectory


# Some earlier test kits predate the withdrawal marker. Check the content
# version too, including when someone has moved or renamed the archive.
WITHDRAWN = frozenset(Path(__file__).with_name("withdrawn.txt").read_text("ascii").split())
MAX_RELEASE = 64 << 20
PROGRAMS = {"base", "net", "phone", "cast", "start", "fallback", "hostkey"}
OPTIONAL = {"hub", "web", "update"}
LIBRARY = "bin/libcast_lumo.so"
LICENSE = "etc/licenses/FFmpeg-LICENSE"
ADDITIONS = "etc/additions.sha256"
PLAYER = "bin/lumo-player"
PLAYER_NOTICE = "etc/licenses/Player-CA-COPYRIGHT"
DESKTOP = "bin/lumo-desktop"
DIRECTORIES = {"", "bin", "etc", "etc/licenses", "bin/wifi", "original", "owner"}
HUB = {"share", "share/lumo-hub"}
LINKS = {"bin/run_plfapp.sh": "lumo-base", "bin/lumo-shell": "lumo-start",
         "etc/resolv.conf": "/tmp/lumo-net/resolv.conf"}
DATA = {"bin/wifi/bcm43569a2-firmware.bin", "bin/wifi/bcm43569a2.nvm",
        "etc/licenses/Dropbear-LICENSE", "etc/licenses/musl-COPYRIGHT",
        "etc/version", "owner/authorized_keys"}
LOGIN = b"#!/sbin/ash\nexec /system/bin/lumo-start login\n"
# The running TV supplies its radio firmware and original login in a
# reversible installation. Never sign the owner's alternative layout.
ORIGINAL_LOGIN = (b"#!/sbin/ash\n/system/bin/lumo-start login &\n"
                  b"exec /system/bin/lumo-start inside /system/bin/clean_debug_log.sh\n")
PRIVATE = {"bin/wifi/bcm43569a2-firmware.bin", "bin/wifi/bcm43569a2.nvm", "owner/authorized_keys"}
# What only a program with the Cargo feature `bluetooth-setup` contains: the
# label of its TLS exporter and the words before its log lines. The first
# pairing of a phone over Bluetooth is not for a real TV yet. Take this out
# only when the owner of the project allows it.
UNRELEASED = (b"EXPERIMENTAL lumo setup", b"Bluetooth setup")
# The owner allows it in the builds for his own TV (AGENTS.md). Each of them adds the exact bytes of
# its Base and its Phone Control here. A public release has no exception.
PAIRING_BUILD = frozenset({
    "856e0b7030071bc1adb73adcee799719f660edcb9ca9eb3baaa005945fe99a12",
    "2a4aad5f7fec0a6025c5bbed08483bc0eb19dc07efb8fe685a56bfbe0cf41470",
    # def49b8095b7, the update after it.
    "8b2dcc42db2ce4f334093b0bf4dfcbbe4255e5cefbb42cd7e95e20d3508bcc37",
    "fabbb7adb9bb6edb22d0a3edb155f1874bb1fa72a113c329a41c4a92dc190a56",
    # da87d665e288, the first with Lumo Desktop's program.
    "153377c2304681f5820eea671a66d41a1a1685232bdaca104d6643a1f47fea7f",
    "50a6aa8174c3045b44e2f86acf7a4159f7b7d5cfdae6e0030db9d7b511702ebb",
    # 9aa2726e6e5c, the next one for the same installed release.
    "0bb08a19c83d1b3c9b8999a83a856c288a62902efb3a9ce9328e2e14cfe2412c",
    "d184a63729cd3f906e330240ca2075620ca71b9a80885c146154b3aac0dff76f",
    # 39fe327d0157, web apps from USB. Phone Control is the same as before.
    "1c860591ef2fe18388334fd1a164acff181012230444907c604f11f22cf4b992",
    # c7db3b347bfb, web apps get ready when Hub opens. Phone Control is the same as before.
    "87aa694a72c834cc120b0235f3a6198ff25ba73c0c00cb34d184fbb60693ebc0",
    # b3b4855222ae, streaming apps in the TV's own browser: Base and Phone Control.
    "92278996d1c428b2edee277f3166f0e0947e31992d30b3a4f0175e7296e1200a",
    "1d300c7e703c22511642c1304cbae40747dcc8435fa97cedd0c8f5673e7b03ce",
    # 0941c4bf5fe8, a page for the streaming apps, YouTube, and Info in Player. Phone Control is the same as before.
    "0b2c7ba66cf8db77219b543ee138e240d443d3906e845b1ff7f9967eb6ef33ae",
    # 2f38f24bd713, more streaming apps than a phone's list could take: Base and Phone Control.
    "9308ad42706b1d2978a5820fca3bd5e5527ce89e9042310d1796f831103b4f5b",
    "4763459b0ed8048b00c1e4a0b4a51cf13d0840a1fe7a8fcb4398ccb6fb5d7f18",
    # 4a6ae3f56fa0, films with sound in the browser, Netflix and a new Web Engine. Phone Control is the same as before.
    "5d7084015c7c3955a236469834ac646224cef1375932a1fcdbcbfa2ed11e293a",
    # c2598d0851e8, films with PlayReady's keys. Phone Control is the same as before.
    "25268ccc792f0f889637ff13a6fe980e550bbc1767b20c633beaceade5422438",
    # 9c61df31690f, services that play as soon as they are open. Phone Control is the same as before.
    "53fa42ad19557eb7153b5c80106bcedcb0a5eb5f6152620262b6b7c808fbcb05",
    # 97cd415e6e64, the TV's time zone for the pages of apps. Phone Control is the same as before.
    "b8546b8b84b2ac9ef3f46924c90cf36ad54082db8e1dc092c22e265a959dd8bf",
    # 9a8113f3b03d, a film's clock that waits for the decoder after a stop. Phone Control is the same as before.
    "6008f095c05bbb5d04a2e5152cd65720c9b4d95ff1f952143123ed88709ddf8b",
    # cd0040204c92, which reads "device" in the list of the streaming apps. Phone Control is the same as before.
    "e863149c35c8eccb1da81191938640d138a9bb62d8b67efc20bee0a73591234d",
})
LIMIT = 512
RECORD = 20 * 512  # tar's normal output record


def require(ok, message):
    if not ok:
        raise ValueError(message)


@contextmanager
def checked_file(path, maximum, *, single=False, reference=False):
    """Validate the descriptor used for the read. A FIFO must never block a build."""
    path = Path(path)
    # A previous release is read strictly as evidence of what is
    # installed. It still has to match every byte of its receipt.
    if not reference:
        for name in (path.absolute(), path.resolve(strict=True)):
            require(not os.path.lexists(name.parent / "SUPERSEDED"), "withdrawn release")
    require(not path.is_symlink(), "linked release file")
    with open(path, "rb", opener=lambda p, f: os.open(p, f | os.O_NONBLOCK | os.O_NOFOLLOW)) as stream:
        info = os.fstat(stream.fileno())
        require(stat.S_ISREG(info.st_mode) and 0 < info.st_size <= maximum
                and (not single or info.st_nlink == 1), "invalid release file")
        yield stream
        after = os.fstat(stream.fileno())
        require(info.st_size == after.st_size and info.st_mtime_ns == after.st_mtime_ns
                and info.st_ctime_ns == after.st_ctime_ns, "release file changed")


def read(path, maximum, *, single=False, reference=False):
    """Read at most one byte beyond the size observed on opening."""
    with checked_file(path, maximum, single=single, reference=reference) as stream:
        size = os.fstat(stream.fileno()).st_size
        data = stream.read(size + 1)
        require(len(data) == size, "short or growing release file")
        return data


# Earlier controllers can include a previous receipt as well. Identify the
# active receipt by the reviewed binary and the complete header digest.
LEGACY = {
    "4ad01ced6b399c94bac029a3c15c001a0a1d3f29d475968c3f676121a766fd44":
        "03bd0116e22ae5c4724d6fad3248b470a6b207b0ebc2e501980b57097253c923",
    "86bf4028245f9b3b606fb115aee22b1a77f504760b1dc803277a1edab7ee1e09":
        "eb9affb48c1f70b7595a609c14f4d8a89a24be74576ba0ac19b50cd106a548da",
    "8c189ec35258bb6f421642eacbbf9ad10700cdd51ac33efad383dec3f815c5af":
        "6a05f08914f2979eae37aa5dd59a4aab41717429ed931d83284588ecb6451438",
    "a86787a4b09f00cd31027c838f28259f51f4d510c65d7f0d80c7739c160d5565":
        "953d4529cc333574e06e38eea5e499ae2a6ed92c16c93e21773bd98bad96cacb",
    "12be3febf9a345b63606b5f8fc1d234808c6576e4115431a2bdd5e465bcb0f4b":
        "011567d1e185e27678475a184cddddef2b6a20ae1588a0afa8efefb1fa8aa511",
    "4195bbc538f8142ea1bd1353b8acd0bd9d2919b22dc9d55f4e8949e60846ce54":
        "d4cad45781f27224282df547108df4f49c0ece0038f1aaf540fdc1811fa2205c",
}
MARK = b"Lumo Web current 1\0"


def engine_record(controller, marker):
    require(controller.count(marker) == 1, "ambiguous Web controller")
    data = controller.partition(marker)[2]
    size = int.from_bytes(data[:4], "little")
    require(0 < size <= 192 << 10 and size <= len(data) - 4, "bad Web receipt size")
    return data[4:4 + size]


def active_engine(controller):
    """Return the current receipt, never a rollback receipt found nearby."""
    if MARK in controller:
        return engine_record(controller, MARK)
    expected = LEGACY.get(sha256(controller).hexdigest())
    if expected:
        for match in re.finditer(rb'\{"format":1,"engine":"[^\n]{1,196608}\n', controller):
            if sha256(match[0]).hexdigest() == expected:
                return match[0]
        raise ValueError("missing Web receipt")
    return None


def addition(path):
    """Extensions understood by the persistent restore reader in archive.rs."""
    if path.startswith("bin/lumo-"):
        name = path[9:]
        if (name not in PROGRAMS | OPTIONAL | {"first", "shell"} and 1 <= len(name) <= 40
                and re.fullmatch(r"[a-z0-9]+(?:-[a-z0-9]+)*", name)):
            return 0o755
    elif (path not in DATA | {LICENSE} and ".." not in path
          and re.fullmatch(r"etc/licenses/[A-Za-z0-9][A-Za-z0-9._+-]{0,47}-(LICENSE|COPYRIGHT)", path)):
        return 0o644
    return None


def additions(data):
    return "".join(f"{sha256(data[name]).hexdigest()}  {name}\n"
                   for name in sorted(data) if addition(name)).encode("ascii")


def extend(source, tree):
    """The optional additions directory is flat. Reject leftovers, links and collisions."""
    require(source.is_dir() and not source.is_symlink(), "expected the additions directory")
    entries = {}
    remaining = MAX_RELEASE
    for path in source.iterdir():
        dest = ("bin/" if path.name.startswith("lumo-") and not
                path.name.endswith(("-LICENSE", "-COPYRIGHT")) else "etc/licenses/") + path.name
        require(addition(dest) and len(entries) < LIMIT, "unexpected addition")
        body = read(path, remaining, single=True)
        remaining -= len(body)
        entries[dest] = body
    require(entries, "empty additions directory")
    entries[ADDITIONS] = additions(entries)
    for name, body in entries.items():
        with (tree / name).open("xb") as output:
            os.fchmod(output.fileno(), addition(name) or 0o644)
            output.write(body)


def check_released(name, program, *, private=False):
    """Refuse the first pairing over Bluetooth. `private` is an archive with the owner's login."""
    allowed = private and sha256(program).hexdigest() in PAIRING_BUILD
    require(allowed or not any(mark in program for mark in UNRELEASED),
            f"{name} has the first pairing over Bluetooth, which no release may have")


def player_protocol(program):
    # A permanent reader can check that both ends agree even after a
    # future protocol change. The version is part of the socket path.
    versions = {m[1] for m in re.finditer(rb"/tmp/lumo-base/player-([0-9]{4})\.sock", program)}
    require(len(versions) == 1 and b"0000" not in versions, "missing or ambiguous Player protocol")
    return versions.pop()


def desktop_protocol(program):
    # `PROTOCOL` in line/src/desktop.rs. Base says it when it opens the desktop.
    versions = set(re.findall(rb"lumo-desktop-protocol-([0-9]{4})", program))
    require(len(versions) == 1, "missing or ambiguous Desktop protocol")
    return versions.pop()


def check_player_logins(before, files):
    # A removal uses the incoming starter with the previous Player.
    # For an addition or update, check the Player that will write the files.
    player = files.get(PLAYER, before.get(PLAYER, b""))
    names = b"session.json session.new music.json music.new photos.json photos.new"
    if b"access.json\0" in player:
        names += b" access.json access.new"
    elif b"music.json\0" not in player and b"photos.json\0" not in player:
        return
    require(names in files["bin/lumo-start"],
            "the starter cannot remove all Player accounts and settings. Update the starter with Player")


def inventory(archive):
    return contents(read(archive, MAX_RELEASE))


def contents(raw, *, reversible=False, reference=False):
    """Index one snapshot. The caller explicitly selects the public layout."""
    require(0 < len(raw) <= MAX_RELEASE and len(raw) % RECORD == 0, "incomplete archive record")
    folders = DIRECTORIES - {"bin/wifi", "owner"} if reversible else DIRECTORIES
    data = DATA - PRIVATE if reversible else DATA
    allowed = dict(LINKS)
    if reversible:
        allowed["bin/wifi"] = "/system/original/bin/wifi"
    programs = PROGRAMS | (OPTIONAL - {"update"} if reversible else OPTIONAL)
    login_body = ORIGINAL_LOGIN if reversible else LOGIN
    files, dirs, links = {}, set(), {}
    offset = 0
    # Read headers ourselves. In particular, never follow a PAX extension,
    # sparse file, GNU long name or hard link on behalf of the input.
    while raw[offset:offset + 512] != bytes(512):
        header = raw[offset:offset + 512]
        require(len(header) == 512 and offset < len(raw), "missing archive end")
        require(len(files) + len(dirs) + len(links) < LIMIT, "too many archive members")
        require(header[156:157] in (b"0", b"2", b"5"), "unexpected archive entry")
        member = tarfile.TarInfo.frombuf(header, "ascii", "strict")
        require(header == member.tobuf(tarfile.USTAR_FORMAT, "ascii", "strict")
                and member.uid == member.gid == member.mtime == 0 and not member.uname
                and not member.gname and member.size >= 0, "unexpected archive metadata")
        path = member.name.removeprefix("tree/") if member.name != "tree" else ""
        require((member.name == "tree" or member.name.startswith("tree/"))
                and path not in files and path not in dirs and path not in links
                and (not path or path.rpartition("/")[0] in dirs), "duplicate or misplaced entry")
        offset += 512
        end = offset + member.size
        require(end <= len(raw), "short archive member")
        if member.isdir():
            require(member.mode == 0o755 and not member.size and not member.linkname
                    and path in folders | HUB, "unexpected directory")
            dirs.add(path)
        elif member.issym():
            require(member.mode == 0o777 and not member.size
                    and allowed.get(path) == member.linkname, "unexpected link")
            links[path] = member.linkname
        else:
            program = path.removeprefix("bin/lumo-") in programs and path.startswith("bin/lumo-")
            login = path == "bin/clean_debug_log.sh"
            app = re.fullmatch(r"share/lumo-hub/[a-z0-9]{1,22}\.lumo", path)
            extra_mode = addition(path)
            require(program or login or app or path in data | {LICENSE, LIBRARY, ADDITIONS}
                    or extra_mode, "unexpected file")
            require(member.mode == (extra_mode or (0o755 if program or login else 0o644))
                    and not member.linkname and member.size, "invalid file mode or size")
            if login:
                require(raw[offset:end] == login_body, "unexpected login starter")
            files[path] = raw[offset:end]
        offset = (end + 511) // 512 * 512
        require(not any(raw[end:offset]), "nonzero file padding")
    require(len(raw) == ((offset + 1024 + RECORD - 1) // RECORD) * RECORD
            and not any(raw[offset:]), "incomplete or trailing archive data")
    require(allowed == links and data <= files.keys() and "bin/clean_debug_log.sh" in files
            and all("bin/lumo-" + p in files for p in PROGRAMS), "missing release component")
    hub = "bin/lumo-hub" in files
    require(dirs == (folders | HUB if hub else folders)
            and hub == any(k.startswith("share/") for k in files)
            and (hub or "bin/lumo-web" not in files), "incomplete Hub or Web installation")
    require((LIBRARY in files) == (LICENSE in files), "withdrawn or incomplete Cast player")
    require(files.get(ADDITIONS, b"") == additions(files), "wrong or missing additions inventory")
    require((PLAYER in files) == (PLAYER_NOTICE in files), "incomplete Player and CA notice")
    if PLAYER in files:
        protocol = player_protocol(files[PLAYER])
        require(hub and player_protocol(files["bin/lumo-base"]) == protocol,
                "Player needs Hub and a compatible Base")
        if not reference:
            check_player_logins({}, files)
    if DESKTOP in files:
        protocols = [desktop_protocol(files[name]) for name in (DESKTOP, "bin/lumo-base")]
        require(hub and protocols[0] == protocols[1], "Desktop needs Hub and a compatible Base")
    # The version is computed exactly as in tree.sh, without the version file.
    h = sha256()
    digests = {k: sha256(v).hexdigest() for k, v in files.items()}
    if not reference:
        require(not WITHDRAWN.intersection(digests.values()), "withdrawn release component")
        for name, body in files.items():
            check_released(name, body, private=not reversible)
    for name in sorted(files.keys() - {"etc/version"}):
        h.update(f"{digests[name]}  ./{name}\n".encode("ascii"))
    for name, target in sorted(links.items()):
        h.update(f"./{name} {target}\n".encode("ascii"))
    version = h.hexdigest()[:12]
    require(files["etc/version"] == (version + "\n").encode(), "wrong content version")
    if not reference:
        require(version not in WITHDRAWN, "withdrawn release")
    # Do not put the owner's keys or the radio files into the manifest.
    components = {k: v for k, v in digests.items()
                  if k.startswith(("bin/lumo-", "etc/licenses/", "share/")) or k in (LIBRARY, ADDITIONS)}
    info = {"version": version, "sha256": sha256(raw).hexdigest(), "components": components}
    if PLAYER in files:
        info["player"] = {"protocol": int(protocol)}
    current = active_engine(files.get("bin/lumo-web", b""))
    require(current is not None or "bin/lumo-web" not in files, "unrecognized Web controller")
    if current is not None:
        engine = json.loads(current)
        require(isinstance(engine, dict) and isinstance(engine.get("sha256"), str)
                and re.fullmatch("[a-f0-9]{64}", engine["sha256"]), "bad Web receipt")
        info["web"] = {"receipt": sha256(current).hexdigest(), "payload": engine["sha256"],
                       "viewer": engine.get("viewer", 0)}
    return info, files


def checked_release(path, archive, previous=None, *, reference=False):
    line = read(path, 128, reference=reference)
    match = re.fullmatch(rb"([0-9a-f]{12}) ([0-9a-f]{12}) ([0-9a-f]{64})\n", line)
    require(match, "invalid release receipt")
    source, target, digest = (s.decode("ascii") for s in match.groups())
    raw = read(archive, MAX_RELEASE, reference=reference)
    data, files = contents(raw, reference=reference)
    require(source != target and (previous is None or source == previous)
            and (target, digest) == (data["version"], data["sha256"]), "release receipt mismatch")
    return source, data, files


def receipt(path, archive, previous=None, *, reference=False):
    return checked_release(path, archive, previous, reference=reference)[:2]


def describe(before, after):
    old, _ = inventory(before)
    new, _ = inventory(after)
    require(old["version"] != new["version"], "unchanged release")
    return {"format": 1, "from": old, "to": new}


def payload(path, expected, *, reference=False):
    """Hash a potentially large engine without reading it all into RAM."""
    with checked_file(path, 224 << 20, single=True, reference=reference) as stream:
        digest = sha256()
        remaining = os.fstat(stream.fileno()).st_size
        while remaining:
            chunk = stream.read(min(remaining, 65536))
            require(chunk, "short engine payload")
            remaining -= len(chunk)
            digest.update(chunk)
        require(not stream.read(1) and digest.hexdigest() == expected, "wrong engine payload")


def manifest(path, old, new, *, reference=False):
    expected = {"format": 1, "from": old, "to": new}
    raw = (json.dumps(expected, indent=2, sort_keys=True) + "\n").encode("ascii")
    require(read(path, 192 << 10, reference=reference) == raw, "incompatible component manifest")
    header = path.with_name("engine.json")
    body = path.with_name("engine.bin")
    if "web" in new:
        require(sha256(read(header, 192 << 10, reference=reference)).hexdigest() == new["web"]["receipt"],
                "incorrect Web Engine receipt")
        if old.get("web", {}).get("payload") != new["web"]["payload"] or os.path.lexists(body):
            payload(body, new["web"]["payload"], reference=reference)
    else:
        require(not os.path.lexists(header) and not os.path.lexists(body), "unexpected Web Engine files")


def installed_system(path):
    # An update can leave a withdrawn release. This archive is only
    # evidence of the starting version and is never staged for transfer.
    return contents(read(path, MAX_RELEASE, reference=True), reference=True)


def same_owner(saved, files):
    check_player_logins(saved, files)
    require(all(saved[k] == files[k] for k in PRIVATE), "different owner or radio files")


def same_system(old, saved, new, files):
    same_owner(saved, files)
    require(old.get("web") == new.get("web"), "use a Web release to change the engine")


def forward(path, archive, installed):
    """Verify one direction against the actual source archive, without creating a reverse package."""
    source, target, files = checked_release(path, archive)
    prior, saved = installed_system(installed)
    require(prior["version"] == source, "different installed release")
    same_system(prior, saved, target, files)
    manifest(path.resolve(strict=True).with_name("components.json"), prior, target)
    return prior, target


def stage_files(out, raw, old, new, files):
    """Write one side of a release in a caller's private scratch directory."""
    out.mkdir(mode=0o700)
    (out / "release.tar").write_bytes(raw)
    (out / "release.txt").write_text(
        f'{old["version"]} {new["version"]} {new["sha256"]}\n', encoding="ascii")
    info = {"format": 1, "from": old, "to": new}
    (out / "components.json").write_text(json.dumps(info, indent=2, sort_keys=True) + "\n", encoding="ascii")
    if "web" in new:
        (out / "engine.json").write_bytes(active_engine(files["bin/lumo-web"]))
    for file in out.iterdir():
        file.chmod(0o600)


def stage_update(folder, archive, installed):
    """Bind the final, already checked bytes directly to the running build, in one direction."""
    require(not os.path.lexists(folder), "use a new private directory")
    old, saved = installed_system(installed)
    raw = read(archive, MAX_RELEASE)
    new, files = contents(raw)
    require(old["version"] != new["version"], "unchanged release")
    same_system(old, saved, new, files)
    # Never modify the installed release, the candidate or the fixed fallback.
    # An interrupted assembly leaves no installable folder.
    with TemporaryDirectory(dir=folder.parent, prefix=".lumo-stage-") as scratch:
        out = Path(scratch) / "ready"
        stage_files(out, raw, old, new, files)
        forward(out / "release.txt", out / "release.tar", installed)
        require(not os.path.lexists(folder), "release destination appeared")
        out.rename(folder)
    return new["version"]


def paired(path, archive):
    """Bind both directions, and any accompanying files, to the bytes to send."""
    source, target, files = checked_release(path, archive)
    path = path.resolve(strict=True)
    folder = path.parent
    inverse = folder.parent if folder.name == "rollback" else folder / "rollback"
    require(not inverse.is_symlink(), "linked inverse release")
    _, prior, saved = checked_release(inverse / "release.txt", inverse / "release.tar",
                                     target["version"], reference=True)
    check_player_logins(saved, files)
    require(prior["version"] == source, "wrong inverse release")
    # The last installed packages predate component manifests. They still
    # require a complete, mutually checked inverse. Never accept half a pair.
    left, right = folder / "components.json", inverse / "components.json"
    current = (target["components"].get("bin/lumo-web"), prior["components"].get("bin/lumo-web"))
    tagged = any(key is not None and key not in LEGACY and "web" in info
                 for key, info in zip(current, (target, prior)))
    if tagged or "player" in target or "player" in prior or os.path.lexists(left) or os.path.lexists(right):
        manifest(left, prior, target)
        manifest(right, target, prior, reference=True)
    return prior, target


def prepared(path, archive):
    prior, target = paired(path, archive)
    return prior["version"], target


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--receipt", type=Path)
    action.add_argument("--prepared", type=Path)
    action.add_argument("--plan-update", type=Path)
    action.add_argument("--stage-update", type=Path, help="prepare a single update in a new folder")
    parser.add_argument("--installed", type=Path, help="current release archive for a forward update")
    action.add_argument("--before", type=Path)
    action.add_argument("--save-engine", type=Path)
    action.add_argument("--save-additions", type=Path)
    args = parser.parse_args()
    if args.installed and not (args.plan_update or args.stage_update):
        parser.error("--installed requires --plan-update or --stage-update")
    if args.stage_update and not args.installed:
        parser.error("--stage-update needs --installed")
    try:
        if args.stage_update:
            print(stage_update(args.stage_update, args.archive, args.installed))
        elif args.plan_update:
            if args.installed:
                before, after = forward(args.plan_update, args.archive, args.installed)
            else:
                before, after = paired(args.plan_update, args.archive)
            remove = "player" in before and "player" not in after
            action = "remove-player" if remove else "keep"
            print(before["version"], after["version"], after["sha256"], action)
        elif args.prepared or args.receipt:
            source, target = (prepared if args.prepared else receipt)(args.prepared or args.receipt, args.archive)
            print(source, target["version"], target["sha256"])
        elif args.before:
            print(json.dumps(describe(args.before, args.archive), indent=2, sort_keys=True))
        else:
            data, files = inventory(args.archive)
            if args.save_additions and ADDITIONS in files:
                # Rebuild this *exact* validated inventory before changing
                # the named part. Never extract paths from tar onto disk.
                args.save_additions.mkdir(mode=0o700)
                for name, body in files.items():
                    if addition(name):
                        with (args.save_additions / Path(name).name).open("xb") as out:
                            out.write(body)
            if args.save_engine:
                header = active_engine(files.get("bin/lumo-web", b""))
                if header:
                    with args.save_engine.open("xb") as out:
                        out.write(header)
            print(data["version"])
    except (OSError, ValueError, OverflowError, tarfile.TarError) as error:
        raise SystemExit(f"Invalid release: {error}") from None


if __name__ == "__main__":
    main()
