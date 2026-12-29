# SPDX-License-Identifier: GPL-2.0-or-later
"""Release-asset boundary checks with a synthetic system and throwaway keys."""
import io
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_assets as build
import release_source as source


class Assets(unittest.TestCase):
    def setUp(self):
        parent = Path(os.environ.get("TMPDIR", "/var/tmp")).resolve()
        if not parent.is_relative_to("/var/tmp"):
            parent = Path("/var/tmp")
        temp = tempfile.TemporaryDirectory(dir=parent)
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def test_only_selected_blobs(self):
        def git(*args):
            return subprocess.check_output(["git", *args], text=True).strip()

        previous = Path.cwd()
        self.addCleanup(os.chdir, previous)
        os.chdir(self.root)
        git("init", "-q")
        files = source.FIXED | {f"{crate}/src/lib.rs" for crate in source.CRATES}
        for name in files | {"owner/authorized_keys", "build/firmware.bin", "tools/unlisted.py"}:
            path = Path(name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"source\n")
        git("add", "--force", "--", ".")
        tree = git("write-tree")
        Path("base/src/lib.rs").write_bytes(b"unreviewed\n")
        Path("base/src/new.rs").write_text("private")
        data = source.exported(tree)
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
            self.assertEqual({i.name.removeprefix("lumo-tv/") for i in archive}, files | {source.INDEX})
            self.assertEqual(archive.extractfile("lumo-tv/base/src/lib.rs").read(), b"source\n")
        expected = source.source_archive({name: b"source\n" for name in files})
        self.assertEqual(data, expected)
        Path("base/src/lib.rs").unlink()
        Path("base/src/lib.rs").symlink_to("../../owner/authorized_keys")
        git("add", "--force", "base/src/lib.rs")
        with self.assertRaises(ValueError):
            source.exported(git("write-tree"))
        with self.assertRaises(ValueError):
            source.exported("HEAD")
        with self.assertRaises(ValueError):
            source.packed("lumo-tv", {"../escape": b"hidden"})

    def test_release_and_download_are_signed_separately(self):
        temp = self.root
        private = temp / "ephemeral"
        subprocess.run(["openssl", "genpkey", "-algorithm", "Ed25519", "-out", private], check=True)
        key = subprocess.check_output(["openssl", "pkey", "-in", private, "-pubout", "-outform", "der"])[-32:].hex()

        def signature(message):
            data = temp / "message"
            data.write_bytes(message)
            return subprocess.check_output(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", private, "-in", data])

        raw = subprocess.check_output(["bash", build.ROOT / "start/tests/release.sh", temp, "synthetic"])
        message = build.distribute.header("8") + raw
        info, _ = build.distribute.inspect(message, "8")
        stage = temp / "stage"
        files = {name: name.encode() for name in build.ASSETS}
        files[build.RECORD] = build.record(files, info, key, "8")
        files[build.REQUEST] = message
        build.save(stage, files)
        with self.assertRaises(FileExistsError):
            build.save(stage, files)
        detached = temp / "package.sig"
        detached.write_bytes(signature(message))
        (stage / build.HOST).write_bytes(b"bad installer")
        with self.assertRaises(ValueError):
            build.finish(stage, detached, key, "8")
        (stage / build.HOST).write_bytes(files[build.HOST])
        assets = build.finish(stage, detached, key, "8")
        ready = temp / "ready"
        build.save(ready, assets)

        def read():
            return build.check(ready, key, "8")

        with self.assertRaises(ValueError):
            read()
        (ready / build.PROOF).write_bytes(signature(assets[build.SUMS]))
        self.assertEqual(read(), info["version"])
        with self.assertRaises(ValueError):
            build.check(ready, key, "9")
        extra = ready / "private"
        extra.write_bytes(b"private")
        with self.assertRaises(ValueError):
            read()
        extra.unlink()
        (ready / build.NOTICES).write_bytes(b"other notices")
        with self.assertRaises(ValueError):
            read()
        (ready / build.NOTICES).write_bytes(assets[build.NOTICES])
        # Even a valid outer signature cannot authorize a changed TV file.
        assets.pop(build.SUMS)
        assets[build.PACKAGE] = message + bytes(64)
        (ready / build.PACKAGE).write_bytes(assets[build.PACKAGE])
        sums = source.checksums(assets)
        (ready / build.SUMS).write_bytes(sums)
        (ready / build.PROOF).write_bytes(signature(sums))
        with self.assertRaises(ValueError):
            read()

    def test_identity(self):
        key = "aa" * 32
        for value, number in [(key, "0"), (key, "01"), (key, str(2**64)), ("ff", "7"), ("00" * 32, "1")]:
            with self.assertRaises(ValueError):
                build.policy(value, number)


if __name__ == "__main__":
    os.umask(0o077)
    unittest.main()
