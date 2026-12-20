# SPDX-License-Identifier: GPL-2.0-or-later
"""One private catalog per window. Only the guest can install a package."""
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1] / "apps"
BASE = 0x0bd00000
BLOCK = 65536
STORE = BASE + BLOCK
STORAGE = 5 * BLOCK
PAGE = BASE + 6 * BLOCK
CATALOG = BASE + 7 * BLOCK
RUNTIME = BASE + (1 << 20)


def asset(directory, name):
    # File names in these lab manifests never select filesystem paths.
    path = directory / name
    if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= 24576:
        raise ValueError(f"Invalid local app file {name}")
    return path.read_text(encoding="utf-8")


def content(version=0, app=None):
    if app is None:
        app = "jellyfin" if version else "start"
    if (app, version) not in {("start", 0), ("jellyfin", 1), ("jellyfin", 2), ("watchlist", 1)}:
        raise ValueError("Unknown lab app or version")
    directory = ROOT / app
    scripts = ["main.js"] + (["search.js"] if version == 2 else [])
    data = {}
    if version:
        manifest = json.loads(asset(directory, f"v{version}.json"))
        if manifest != {
            "id": f"org.lumo.{app}", "version": version, "name": app.title(), "publisher": "Lumo lab",
            "entry": "index.html", "api": 1, "scripts": scripts,
            "permissions": ["storage.local"] if app == "watchlist" else ["jellyfin.library", "media.playback"],
        }:
            raise ValueError("Unexpected app manifest")
        data["manifest"] = manifest
    data["html"] = asset(directory, "index.html")
    data["css"] = asset(directory, "theme.css")
    data["script"] = "\n".join(asset(directory, name) for name in scripts)
    body = json.dumps(data, separators=(",", ":"), sort_keys=True).encode()
    if len(body) > 48000:
        raise ValueError("TV document too large")
    return body


def framed(body):
    return struct.pack("<I", len(body)) + body


def sign_catalog(packages):
    """Create a test authority in RAM. Its public key lives for this window only."""
    def run(*args, data=None):
        result = subprocess.run(["openssl", *args], input=data, stdout=subprocess.PIPE,
                                stderr=subprocess.DEVNULL, timeout=10, check=False)
        if result.returncode:
            raise ValueError("OpenSSL could not prepare the private development catalog")
        return result.stdout

    private = run("genpkey", "-algorithm", "ED25519")
    public = run("pkey", "-pubout", "-outform", "DER", data=private)
    # 12-byte Ed25519 SubjectPublicKeyInfo prefix followed by the raw verification key.
    if len(public) != 44 or not public.startswith(bytes.fromhex("302a300506032b6570032100")):
        raise ValueError("Unexpected development public key")
    with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR", "/var/tmp"), prefix="lumo-catalog.") as work:
        def sign(body):
            plain = Path(work) / "message"
            plain.write_bytes(body)
            signature = run("pkeyutl", "-sign", "-rawin", "-inkey", "/dev/stdin", "-in", plain, data=private)
            if len(signature) != 64:
                raise ValueError("Invalid development signature")
            return signature + body

        signed = [sign(pkg) for pkg in packages]
        index = sign(b"LC02" + b"".join(hashlib.sha256(pkg).digest() for pkg in signed))
    return public[-32:], index, signed


class Apps:
    def __init__(self, products):
        self.browser = (products / "browser").read_bytes()
        self.page = framed(content())
        public, index, packages = sign_catalog([content(1), content(2), content(1, "watchlist")])
        self.header = b"LWA2" + struct.pack("<I", len(self.browser)) + public
        self.index = framed(index)
        self.packages = [framed(pkg) for pkg in packages]

    def prepare(self, ram, retained):
        def write(offset, data):
            if os.pwrite(ram, data, offset) != len(data):
                raise OSError("Incomplete virtual app transfer")

        write(BASE, self.header)
        write(RUNTIME, self.browser)
        write(PAGE, self.page)
        write(CATALOG, self.index)
        for i, data in enumerate(self.packages, 1):
            write(CATALOG + i * BLOCK, data)
        if retained is not None:
            if len(retained) != STORAGE:
                raise ValueError("Invalid virtual app storage")
            write(STORE, retained)
