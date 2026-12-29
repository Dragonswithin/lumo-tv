# SPDX-License-Identifier: GPL-2.0-or-later
"""Tiny package pairs made with tree.sh. No device material or network."""
from hashlib import sha256
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import shutil
import subprocess
import unittest
from unittest.mock import patch

import baseline
from baseline import release


def engine(folder, data, viewer=3, *, film=False):
    folder.mkdir(exist_ok=True)
    checksum = sha256(data).hexdigest()
    from install import FILMS
    receipt = dict(format=1, engine="2.54.6", viewer=viewer, sha256=checksum,
                   files=[[FILMS if film else "launch", len(data), not film, checksum]])
    (folder / "engine.json").write_bytes(json.dumps(receipt).encode())
    (folder / "engine.bin").write_bytes(data)


def kit(folder, runtime, previous=None, *, fixed=None):
    """Use different controllers with a real content ID and a shared fake owner."""
    rollback = folder / "rollback"
    rollback.mkdir(exist_ok=True)
    with TemporaryDirectory() as tmp:
        work = Path(tmp)
        programs, parts = work / "programs", work / "parts"
        (parts / "wifi").mkdir(parents=True)
        (programs / "catalog").mkdir(parents=True)
        for name in release.PROGRAMS | {"hub"}:
            (programs / ("lumo-" + name)).write_text("program-" + name)
        (programs / "catalog/app.lumo").write_text("test")
        for name in release.DATA - {"etc/version"}:
            dest = parts / "wifi" if "/wifi/" in name else parts if "owner/" in name else programs
            (dest / Path(name).name).write_text("test")
        for out, source in ((rollback, previous or runtime), (folder, runtime)):
            raw = (source / "engine.json").read_bytes()
            tag = release.MARK + len(raw).to_bytes(4, "little") + raw
            (programs / "lumo-web").write_bytes(out.name.encode() + tag)
            if previous is not None and out == folder:
                with (programs / "lumo-web").open("ab") as stream:
                    stream.write((previous / "engine.json").read_bytes())
                    anchor = ((fixed or previous) / "engine.json").read_bytes()
                    stream.write(baseline.RETURN + len(anchor).to_bytes(4, "little") + anchor)
            (out / "engine.json").write_bytes(raw)
            if previous is not None:
                shutil.copyfile(source / "engine.bin", out / "engine.bin")
            subprocess.run(["bash", Path(release.__file__).with_name("tree.sh"), "--hub-web",
                            programs, work / "tree", parts], check=True)
            subprocess.run(["tar", "--create", "--format=ustar", "--sort=name", "--mtime=@0",
                            "--owner=0", "--group=0", "--numeric-owner", "-C", work,
                            "-f", out / "release.tar", "tree"], check=True)
            shutil.rmtree(work / "tree")
    for source, target in ((folder, rollback), (rollback, folder)):
        info = release.describe(source / "release.tar", target / "release.tar")
        (target / "components.json").write_text(json.dumps(info, indent=2, sort_keys=True) + "\n")
        (target / "release.txt").write_text(
            f'{info["from"]["version"]} {info["to"]["version"]} {info["to"]["sha256"]}\n')
    return info["to"]["version"]


