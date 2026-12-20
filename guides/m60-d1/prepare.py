"""Local-only file builder for the Vizio M60-D1, firmware 11.0.120.1-1.

Read copies from ./stock. Write to a NEW ./prepared/<step> folder.
No TV connection, remote commands, system mounts or account data needed.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
from xml.etree import ElementTree as ET

STOCK = Path("stock")
DCP = "dcp_sys.sh"
REG = "config.json"
TYPES = "vizio_typename_default.conf"
APP = "ApplicationList.xml"
HOOK = "dhcpcd.exit-hook"
DAEMON = "storaged"
MANIFEST = "manifest.json"

# SHA-256 of the exact inputs and outputs verified on this release.
ORIGINAL = {
    DAEMON: "451843bc7f0b0e2de679833663ab8fcda33a267c8d4f98c2df3c19dde0bbd4e5",
    APP: "eedec3afa82100fca0b1f50e5e25688b6d799e7ea4ae6bee9bf3fdf70f453457",
    DCP: "848de892eaa055b324d86d31995a19c8f4459754f1dc4a9c3a225a392db67a4b",
    REG: "bb1c63520b6da49215fda4c0e0e4841d5e088cc229706b453efcea2c8a473bce",
    TYPES: "dd730d4826543d8c9917459404c5e7d73f93cf2b38c8aee635443b4291d0096b",
}
RESULT = {
    DAEMON: "ef6d8de69a639f211200dc8d4622b4167eda8e727623599a1c69a6abde60deab",
    APP: "22173d05ed03f962e485a2cd398d33333037b70b82b74dcbcc561dc9e7719b7e",
    DCP: "ed70c5e020924507fff0908fc379b35c63cc734078eb94edec33544ac01efa64",
    REG: "875f66907308185a91c3a2cca1c7acd18eb5ea413dd42de44d25689bf3e978b8",
    TYPES: "faae6b870eff4cb124d3e211089493bf3bce82c67565ef7e659008365622731d",
    HOOK: "f3d23cf023e29190a4da983fcfce2b539f5d83764eee58ed04e8ccfe4e280063",
}
WITH_HOOK = "10895c5dade17094914542d482858e76688ad3a14050c799cfba21acf929193c"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def checked(path, expected):
    require(path.is_file() and not path.is_symlink(), f"Missing or linked file {path}")
    data = path.read_bytes()
    require(hashlib.sha256(data).hexdigest() == expected,
            f"Unexpected SHA-256 for {path}. Stop and check the original.")
    return data


def storage():
    # Same Thumb instructions as idle.S. Both offsets are file offsets.
    data = bytearray(checked(STOCK / DAEMON, ORIGINAL[DAEMON]))
    pause = bytes.fromhex(
        "012b1cf29a811cf08d811dee701fc96c0a295cf0878181b4"
        "03a00021a22700df81bc1cf07fb900bf0000000000e1f505")
    require(not any(data[0x190:0x200]) and data[0x1c4c6:0x1c4ca].hex() == "012bf4d9",
            "Unexpected storage daemon layout")
    data[0x190:0x190+len(pause)] = pause
    data[0x1c4c6:0x1c4ca] = bytes.fromhex("e3f763be")
    return {DAEMON: bytes(data)}


def netflix():
    data = checked(STOCK / APP, ORIGINAL[APP])
    # Keep encoding, whitespace, comments, other app IDs and nested helpers.
    removed = ET.fromstring(data[7273:7273+936].strip())
    require(removed.tag == "Application" and removed.find("AppName").get("Val") == "netflix"
            and removed.find("Index").get("Val") == "6", "Unexpected launcher record")
    out = data[:7273] + data[7273+936:]
    require(len(ET.fromstring(out).findall("./Application")) == 18, "Launcher count changed")
    return {APP: out}


def dai():
    boot, registry, types = [checked(STOCK / f, ORIGINAL[f]) for f in (DCP, REG, TYPES)]
    start = boot.index(b"apps_remount.sh dai\n")
    end = boot.index(b"apps_remount.sh viziondk\n", start)
    boot = (boot[:start] + boot[end:]).replace(b"insmod /system/bin/drivers/dai_wm_capture_dev.ko\n", b"")
    start = registry.index(b'\t{\n\t\t"name": "DAI"')
    end = registry.index(b"\t},\n", start) + 4
    config = registry[:start] + registry[end:]
    require(json.loads(config) == [r for r in json.loads(registry) if r["name"] != "DAI"],
            "An unrelated app registration changed")
    return {DCP: boot, REG: config, TYPES: types.replace(b"DAI /data/apps/dai;", b"")}


def updates():
    # This step follows DAI removal. It must preserve the earlier change.
    boot = checked(Path("prepared/dai") / DCP, RESULT[DCP])
    hook = checked(Path(__file__).with_name(HOOK), RESULT[HOOK])
    pos = boot.index(b"#Prepare for standalone apps\n")
    block = (b"# Keep local update rules in place on static connections as well as DHCP.\n"
             b"if test -r /system/etc/dhcpcd/dhcpcd.exit-hook; then\n"
             b"    /bin/sh /system/etc/dhcpcd/dhcpcd.exit-hook\nfi\n\n")
    return {DCP: boot[:pos] + block + boot[pos:], HOOK: hook}


def unique_keys(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs), "Duplicate manifest keys")
    return result


def manifest():
    # This local inventory can differ from TV to TV. Preserve every other entry.
    path = STOCK / MANIFEST
    require(path.is_file() and not path.is_symlink(), "Missing local manifest")
    data = json.loads(path.read_bytes(), object_pairs_hook=unique_keys)
    require(isinstance(data, dict) and isinstance(data.get("APPS"), dict), "Unknown manifest layout")
    require("DAI" in data["APPS"], "No DAI record. Skip this step.")
    del data["APPS"]["DAI"]
    out = json.dumps(data, indent=4, allow_nan=False).encode()
    require(json.loads(out) == data, "Manifest did not round-trip")
    return {MANIFEST: out}


def main():
    stages = {f.__name__: f for f in (storage, netflix, dai, updates, manifest)}
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=stages)
    step = parser.parse_args().step
    os.umask(0o077)
    files = stages[step]()
    for name, data in files.items():
        if name == MANIFEST:
            continue
        expected = WITH_HOOK if name == DCP and step == "updates" else RESULT[name]
        require(hashlib.sha256(data).hexdigest() == expected, f"Unexpected output for {name}")
    folder = Path("prepared") / step
    require(not folder.parent.is_symlink(), "Use a local working directory")
    folder.mkdir(parents=True, exist_ok=False)
    for name, data in files.items():
        with (folder / name).open("xb") as stream:
            stream.write(data)
        print(hashlib.sha256(data).hexdigest(), folder / name)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, ET.ParseError) as exc:
        raise SystemExit(f"Stopped. {exc}") from exc