class LicensedAudio(unittest.TestCase):
    def test_only_the_measured_receiver_and_base_can_update_web(self):
        current, old = baseline.LICENSED_AUDIO, baseline.SEEK_AUDIO
        self.assertNotEqual(current[0], old[0])
        self.assertNotEqual(current[1], old[1])
        self.assertEqual({worker for worker, allowed in baseline.WORKERS.items() if current in allowed},
                         set(baseline.LICENSED_WORKERS))
        self.assertTrue(baseline.LICENSED_WORKERS)
        # Use just the runtime inventory and a controller receipt. No build or device.
        saved = Path("test-package")
        for worker, source in baseline.LICENSED_WORKERS.items():
            self.assertEqual(baseline.WORKERS[worker], (current,))
            self.assertEqual(baseline.MEDIA_SOURCES[worker], source)
            for base, files in (
                (worker, current),
                (worker, (current[0], *old[1:])),
                (worker, (old[0], *current[1:])),
                (worker, (*current[:2], None)),
                (worker, old),
                (baseline.SEEK_BASE, current),
                ("0" * 64, current),
            ):
                components = {k.removeprefix("tree/"): v for k, v in zip(baseline.PRODUCTS, files)}
                components["bin/lumo-base"] = base
                with self.subTest(base=base[:12], cast=files[0][:12]), patch.object(
                    release, "inventory", return_value=({"components": components}, {}),
                ), patch.object(release, "active_engine", return_value=b"receipt") as read:
                    if (base, files) == (worker, current):
                        self.assertEqual(baseline.runtime(saved), b"receipt")
                        continue
                    with self.assertRaisesRegex(ValueError, "unverified Base"):
                        baseline.runtime(saved)
                    read.assert_not_called()
                    if files in (current, old):
                        with patch.object(baseline, "receiver", return_value=files):
                            with self.assertRaisesRegex(SystemExit, "Unverified Base"):
                                baseline.check(Path("."), saved)
                    else:
                        self.assertNotIn(files, baseline.RECEIVERS)


class ControllerOnly(unittest.TestCase):
    def test_controller_carries_both_installed_receipts_and_only_changes_itself(self):
        def record(mark, raw):
            return mark + len(raw).to_bytes(4, "little") + raw

        active, fixed = b"current", b"original"
        current = record(release.MARK, active)
        anchor = record(baseline.RETURN, fixed)
        worker, cast = next(iter(baseline.LICENSED_WORKERS)), baseline.LICENSED_AUDIO
        components = {k.removeprefix("tree/"): v for k, v in zip(baseline.PRODUCTS, cast)}
        components["bin/lumo-base"] = worker
        original = {"bin/lumo-web": current + anchor, "etc/version": b"old"}
        new = {"bin/lumo-web": b"rebuilt" + current + anchor, "etc/version": b"new"}

        def inventory(path):
            return {"components": components}, original if path == "installed" else new

        with patch.object(release, "inventory", side_effect=inventory), TemporaryDirectory() as root:
            folder = Path(root)
            baseline.controller_files("installed", folder)
            self.assertEqual((folder / "engine.json").read_bytes(), active)
            self.assertEqual((folder / "return-engine.json").read_bytes(), fixed)
            baseline.check_controller("installed", "changed")
            for wrong in [current, record(release.MARK, b"other") + anchor,
                          current + record(baseline.RETURN, b"other")]:
                with patch.dict(new, {"bin/lumo-web": wrong}), self.assertRaises(ValueError):
                    baseline.check_controller("installed", "changed")
            with patch.dict(new, {"bin/lumo-hub": b"unexpected"}), self.assertRaises(ValueError):
                baseline.check_controller("installed", "changed")
            # A first update adopts the installed receipt as its fixed destination.
            original["bin/lumo-web"] = current
            with self.assertRaisesRegex(ValueError, "fixed Web receipt"):
                baseline.check_controller("installed", "changed")
            new["bin/lumo-web"] = current + record(baseline.RETURN, active)
            baseline.check_controller("installed", "changed")


class PairedSupport(unittest.TestCase):
    def setUp(self):
        scratch = TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.source, self.new = self.root / "old", self.root / "new"
        engine(self.source, b"original")
        engine(self.new, b"update")
        self.version = kit(self.root, self.new, self.source)
        self.undo = self.root / "rollback"

    def read(self, out):
        return release.prepared(out / "release.txt", out / "release.tar")

    def test_reject_inconsistent_components_or_missing_inverse_before_login(self):
        from install import send
        before, target = self.read(self.root)
        other, old = self.read(self.undo)
        self.assertEqual((before, self.version), (old["version"], other))
        self.assertEqual(target["version"], self.version)
        self.assertFalse(any("owner" in k or "wifi" in k for k in target["components"]))
        for path in ["components.json", "rollback/components.json", "rollback/release.txt",
                     "rollback/release.tar", "rollback/engine.json", "rollback/engine.bin",
                     "engine.json", "engine.bin"]:
            with self.subTest(path=path), patch("install.subprocess.run") as ssh:
                file = self.root / path
                original = file.read_bytes()
                file.write_bytes(original + b"x")
                with self.assertRaises((OSError, ValueError)):
                    send("root@tv.invalid", self.root, runtime=self.new)
                ssh.assert_not_called()
                file.unlink()
                with self.assertRaises((OSError, ValueError)):
                    self.read(self.root)
                file.write_bytes(original)

    def test_only_the_currently_installed_side_can_be_withdrawn(self):
        _, target = self.read(self.root)
        _, previous = self.read(self.undo)
        marker = self.root / "SUPERSEDED"
        marker.symlink_to("missing")
        with self.assertRaisesRegex(ValueError, "withdrawn"):
            self.read(self.root)
        self.assertEqual(self.read(self.undo), (target["version"], previous))
        # A stale inventory is still an error when escaping a withdrawn build.
        for name in ["release.tar", "release.txt", "engine.json", "engine.bin", "components.json"]:
            with self.subTest(name=name):
                path = self.root / name
                data = path.read_bytes()
                path.write_bytes(data + b"x")
                with self.assertRaises(ValueError):
                    self.read(self.undo)
                path.write_bytes(data)
        marker.unlink()
        for blocked in [target["version"], target["components"]["bin/lumo-web"]]:
            with patch.object(release, "WITHDRAWN", {blocked}):
                with self.assertRaisesRegex(ValueError, "withdrawn"):
                    self.read(self.root)
                self.assertEqual(self.read(self.undo), (target["version"], previous))
        (self.undo / "SUPERSEDED").touch()
        with self.assertRaisesRegex(ValueError, "withdrawn"):
            self.read(self.undo)
        self.assertEqual(self.read(self.root), (previous["version"], target))

    def test_programs_and_licences_need_a_complete_signed_inventory(self):
        make = Path(release.__file__).parent / "tests/release.sh"
        for owner in (True, False):
            with TemporaryDirectory() as tmp:
                command = ["bash", make, tmp, "base"] + (["owner"] if owner else [])
                raw = subprocess.check_output(command, env=dict(os.environ, TEST_ADDITIONS="yes"))
                info, files = release.contents(raw, reversible=not owner)
                for name in ("bin/lumo-player-2", "etc/licenses/Codec2-LICENSE",
                             "etc/licenses/lumo-extra-COPYRIGHT", release.ADDITIONS):
                    self.assertIn(name, info["components"])
                for name in ("bin/lumo-player-2", "etc/licenses/Codec2-LICENSE", release.ADDITIONS):
                    data = files[name]
                    bad = raw.replace(data, b"!" + data[1:], 1)
                    with self.assertRaisesRegex(ValueError, "additions inventory"):
                        release.contents(bad, reversible=not owner)

        for name in ("bin/lumo-", "bin/lumo-first", "bin/lumo-update", "bin/lumo-shell",
                     "bin/lumo-base", "bin/lumo-new--app", "bin/lumo-../root",
                     "etc/licenses/.foo-LICENSE", "etc/licenses/FFmpeg-LICENSE",
                     "etc/licenses/../bin/lumo-net", "owner/authorized_keys"):
            self.assertIsNone(release.addition(name))
        folder = self.root / "additions"
        folder.mkdir()
        (folder / "lumo-app").symlink_to(self.new / "engine.json")
        with self.assertRaises(ValueError):
            release.extend(folder, self.root)

    def test_runtime_requires_reviewed_worker_and_an_exact_previous_engine(self):
        saved = self.undo / "release.tar"
        with self.assertRaisesRegex(ValueError, "unverified Base"):
            baseline.runtime(saved)
        active = (self.source / "engine.json").read_bytes()
        with self.assertRaises(ValueError):
            baseline.previous_engine(saved, active, requested=self.new / "engine.json")
        self.assertEqual(baseline.previous_engine(saved, active, releases=self.root), self.undo / "engine.json")
        (self.undo / "engine.bin").write_bytes(b"different")
        with self.assertRaises(ValueError):
            baseline.previous_engine(saved, active, releases=self.root / "missing")

    def test_rejection_needs_all_three_programs(self):
        saved = self.undo / "release.tar"
        earlier = next(iter(baseline.HOLDER_WORKERS))
        current = baseline.REJECTION
        previous = baseline.HOLDER
        self.assertNotEqual(current[0], previous[0])
        self.assertNotEqual(current[1], previous[1])
        for new, source in baseline.REJECTION_WORKERS.items():
            self.assertEqual(baseline.MEDIA_SOURCES[new], source)
            expected = (current, baseline.TOGETHER) if new == baseline.TOGETHER_BASE else (current,)
            self.assertEqual(baseline.WORKERS[new], expected)
            for worker, products in ((new, previous), (earlier, current),
                                     (new, (current[0], *previous[1:])),
                                     (new, (previous[0], *current[1:]))):
                components = {k.removeprefix("tree/"): v
                              for k, v in zip(baseline.PRODUCTS, products)}
                components["bin/lumo-base"] = worker
                with self.subTest(base=worker[:12], cast=products[0][:12]), patch.object(
                    baseline.release, "inventory", return_value=({"components": components}, {}),
                ):
                    with self.assertRaisesRegex(ValueError, "unverified Base"):
                        baseline.runtime(saved)
                    if products in baseline.RECEIVERS:
                        with patch.object(baseline, "receiver", return_value=products):
                            with self.assertRaisesRegex(SystemExit, "Unverified Base"):
                                baseline.check(self.root, saved)
                    else:
                        self.assertNotIn(products, baseline.RECEIVERS)

    def test_shared_redraw_is_bound_to_its_launcher_and_worker(self):
        saved = self.undo / "release.tar"
        receiver = baseline.TOGETHER
        self.assertEqual(receiver[1:], baseline.REJECTION[1:])
        self.assertNotEqual(receiver[0], baseline.REJECTION[0])
        self.assertNotEqual(baseline.RECEIVERS[receiver][0], baseline.RECEIVERS[baseline.REJECTION][0])
        self.assertEqual(baseline.RECEIVERS[receiver][1], baseline.MEDIA_SOURCES[baseline.TOGETHER_BASE])
        for worker, allowed in baseline.WORKERS.items():
            if worker == baseline.TOGETHER_BASE or worker in baseline.TOGETHER_WORKERS:
                self.assertIn(receiver, allowed)
                continue
            self.assertNotIn(receiver, allowed)
            components = {k.removeprefix("tree/"): v for k, v in zip(baseline.PRODUCTS, receiver)}
            components["bin/lumo-base"] = worker
            with patch.object(baseline.release, "inventory", return_value=({"components": components}, {})):
                with self.assertRaisesRegex(ValueError, "unverified Base"):
                    baseline.runtime(saved)
                with patch.object(baseline, "receiver", return_value=receiver):
                    with self.assertRaisesRegex(SystemExit, "Unverified Base"):
                        baseline.check(self.root, saved)

    def test_the_avc_limits_are_part_of_the_worker_sources(self):
        with TemporaryDirectory() as scratch:
            root = Path(scratch).resolve()
            parts = ("line/src/cast",)
            folder = root / parts[0] / "h264"
            folder.mkdir(parents=True)
            reader = folder / "sequence.rs"
            reader.write_text('include!("limits.json");')
            historical = baseline.fingerprint(root, parts)
            limits = folder / "limits.json"
            limits.write_text("[[1920,1088,8]]")
            accepted = baseline.fingerprint(root, parts)
            self.assertNotEqual(accepted, historical)
            limits.write_text("[[1920,1088,16]]")
            self.assertNotEqual(accepted, baseline.fingerprint(root, parts))
            limits.unlink()
            self.assertEqual(baseline.fingerprint(root, parts), historical)
            limits.symlink_to(reader)
            with self.assertRaises(SystemExit):
                baseline.fingerprint(root, parts)
            reader.unlink()
            with self.assertRaises(SystemExit):
                baseline.fingerprint(root, parts)

    def test_new_workers_keep_the_matching_shared_redraw(self):
        saved = self.undo / "release.tar"
        self.assertTrue(baseline.TOGETHER_WORKERS)
        for base, source in baseline.TOGETHER_WORKERS.items():
            self.assertEqual(baseline.MEDIA_SOURCES[base], source)
            expected = ((baseline.TOGETHER, baseline.DRAW_COUNTS)
                        if base == baseline.DRAW_BASE else (baseline.TOGETHER,))
            self.assertEqual(baseline.WORKERS[base], expected)
            self.assertNotIn(base, baseline.REJECTION_WORKERS)
            components = {k.removeprefix("tree/"): v for k, v in zip(baseline.PRODUCTS, baseline.REJECTION)}
            components["bin/lumo-base"] = base
            with patch.object(baseline.release, "inventory", return_value=({"components": components}, {})):
                with self.assertRaisesRegex(ValueError, "unverified Base"):
                    baseline.runtime(saved)
                with patch.object(baseline, "receiver", return_value=baseline.REJECTION):
                    with self.assertRaisesRegex(SystemExit, "Unverified Base"):
                        baseline.check(self.root, saved)

    def test_draw_counts_allow_only_the_checked_pairs(self):
        launcher = baseline.DRAW_COUNTS
        self.assertEqual(launcher[1:], baseline.TOGETHER[1:])
        self.assertNotEqual(baseline.RECEIVERS[launcher][0], baseline.RECEIVERS[baseline.TOGETHER][0])
        self.assertEqual([worker for worker, allowed in baseline.WORKERS.items() if launcher in allowed],
                         [baseline.DRAW_BASE, *baseline.DRAW_WORKERS])
        for worker, source in baseline.DRAW_WORKERS.items():
            expected = (launcher, baseline.SEEK_AUDIO) if worker == baseline.SEEK_BASE else (launcher,)
            self.assertEqual(baseline.WORKERS[worker], expected)
            self.assertEqual(baseline.MEDIA_SOURCES[worker], source)
        # The same library and an earlier paired Base are insufficient.
        components = {k.removeprefix("tree/"): v for k, v in zip(baseline.PRODUCTS, launcher)}
        components["bin/lumo-base"] = baseline.TOGETHER_BASE
        with patch.object(baseline.release, "inventory", return_value=({"components": components}, {})):
            with self.assertRaisesRegex(ValueError, "unverified Base"):
                baseline.runtime(self.undo / "release.tar")
            with patch.object(baseline, "receiver", return_value=launcher):
                with self.assertRaisesRegex(SystemExit, "Unverified Base"):
                    baseline.check(self.undo, self.undo / "release.tar")

    def test_seek_audio_requires_the_complete_receiver_and_the_checked_base(self):
        seek = baseline.SEEK_AUDIO
        previous = baseline.DRAW_COUNTS
        self.assertEqual([k for k, allowed in baseline.WORKERS.items() if seek in allowed],
                         [baseline.SEEK_BASE, *baseline.SEEK_WORKERS])
        self.assertTrue(baseline.SEEK_WORKERS)
        for worker, source in baseline.SEEK_WORKERS.items():
            self.assertEqual(baseline.WORKERS[worker], (seek,))
            self.assertEqual(baseline.MEDIA_SOURCES[worker], source)
            self.assertNotIn(worker, baseline.DRAW_WORKERS)
        self.assertEqual(baseline.RECEIVERS[seek][1], baseline.MEDIA_SOURCES[baseline.SEEK_BASE])
        saved = self.undo / "release.tar"
        for launcher, library, worker in (
            (seek[0], previous[1], baseline.SEEK_BASE),
            (previous[0], seek[1], baseline.SEEK_BASE),
            (seek[0], seek[1], baseline.DRAW_BASE),
            *((previous[0], previous[1], base) for base in baseline.SEEK_WORKERS),
        ):
            files = launcher, library, seek[2]
            components = {k.removeprefix("tree/"): v for k, v in zip(baseline.PRODUCTS, files)}
            components["bin/lumo-base"] = worker
            with patch.object(baseline.release, "inventory", return_value=({"components": components}, {})):
                with self.assertRaisesRegex(ValueError, "unverified Base"):
                    baseline.runtime(saved)
                if files not in (seek, previous):
                    self.assertNotIn(files, baseline.RECEIVERS)
                else:
                    with patch.object(baseline, "receiver", return_value=files):
                        with self.assertRaisesRegex(SystemExit, "Unverified Base"):
                            baseline.check(self.root, saved)

    def test_menu_builds_use_their_measured_receiver(self):
        saved = self.undo / "release.tar"
        for worker in baseline.HOLDER_WORKERS:
            with self.subTest(base=worker[:12]):
                self.assertEqual(baseline.WORKERS[worker], (baseline.HOLDER,))
                components = {k.removeprefix("tree/"): digest
                              for k, digest in zip(baseline.PRODUCTS, baseline.ROWS)}
                components["bin/lumo-base"] = worker
                with patch.object(baseline, "receiver", return_value=baseline.ROWS), patch.object(
                    baseline.release, "inventory",
                    return_value=({"components": components}, {}),
                ):
                    with self.assertRaisesRegex(SystemExit, "Unverified Base"):
                        baseline.check(self.root, saved)
                    with self.assertRaisesRegex(ValueError, "unverified Base"):
                        baseline.runtime(saved)

    def test_new_cast_fault_reports_require_the_corresponding_worker(self):
        saved = self.undo / "release.tar"
        for path, text in (("base/src/lib.rs", "mod media;"), ("line/src/lib.rs", "pub mod cast;"),
                           ("base/src/main.rs", "worker::report_media_delay(now);")):
            file = self.root / path
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(text)
        # Same launcher, different media worker. A previously approved
        # source tree must fail even though all its files are present.
        receiver, earlier = baseline.RECEIVERS[baseline.HOLDER]
        builds = [(key, source) for key, source in baseline.HOLDER_WORKERS.items()
                  if source != earlier]
        self.assertTrue(builds)
        for base, source in builds:
            with self.subTest(base=base[:12]), patch.object(
                baseline, "receiver", return_value=baseline.HOLDER,
            ), patch.object(
                baseline.release, "inventory",
                return_value=({"components": {"bin/lumo-base": base}}, {}),
            ), patch.object(baseline, "fingerprint", side_effect=[receiver, earlier, receiver, source]):
                with self.assertRaisesRegex(SystemExit, "matching software receiver"):
                    baseline.check(self.root, saved)
                baseline.check(self.root, saved)

    def test_only_verified_workers_get_the_new_cast_launchers(self):
        saved = self.undo / "release.tar"
        earlier = next(key for key in baseline.SLOT_WORKERS if key != baseline.FILM_DELAY)
        for cast in (baseline.SETTINGS, baseline.CHILD, baseline.PRIVATE_FILES,
                     baseline.STRIPS, baseline.ROWS,
                     baseline.HOLDER):
            with self.subTest(launcher=cast[0][:12]):
                self.assertEqual(cast[1:], baseline.SLOT[1:])
                self.assertIn(cast, baseline.WORKERS[baseline.FILM_DELAY])
                components = {k.removeprefix("tree/"): digest
                              for k, digest in zip(baseline.PRODUCTS, cast)}
                components["bin/lumo-base"] = earlier
                with patch.object(baseline, "receiver", return_value=cast), patch.object(
                    baseline.release, "inventory",
                    return_value=({"components": components}, {}),
                ):
                    with self.assertRaisesRegex(SystemExit, "Unverified Base"):
                        baseline.check(self.root, saved)
                    with self.assertRaisesRegex(ValueError, "unverified Base"):
                        baseline.runtime(saved)

    def test_runtime_accepts_matched_alternatives_without_mixing_them(self):
        saved = self.undo / "release.tar"
        base = sha256(b"program-base").hexdigest()
        cast = (sha256(b"program-cast").hexdigest(), None, None)
        partial = ((cast[0], "library", "notice"), ("other", None, None))
        with patch.dict(baseline.WORKERS, {base: partial}):
            with self.assertRaisesRegex(ValueError, "unverified Base"):
                baseline.runtime(saved)
        with patch.dict(baseline.WORKERS, {base: (*partial, cast)}):
            self.assertEqual(baseline.runtime(saved), (self.source / "engine.json").read_bytes())

    def test_two_web_changes_keep_the_first_return_receipt(self):
        engine(self.source, b"first", film=True)
        engine(self.new, b"second", film=True)
        kit(self.root, self.new, self.source)
        saved = self.root / "release.tar"
        third = self.root / "third"
        engine(third, b"third", film=True)
        current = self.root / "current"
        current.mkdir()
        fixed = self.undo / "release.tar"
        ready = self.root / "return"
        approved = self.root / "return.json"
        base = sha256(b"program-base").hexdigest()
        cast = (sha256(b"program-cast").hexdigest(), None, None)
        with patch.dict(baseline.WORKERS, {base: (cast,)}), patch.dict(
                os.environ, LUMO_WEB_PREVIOUS_RECEIPT=str(self.new / "engine.json")):
            baseline.prepare(saved, third, save_return=approved)
            self.assertEqual(approved.read_bytes(), (self.source / "engine.json").read_bytes())
            kit(current, third, self.new)
            with self.assertRaisesRegex(ValueError, "fallback Web receipt"):
                baseline.stage_return(current / "release.tar", fixed, ready, releases=self.root)
            with self.assertRaisesRegex(ValueError, "changed the fixed"):
                baseline.bundle(saved, current, self.new, third)
            self.assertFalse(ready.exists())
            kit(current, third, self.new, fixed=self.source)
            for folder in current, current / "rollback":
                (folder / "engine.bin").unlink()
            baseline.bundle(saved, current, self.new, third)
        baseline.stage_return(current / "release.tar", fixed, ready, releases=self.root)
        self.assertEqual((ready / "rollback/engine.bin").read_bytes(), b"first")
        self.assertEqual((ready / "engine.bin").read_bytes(), b"third")

    def test_runtime_and_full_upgrades_carry_each_payload_and_the_exact_inverse(self):
        saved = self.undo / "release.tar"
        engine(self.source, b"old films", film=True)
        engine(self.new, b"new films", film=True)
        kit(self.root, self.new, self.source)
        base = sha256(b"program-base").hexdigest()
        cast = (sha256(b"program-cast").hexdigest(), None, None)
        with patch.dict(baseline.WORKERS, {base: (cast,)}), patch.dict(
                os.environ, LUMO_WEB_PREVIOUS_RECEIPT=str(self.source / "engine.json")):
            self.assertEqual(baseline.prepare(saved, self.new), self.source / "engine.json")
            for only in (True, False):
                with self.subTest(runtime_only=only):
                    for folder in self.root, self.undo:
                        (folder / "engine.bin").unlink()
                    baseline.bundle(saved, self.root, self.source, self.new, runtime_only=only)
                    self.assertEqual((self.root / "engine.bin").read_bytes(), b"new films")
                    self.assertEqual((self.undo / "engine.bin").read_bytes(), b"old films")
                    self.assertEqual(self.read(self.root)[0], self.read(self.undo)[1]["version"])

    def test_read_only_regular_engine_files_and_detect_open_file_changes(self):
        from install import verified_engine
        for name in ("engine.bin", "engine.json"):
            path = self.source / name
            copy = path.rename(self.source / "copy")
            os.mkfifo(path)
            with self.assertRaises(ValueError):
                verified_engine(self.source)
            path.unlink()
            path.hardlink_to(copy)
            with self.assertRaises(ValueError):
                verified_engine(self.source)
            path.unlink()
            copy.rename(path)
        with self.assertRaisesRegex(ValueError, "changed"):
            with release.checked_file(path, 192 << 10, single=True) as source:
                self.assertTrue(source.read(1))
                path.write_bytes(b"changed")

    def test_version_is_derived_from_content_and_the_whole_archive_is_checked(self):
        raw = (self.root / "release.tar").read_bytes()
        file = self.root / "bad.tar"
        for damaged in (raw[:-512], raw + bytes(release.RECORD),
                        raw.replace(b"program-base", b"program-BASE", 1),
                        raw[:-1] + b"x", raw[:512] + raw[:-512]):
            with self.subTest(length=len(damaged)):
                file.write_bytes(damaged)
                with self.assertRaises(ValueError):
                    release.inventory(file)
        with patch.object(release, "WITHDRAWN", {sha256(b"program-base").hexdigest()}):
            with self.assertRaisesRegex(ValueError, "withdrawn"):
                release.inventory(self.root / "release.tar")
