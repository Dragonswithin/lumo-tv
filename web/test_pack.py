# SPDX-License-Identifier: GPL-2.0-or-later
"""Package tests. No TV or network."""
from contextlib import redirect_stderr, redirect_stdout
from dataclasses import replace
from io import BytesIO, StringIO
import json
import subprocess
import tarfile
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
import os
from unittest.mock import patch

import baseline
from test_support import kit
from pack import digest, package, publish
from install import FILMS, FONT_CACHE, FONTS, LIB, MONO, RETIRED, changed_files, send
from trials import (TRIALS, adapt_library, build, defer_preloads, for_everybody, keep_audio_pause,
                    limit_conversion, main as trials_main, observe_login, preset, refresh_paused_text, server_url, web_files)


class Runtime(unittest.TestCase):
    def test_only_the_desktop_window_and_network_get_private_folders(self):
        probe = Path(__file__).with_name("runtime") / "test_desktop.c"
        with TemporaryDirectory() as folder:
            binary = Path(folder) / "roles"
            for uid, flags in [(26183, []), (27000, ["-DUI_UID=27000"]),
                               (26189, ["-DLUMO_DESKTOP"]),
                               (27000, ["-DLUMO_DESKTOP", "-DUI_UID=27000"])]:
                with self.subTest(uid=uid):
                    subprocess.run(["cc", "-std=gnu11", "-Wall", "-Wextra", "-Werror",
                                    "-Wno-unused-parameter", f"-DEXPECT_UID={uid}", *flags,
                                    probe, "-o", binary], check=True)
                    subprocess.run([binary], check=True, stdin=subprocess.DEVNULL, cwd=folder)

    def test_a_failed_view_is_not_hidden_by_a_helper_that_ended_first(self):
        probe = Path(__file__).with_name("runtime") / "test_return.c"
        with TemporaryDirectory() as folder:
            binary = Path(folder) / "status"
            subprocess.run(["cc", "-std=gnu11", "-Wall", "-Wextra", "-Werror", "-Wno-unused-parameter",
                            probe, "-o", binary], check=True)
            subprocess.run([binary], check=True, stdin=subprocess.DEVNULL, cwd=folder)


class PublishedTrials(unittest.TestCase):
    def setUp(self):
        sandbox = TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        self.site = Path(sandbox.name) / "site"
        self.site.mkdir()

    def read(self, name, kind=tarfile.REGTYPE):
        data = BytesIO()
        with tarfile.open(fileobj=data, mode="w:gz") as out:
            for field, item_type in [("services/other/worker", tarfile.REGTYPE),
                                     ("applications/example/" + name, kind)]:
                member = tarfile.TarInfo("usr/palm/" + field)
                member.type = item_type
                member.size = 4 if item_type == tarfile.REGTYPE else 0
                out.addfile(member, BytesIO(b"page"))
        web_files(data.getvalue(), self.site, "example")

    def test_tv_changes_only_the_two_speculative_loads(self):
        js = self.site / "js/main-d91a9049.js"
        js.parent.mkdir()
        source = (b'x.task.runWhenIdle(()=>{log.info("Prewarming");load();});'
                  b'doWork("idle");doWork("play")')
        js.write_bytes(source)
        defer_preloads(self.site)
        tuned = js.read_bytes()
        guard = b'false&&'
        self.assertEqual(tuned.count(guard), 2)
        self.assertEqual(tuned.split(b"\n", 1)[1].replace(guard, b""), source)
        for other in (b"unknown", source + source):
            js.write_bytes(other)
            with self.assertRaises(ValueError):
                defer_preloads(self.site)
            self.assertEqual(js.read_bytes(), other)

    def test_tv_library_preserves_the_browser_probe_and_rejects_changed_layouts(self):
        directory = self.site / "js"
        directory.mkdir()
        motion, device = directory / "main-84781932.js", directory / "main-e96e9bea.js"
        a = b"const u=n-l/2+o/2,m=Math.max(0,d-l);"
        b = b'getFallbackDeviceId("litefin_web_"),o=document.createElement("video");'
        for layout, probe in [(b"", b), (a, b""), (a + a, b), (a, b + b)]:
            motion.write_bytes(layout)
            device.write_bytes(probe)
            with self.assertRaises(ValueError):
                adapt_library(self.site)
            self.assertEqual((motion.read_bytes(), device.read_bytes()), (layout, probe))
        motion.write_bytes(a)
        device.write_bytes(b)
        adapt_library(self.site)
        self.assertIn(b"window.lumoRowOffset(e,a,n,o,l,d,n-l/2+o/2)", motion.read_bytes())
        self.assertIn(b + b'if(typeof o.canPlayType!=="function")o.canPlayType=()=>"";', device.read_bytes())

    def test_litefin_limits_player_and_both_details_requests(self):
        folder = self.site / "js"
        folder.mkdir()
        player, details = folder / "player.js", folder / "details.js"
        send = b"headers:b,body:JSON.stringify(l)},3e4,"
        post = b"/PlaybackInfo?UserId=${n.api.userId}`,%s,{signal:"
        cached, early = post % b"x", post % b"M"
        method = b"this._currentPlayMethod=S,y.PlaySessionId"
        head = b"<head></head>"
        for a, b, page in [(cached, early, head), (send * 2 + cached, early, head),
                           (send, early, head), (send + cached * 2, early, head),
                           (send + cached, b"", head), (send + cached, early * 2, head),
                           (send + cached, early, head * 2)]:
            a += method
            player.write_bytes(a)
            details.write_bytes(b)
            with self.assertRaises(ValueError):
                limit_conversion(self.site, page)
            self.assertEqual((player.read_bytes(), details.read_bytes()), (a, b))
        details.write_bytes(early)
        for marker in [b"", method * 2]:
            player.write_bytes(send + cached + marker)
            with self.assertRaises(ValueError):
                limit_conversion(self.site, head)
            self.assertEqual(player.read_bytes(), send + cached + marker)
            self.assertEqual(details.read_bytes(), early)
        player.write_bytes(method + b"before" + send + b"middle" + cached + b"after")
        details.write_bytes(early + b"after")
        page = limit_conversion(self.site, head)
        self.assertEqual(page.count(b"window.lumoAvcLimits ="), 1)
        table = Path(__file__).resolve().parents[1] / "line/src/cast/h264/limits.json"
        limits = json.dumps(json.loads(table.read_text()), separators=(",", ":")).encode()
        self.assertEqual(page.count(b"})(" + limits + b");"), 1)
        self.assertIn(b"((lumoAvcReferences)=>{", page)
        for module, names in [(details, [b"M"]), (player, [b"l", b"x"])]:
            body = module.read_bytes()
            self.assertEqual(body.count(b"window.lumoVideoLimits("), len(names))
            for name in names:
                self.assertIn(b"{...%s,...window.lumoVideoLimits(%s.DeviceProfile,"
                              b"%s.EnableTranscoding,%s.AllowVideoStreamCopy," % ((name,) * 4), body)
                self.assertIn(b"find(s=>s.Id===%s.MediaSourceId)" % name, body)
            self.assertTrue(body.endswith(b",{signal:after"))
        self.assertEqual(body.count(b"window.lumoCheckVideo("), 1)
        self.assertIn(b"allowVideoStreamCopy=false", body)
        self.assertIn(b"," + method + b"beforeheaders:b,body:", body)
        self.assertIn(b"},3e4,middle", body)

    def test_audio_restart_preserves_pause_only_on_one_known_path(self):
        folder = self.site / "js"
        folder.mkdir()
        module = folder / "player.js"
        marker = b"startPositionTicks:s,playbackMode:d,_forceDirectStream:o"
        landing = b"this._pendingStartPositionTicks=null,VP.info(e),"
        resume = b"unpause(){if(this.isSeeking&&!this.queuesPostSeekPlay)"
        for data in (b"", marker, landing, marker + landing, marker * 2 + landing + resume,
                     marker + landing * 2 + resume, marker + landing + resume * 2):
            module.write_bytes(data)
            with self.assertRaises(ValueError):
                keep_audio_pause(self.site)
            self.assertEqual(module.read_bytes(), data)
        module.write_bytes(resume + b"return;play()}before{" + marker + b"}middle;" + landing + b"after()")
        keep_audio_pause(self.site)
        body = module.read_bytes()
        self.assertIn(b"before{" + marker + b",autoPlay:!this.isPaused()}middle;", body)
        self.assertTrue(body.endswith(b"return this._handleBackendEvent({type:GP.PAUSE});after()"))

    def test_play_after_an_audio_change_allows_a_later_quality_change_to_play(self):
        folder = self.site / "js"
        folder.mkdir()
        module = folder / "player.js"
        module.write_bytes(b"""
        class Movie {
            audio() {
                let s=30, d='auto', o=false;
                this._currentPlayOptions={startPositionTicks:s,playbackMode:d,_forceDirectStream:o};
            }
            isPaused(){return this._isPaused}
            unpause(){if(this.isSeeking&&!this.queuesPostSeekPlay)return;this._isPaused=false}
            land(e){this._pendingStartPositionTicks=null,VP.info(e),this._isPaused=false}
            _handleBackendEvent(e){this.event=e.type}
            quality(){return {...this._currentPlayOptions}.autoPlay}
        }
        """)
        keep_audio_pause(self.site)
        script = module.read_bytes() + b"""
        const assert = require('node:assert/strict'), VP = {info(){}}, GP = {PAUSE:'pause'};
        for (const duringSeek of [false, true]) {
            const film = new Movie();
            film._isPaused = true;
            film.audio();
            film.land();
            assert.equal(film.event, 'pause');
            assert.equal(film.quality(), false);
            film.isSeeking = duringSeek;
            film.unpause();
            assert.equal(film.quality(), true);
        }
        """
        subprocess.run(["node", "-"], input=script, check=True)

    def test_paused_text_only_updates_after_a_recognized_delivery(self):
        folder = self.site / "js"
        folder.mkdir()
        module = folder / "player.js"
        attach = b"this._chapters=[],this._backend=null,this._initBackend()"
        ready = b"this._secondaryActiveIndex=-1),"
        for data in (attach, ready, attach * 2 + ready, attach + ready * 2):
            module.write_bytes(data)
            with self.assertRaises(ValueError):
                refresh_paused_text(self.site)
            self.assertEqual(module.read_bytes(), data)
        module.write_bytes(b"(" + ready + b"log();prepare();" + attach)
        refresh_paused_text(self.site)
        body = module.read_bytes()
        self.assertIn(ready + b"this.lumoTextReady?.(t),log();prepare();", body)
        self.assertIn(b"if(!this.isSeeking&&this.isPaused())", body)
        self.assertTrue(body.endswith(b"_tickCues(this.getCurrentPositionTicks()/1e7,t)}," + attach))

    def test_a_service_needs_a_plain_https_address_and_keeps_nothing(self):
        with TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "index.html").write_text("Not there")
            good = "https://tv.example.test/live"
            header = package(root, "tele", "Tele", True, opens=good).split(b"\n", 1)[0]
            self.assertEqual(json.loads(header)["opens"], good)
            self.assertNotIn("opens", json.loads(package(root, "tele", "Tele", True).split(b"\n", 1)[0]))
            for bad in ("http://tv.example.test/", "https://tv.example.test", "https://localhost/",
                        "https://TV.example.test/", "https://tv.example.test:443/", "https://192.168.1.1/",
                        "https://a@b.test/", "https://b.test/?a", "https://b.test/#a", good + "\n",
                        "https://b.test/" + "a" * 190):
                with self.subTest(bad), self.assertRaises(ValueError):
                    package(root, "tele", "Tele", True, opens=bad)
            for more in (dict(online=False), dict(online=True, remember=good)):
                with self.subTest(more), self.assertRaises(ValueError):
                    package(root, "litefin", "Tele", opens=good, **more)

    def test_a_package_for_everybody_has_its_license_and_no_closed_files(self):
        fonts = self.site / "assets/fonts"
        fonts.mkdir(parents=True)
        (self.site / "js").mkdir()
        for name in ("js/subtitles-octopus-worker.js", "js/player.js", "assets/fonts/Closed.woff2",
                     "assets/fonts/Open.woff2", "assets/fonts/Open-OFL.txt", "index.html"):
            (self.site / name).write_text("x")
        trial = TRIALS["litefin"]
        for_everybody(self.site, "litefin", trial)
        header = package(self.site, "litefin", "Litefin", True, license=trial.license, source=trial.home)
        about = json.loads(header.split(b"\n", 1)[0])
        self.assertEqual((about["license"], about["source"]), ("MPL-2.0", trial.home))
        self.assertEqual({name for name, *_ in about["files"]}, {
            "index.html", "js/player.js", "assets/fonts/Open.woff2", "assets/fonts/Open-OFL.txt",
            "licenses/README.txt",
            *(f"licenses/LICENSE-{name}.txt" for name in ("MPL-2.0", "Apache-2.0", "MIT"))})
        for bad in (dict(license="MPL/2"), dict(source="http://git.example.test/a")):
            with self.subTest(bad), self.assertRaises(ValueError):
                package(self.site, "litefin", "Litefin", True, **bad)
        with self.assertRaises(ValueError):
            build("litefin", server="https://home.example.test", public=True)

    def test_read_web_files_only(self):
        self.read("js/main.js")
        self.assertEqual((self.site / "js/main.js").read_bytes(), b"page")
        self.assertEqual(list(self.site.iterdir()), [self.site / "js"])
        with self.assertRaises(FileExistsError):
            self.read("js/main.js")

    def test_list_never_fetches_or_writes(self):
        result = StringIO()
        with patch("trials.subprocess.run") as command, redirect_stdout(result):
            trials_main(["--list"])
            command.assert_not_called()
        self.assertEqual(list(self.site.iterdir()), [])
        listing = result.getvalue()
        self.assertIn("network access", listing)
        self.assertIn("films need an engine", listing)
        self.assertIn("--remember", listing)
        for app_id, trial in TRIALS.items():
            for field in [app_id, trial.version, trial.title, trial.url,
                          f"{trial.package_bytes:,}", trial.tested]:
                self.assertIn(field, listing)

    def test_list_is_separate_from_network_consent(self):
        output = str(self.site / "unused")
        for args in [["--list", "litefin"], ["--list", "--archive", output],
                     ["--list", "--server-file", output],
                     ["--list", "--online", "litefin", output], ["litefin", output],
                     ["--online"], ["--online", "litefin"]]:
            with self.subTest(args=args), patch("trials.build") as make, redirect_stderr(StringIO()):
                with self.assertRaises(SystemExit) as stopped:
                    trials_main(args)
                self.assertEqual(stopped.exception.code, 2)
                make.assert_not_called()
                self.assertFalse(Path(output).exists())

    def test_only_the_server_is_preselected(self):
        address = "https://media.example.test:8443/photos"
        self.assertEqual(server_url(address + "/\n"), address)
        page = b"<html><head><script src='app.js'></script></head></html>"
        for name, key in [("immich-lite", "immichlite.server"), ("litefin", "litefin:serverUrl")]:
            self.assertEqual(TRIALS[name].server_key, key)
            html = preset(page, key, address).decode()
            self.assertIn(f'localStorage.setItem("{key}","{address}")', html)
            self.assertIn(f'if(!localStorage.getItem("{key}"))', html)
            self.assertLess(html.index("localStorage"), html.index("app.js"))
            self.assertEqual(html.count("setItem("), 1)
            self.assertEqual("/api/server/ping" in html, name == "immich-lite")
            if name == "immich-lite":
                self.assertIn("credentials:'omit'", html)
                self.assertIn("redirect:'error'", html)
                self.assertNotIn("/api/auth/login", html)
        for broken in (b"", b"<head><head>"):
            with self.assertRaises(ValueError):
                preset(broken, "test", address)

    def test_presets_reject_login_data_and_script_content(self):
        for value in ("http://example.test", "https://user:pw@example.test", "https://a?key=x",
                      "https://a#key", "https://a:0", "https://a:65536", "https://a/../b",
                      "https://bad..name", "https://a/u%40b", "https://a/</script>",
                      "https://a\\b", "https://a\nhttps://b", "https://a\t", "https://a/-'"):
            with self.subTest(value=value), self.assertRaises(ValueError):
                server_url(value)
        info = self.site / "server"
        info.write_text("https://server.example.test/?key=private")
        with patch("trials.build") as make, redirect_stderr(StringIO()) as err:
            with self.assertRaises(SystemExit):
                trials_main(["--online", "--server-file", str(info), "litefin",
                             str(self.site / "output")])
            make.assert_not_called()
            self.assertNotIn("private", err.getvalue())

    def test_immich_expiry_handler_needs_the_reviewed_client(self):
        client = b'<script src="js/immich.js"></script>'
        for page in [b"<head></head>", client + client]:
            with self.assertRaisesRegex(ValueError, "Immich Lite account"):
                observe_login(page, "immich-lite")
        self.assertNotIn(b"Immich.Client", observe_login(b"<head></head>", "litefin"))

    def test_private_package_requires_a_verified_original(self):
        trial = TRIALS["immich-lite"]
        ipk = self.site.parent / "fixture.ipk"
        ipk.write_bytes(b"local fixture")
        archive = BytesIO()
        with tarfile.open(fileobj=archive, mode="w:gz") as out:
            entry = b'<head></head><script src="js/immich.js"></script>'
            for path, data in [("index.html", entry), ("app.js", b"run()")]:
                (self.site / path).write_bytes(data)
                member = tarfile.TarInfo(f"usr/palm/applications/{trial.root}/{path}")
                member.size = len(data)
                out.addfile(member, BytesIO(data))
        plain = package(self.site, "immich-lite", trial.title, online=True)
        fixture = replace(trial, package_bytes=len(plain), source=digest(ipk.read_bytes()),
                          result=digest(plain))
        address = "https://photos.example.test/tv"
        with patch("trials.subprocess.run") as extract, patch.dict(TRIALS):
            extract.return_value.stdout = archive.getvalue()
            TRIALS["immich-lite"] = fixture
            self.assertEqual(build("immich-lite", ipk), plain)
            private = build("immich-lite", ipk, address)
            saved = build("immich-lite", ipk, address, remember=True)
            on_tv = build("immich-lite", ipk, address, tv=True, remember=True)
            self.assertIn(b"lumo-cover", on_tv)
            self.assertNotIn(b"lumoRowOffset", on_tv)
            self.assertNotIn(b"lumo-cover", saved)
            self.assertIn(b"lumo-login-update", on_tv)
            self.assertEqual(json.loads(saved.split(b"\n", 1)[0])["remember"], address)
            self.assertIn(b"lumo-login-update", saved)
            self.assertIn(b"Immich.Client.prototype", saved)
            self.assertLess(saved.index(b"js/immich.js"), saved.index(b"Immich.Client.prototype"))
            self.assertNotIn(b"Immich.Client.prototype", private)
            self.assertNotIn(b"lumo-login-update", private)
            with self.assertRaises(ValueError):
                build("immich-lite", ipk, remember=True)
            self.assertEqual(private, build("immich-lite", ipk, address))
            before, after = [json.loads(p.split(b"\n", 1)[0]) for p in (plain, private)]
            self.assertTrue(after["online"])
            self.assertEqual([a[0] for a, b in zip(before["files"], after["files"], strict=True)
                              if a != b], ["index.html"])
            self.assertIn(address.encode(), private)
            self.assertNotIn(address.encode(), plain)
            TRIALS["immich-lite"] = replace(fixture, result=digest(private))
            with self.assertRaisesRegex(ValueError, "differs from the tested trial"):
                build("immich-lite", ipk, address)
            ipk.write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "unexpected publisher"):
                build("immich-lite", ipk, address)

    def test_reject_other_inputs_and_links(self):
        for name, kind in [("../bad", tarfile.REGTYPE), ("/absolute", tarfile.REGTYPE),
                           ("link", tarfile.SYMTYPE), ("alias", tarfile.LNKTYPE)]:
            with self.assertRaises(ValueError):
                self.read(name, kind)
        self.assertEqual(list(self.site.iterdir()), [])
        old = self.site / "existing.ipk"
        publish(old, b"unreviewed")
        self.assertEqual(old.stat().st_mode & 0o777, 0o600)
        with self.assertRaisesRegex(ValueError, "publisher archive"):
            build("litefin", old)
        with self.assertRaises(FileExistsError):
            publish(old, b"replacement")
        self.assertEqual(old.read_bytes(), b"unreviewed")


class ReceiverBaseline(unittest.TestCase):
    def setUp(self):
        sandbox = TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        self.root = Path(sandbox.name).resolve()
        for name, content in (("base/src/lib.rs", "mod media;"),
                              ("line/src/lib.rs", "pub mod cast;"),
                              ("base/src/main.rs", "worker::report_media_delay(now);")):
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content)
        self.sources = ("cast/src", "line/src/cast")
        for name in self.sources:
            (self.root / name).mkdir(parents=True)
        self.pins = {}
        for version in (b"a", b"b"):
            self.write_sources(version, version)
            products = (version + b"launcher", version + b"library", b"notice")
            self.archive(version.decode(), products)
            self.pins[tuple(map(digest, products))] = tuple(
                baseline.fingerprint(self.root, (name,)) for name in self.sources)
        self.enterContext(patch.object(baseline, "RECEIVERS", self.pins))
        self.enterContext(patch.object(baseline, "SOURCES", tuple((s,) for s in self.sources)))

    def write_sources(self, cast, line):
        for name, data in zip(self.sources, (cast, line)):
            (self.root / name / "media.rs").write_bytes(data)

    def archive(self, name, contents):
        path = self.root / name
        with tarfile.open(path, "w") as out:
            for file, data in reversed(list(zip(baseline.PRODUCTS, contents))):
                member = tarfile.TarInfo(file)
                member.mode = 0o755 if file == baseline.LAUNCHER else 0o644
                member.size = len(data)
                out.addfile(member, BytesIO(data))
        return path

    def test_receiver_requires_a_bounded_regular_file(self):
        alias = self.root / "alias"
        alias.symlink_to(self.root / "a")
        with self.assertRaisesRegex(ValueError, "linked"):
            baseline.receiver(alias)
        alias.unlink()
        os.mkfifo(alias)
        with self.assertRaisesRegex(ValueError, "invalid"):
            baseline.receiver(alias)
        alias.unlink()
        with alias.open("wb") as stream:
            stream.truncate(baseline.release.MAX_RELEASE + 1)
        with self.assertRaisesRegex(ValueError, "invalid"):
            baseline.receiver(alias)

    def test_each_receiver_requires_its_own_sources_and_identical_output(self):
        for name, other in (("a", "b"), ("b", "a")):
            saved, changed = self.root / name, self.root / other
            self.write_sources(name.encode(), name.encode())
            baseline.check(self.root, saved, saved)
            with self.assertRaisesRegex(SystemExit, "changed the saved Cast"):
                baseline.check(self.root, saved, changed)
            with self.assertRaisesRegex(SystemExit, "matching software receiver"):
                baseline.check(self.root, changed)
            self.write_sources(name.encode(), other.encode())
            with self.assertRaisesRegex(SystemExit, "matching software receiver"):
                baseline.check(self.root, saved)

    def test_launcher_only_change_requires_its_own_cast_sources(self):
        self.write_sources(b"c", b"b")
        products = (b"clauncher", b"blibrary", b"notice")
        current = self.archive("c", products)
        previous = self.root / "b"
        self.pins[tuple(map(digest, products))] = tuple(
            baseline.fingerprint(self.root, (name,)) for name in self.sources)
        baseline.check(self.root, current, current)
        with self.assertRaisesRegex(SystemExit, "changed the saved Cast"):
            baseline.check(self.root, current, previous)
        with self.assertRaisesRegex(SystemExit, "matching software receiver"):
            baseline.check(self.root, previous)
        self.write_sources(b"b", b"b")
        baseline.check(self.root, previous, previous)
        with self.assertRaisesRegex(SystemExit, "matching software receiver"):
            baseline.check(self.root, current)

    def test_reject_incomplete_or_mixed_products_before_checking_sources(self):
        for parts in ((b"alauncher",), (b"blauncher",), (b"alauncher", b"blibrary", b"notice"),
                      (b"blauncher", b"alibrary", b"notice"), (b"blauncher", b"blibrary", b"other")):
            with self.subTest(parts=parts), self.assertRaisesRegex(SystemExit, "Incomplete"):
                baseline.receiver(self.archive("mixed.tar", parts))


class Refresh(unittest.TestCase):
    def test_window_refresh_checks_the_kept_driver_and_only_replaces_renderer(self):
        from gpu import refresh
        with TemporaryDirectory() as root:
            old, gpu, new = [Path(root) / name for name in ("old", "gpu", "new")]
            old.mkdir()
            gpu.mkdir()
            members = {FILMS: b"same", "gpu/boot": b"boot", "gpu/libMali.so": b"owner",
                       "gpu/liblumo_window.so": b"adapter", "gpu/renderer": b"old",
                       "launch": b"kept"}
            data = b"".join(members.values())
            rows = [[k, len(v), k in ("gpu/boot", "gpu/renderer", "launch"), digest(v)]
                    for k, v in members.items()]
            index = dict(format=1, engine="2.54.6", viewer=3, sha256=digest(data), files=rows)
            (old / "engine.json").write_text(json.dumps(index))
            (old / "engine.bin").write_bytes(data)
            (gpu / "renderer").write_bytes(b"updated")
            (gpu / "libMali.so").write_bytes(b"different")
            with patch.object(refresh.verify, "check"):
                with self.assertRaisesRegex(ValueError, "different graphics driver"):
                    refresh.stage(old, gpu, new, Path(root))
            self.assertFalse(new.exists())
            (gpu / "libMali.so").write_bytes(b"owner")
            with patch.object(refresh.verify, "check", side_effect=[None, ValueError("adapter")]):
                with self.assertRaisesRegex(ValueError, "adapter"):
                    refresh.stage(old, gpu, new, Path(root))
            self.assertFalse(new.exists())

            def verify(mode, folder, lib):
                self.assertEqual((mode, lib), ("window", Path(root)))
                if folder != gpu:
                    self.assertEqual((folder / "liblumo_window.so").read_bytes(), b"adapter")
                    self.assertEqual((folder / "renderer").read_bytes(), b"updated")

            with patch.object(refresh.verify, "check", side_effect=verify) as checks:
                refresh.stage(old, gpu, new, Path(root))
                self.assertEqual(checks.call_count, 2)
                with self.assertRaisesRegex(ValueError, "new engine folder"):
                    refresh.stage(old, gpu, new, Path(root))
            self.assertEqual((old / "engine.bin").read_bytes(), data)
            before, after, _ = refresh.upgrade_pair(old, new)
            delta = BytesIO()
            with (new / "engine.bin").open("rb") as payload:
                self.assertEqual(changed_files(before, after, payload, delta), "4")
            self.assertEqual(delta.read(), b"updated")

    def test_only_changed_ranges_in_release_order(self):
        def receipt(parts):
            return {"sha256": digest(b"".join(parts)),
                    "files": [[str(n), len(v), True, digest(v)] for n, v in enumerate(parts)]}

        previous = receipt([b"a", b"b", b"c", b"d"])
        current = receipt([b"a", b"XY", b"c", b"Z"])
        delta = BytesIO()
        indexes = changed_files(previous, current, BytesIO(b"aXYcZ"), delta)
        self.assertEqual((indexes, delta.read()), ("1,3", b"XYZ"))
        for data in (b"aXYc", b"aXYcZZ", b"aQYcZ"):
            with self.assertRaises(ValueError):
                changed_files(previous, current, BytesIO(data), BytesIO())
        extra = BytesIO()
        indexes = changed_files(receipt([b"a"]), current, BytesIO(b"aXYcZ"), extra)
        self.assertEqual((indexes, extra.read()), ("1,2,3", b"XYcZ"))
        for before in (current, receipt([b"a"] * 5), dict(previous, sha256="bad")):
            with self.assertRaises(ValueError):
                changed_files(before, current, BytesIO(b"aXYcZ"), BytesIO())


class EngineUpgrade(unittest.TestCase):
    """From the engine for the processor alone to the first one with a graphics renderer."""
    viewers = None, 3
    growing = {"upgrade": 5, "undo": 18}

    def parts(self):
        """The files of both engines."""
        same, webkit = ("launch", b"same", True), LIB + "libWPEWebKit-2.0.so.1"
        return ([same, (webkit, b"cpu", False)] + [(name, name.encode(), False) for name in sorted(RETIRED)],
                [same, (webkit, b"neon", False)] + [
                    ("gpu/" + name, name.encode(), not name.endswith(".so"))
                    for name in ("boot", "libMali.so", "liblumo_window.so", "renderer")])

    def setUp(self):
        sandbox = TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        self.system = Path(sandbox.name)
        self.cpu, self.gpu = self.system / "old", self.system / "new"
        self.apps = [{"id": "litefin", "enabled": False, "saved_login": True}]
        self.pair = []
        self.deltas = {}
        parts = self.parts()
        for folder, viewer, files, others in zip((self.cpu, self.gpu), self.viewers, parts, parts[::-1]):
            folder.mkdir()
            body = b"".join(data for _, data, _ in files)
            self.pair.append(digest(body))
            self.deltas[digest(body)] = b"".join(part[1] for part in files if part not in others)
            manifest = {"format": 1, "engine": "2.54.6", "sha256": digest(body),
                        "files": [[name, len(data), run, digest(data)] for name, data, run in files]}
            if viewer:
                manifest["viewer"] = viewer
            (folder / "engine.json").write_text(json.dumps(manifest))
            (folder / "engine.bin").write_bytes(body)
        self.release = kit(self.system, self.gpu, self.cpu)

    def transfer(self, direction="upgrade", check_only=False, *, complete=False, pending=False,
                 free=1 << 30, mismatch=None):
        import subprocess
        before, after = self.pair if direction == "upgrade" else self.pair[::-1]
        delta = b"" if complete else self.deltas[after]
        retry = 0 if pending or complete else (1 << 20) + self.growing[direction] * 4096
        if mismatch == "reserve":
            retry -= 1
        pair = before + " " + after
        self.commands = []

        def mock_ssh(argv, **kwargs):
            cmd = argv[-1].removeprefix("/system/bin/")
            self.commands.append(cmd)
            if cmd == "lumo-start status":
                reply = f"only system yes\nkept yes\nversion {self.release}\nanother version waits no"
            elif cmd == "lumo-web status":
                reply = json.dumps({"payload_sha256": self.pair[1], "apps": self.apps})
            elif cmd == "lumo-web upgrade-check " + pair:
                reply = json.dumps({"from": before, "to": after if mismatch != "pair" else before,
                                    "state": "disabled", "complete": complete, "bytes": len(delta),
                                    "pending": pending, "retry_reserve": retry,
                                    "available": free, "reclaimable": 0,
                                    "required": 0 if complete else len(delta) + (32 << 20) + retry})
            elif cmd == "lumo-web upgrade " + pair:
                if mismatch == "cut":
                    self.assertEqual(kwargs["stdin"].read(1), delta[:1])
                    raise subprocess.CalledProcessError(1, argv)
                self.assertEqual(kwargs["stdin"].read(), delta)
                reply = json.dumps({"payload_sha256": after, "state": "disabled", "webkit": "test",
                                    "apps": self.apps if mismatch != "apps" else []})
            else:
                self.assertEqual(cmd, "lumo-web verify-upgrade " + pair)
                reply = "verified " + (after if mismatch != "readback" else before)
            return subprocess.CompletedProcess(argv, 0, reply.encode())

        with patch("install.subprocess.run", side_effect=mock_ssh), redirect_stdout(StringIO()) as out:
            send("root@tv.invalid", self.system, previous=self.cpu, runtime=self.gpu,
                 direction=direction, check_only=check_only)
            return out.getvalue()

    def test_verify_headroom_and_send_only_compiled_changes_in_either_direction(self):
        for direction in ("upgrade", "undo"):
            plan = json.loads(self.transfer(direction, True))
            self.assertEqual(plan["required"], plan["bytes"] + (32 << 20) + plan["retry_reserve"])
            self.assertEqual(len(self.commands), 3)
            replay = plan["bytes"] + (32 << 20)
            self.transfer(direction, pending=True, free=replay)
            with self.assertRaisesRegex(ValueError, "insufficient space"):
                self.transfer(direction, pending=True, free=replay - 1)
            with self.assertRaisesRegex(ValueError, "unexpected upgrade"):
                self.transfer(direction, pending=True, complete=True)
            for done in (False, True):
                self.transfer(direction, complete=done)
                self.assertEqual(len(self.commands), 5)
            for dry_run in (True, False):
                with self.assertRaisesRegex(ValueError, "insufficient space"):
                    self.transfer(direction, dry_run, free=plan["required"] - 1)
                self.assertEqual(len(self.commands), 3)

    def test_withdrawn_active_kit_can_only_send_its_verified_inverse(self):
        for current in self.system, self.gpu:
            marker = current / "SUPERSEDED"
            marker.touch()
            self.transfer("undo")
            with self.assertRaises(ValueError):
                self.transfer("upgrade")
            self.assertFalse(self.commands)
            marker.unlink()

        for target in self.system / "rollback", self.cpu:
            marker = target / "SUPERSEDED"
            marker.touch()
            with self.assertRaises(ValueError):
                self.transfer("undo")
            self.assertFalse(self.commands)
            marker.unlink()

        (self.system / "SUPERSEDED").touch()
        with patch.object(baseline.release, "WITHDRAWN", {self.release}):
            self.transfer("undo", check_only=True)
        for item in ("release.tar", "engine.bin", "rollback/components.json", "old/engine.json"):
            path = self.system / item
            data = path.read_bytes()
            path.write_bytes(data + b"x")
            with self.assertRaises(ValueError):
                self.transfer("undo")
            self.assertFalse(self.commands)
            path.write_bytes(data)

    def test_wrong_pair_inventory_and_readback_fail_closed(self):
        for reason, count in (("pair", 3), ("reserve", 3), ("apps", 4), ("readback", 5)):
            with self.assertRaises(ValueError):
                self.transfer(mismatch=reason)
            self.assertEqual(len(self.commands), count)

    def test_reject_engine_links_corruption_and_unexpected_paths_offline(self):
        def reject():
            with patch("install.subprocess.run", side_effect=AssertionError("unexpected SSH")):
                with self.assertRaises(ValueError):
                    send("root@tv.invalid", self.system, previous=self.cpu, runtime=self.gpu,
                         direction="upgrade")

        for folder in (self.cpu, self.gpu):
            marker = folder / "SUPERSEDED"
            marker.touch()
            reject()
            marker.unlink()
            path = folder / "engine.bin"
            body = path.read_bytes()
            # Detect even changed bytes that would be skipped in a delta.
            path.write_bytes(b"X" + body[1:])
            reject()
            path.write_bytes(body)
            copy = path.rename(folder / "original")
            path.symlink_to(copy)
            reject()
            path.unlink()
            copy.rename(path)
            manifest = folder / "engine.json"
            original = manifest.read_bytes()
            for name in ("../escape", "launch", LIB + "libOther.so.1"):
                changed = json.loads(original)
                changed["files"][-1][0] = name
                manifest.write_text(json.dumps(changed))
                reject()
            manifest.write_bytes(b'{"format":1,' + original[1:])
            reject()
            manifest.write_bytes(original)


class FilmsUpgrade(EngineUpgrade):
    """From an engine without films to one with them."""
    viewers = 3, 3
    growing = {"upgrade": 3, "undo": 0}

    def parts(self):
        same = [("launch", b"same", True), ("gpu/boot", b"boot", True)]
        webkit = LIB + "libWPEWebKit-2.0.so.1"
        return (same + [(webkit, b"silent engine", False)],
                same + [(webkit, b"engine with films", False),
                 (LIB + "libavcodec.so.63", b"sound", False), (FILMS, b"pictures", False)])

    def test_only_libraries_may_come_with_the_films(self):
        manifest = self.gpu / "engine.json"
        original = manifest.read_bytes()
        for at, field, value in ((-2, 0, "foreground/other"), (-2, 2, True), (-1, 0, LIB + "other.so")):
            changed = json.loads(original)
            changed["files"][at][field] = value
            manifest.write_text(json.dumps(changed))
            with self.assertRaisesRegex(ValueError, "upgrade layout"):
                self.transfer()
            self.assertEqual(self.commands, [])


class FontUpgrade(EngineUpgrade):
    """The extra face and ARM cache have 84 and 3 blocks of retry headroom."""
    viewers = 3, 3
    growing = {"upgrade": 87, "undo": 0}

    def parts(self):
        same = [("launch", b"same", True), ("gpu/boot", b"boot", True), (FILMS, b"film", False),
                (FONTS + "DejaVuSans.ttf", b"regular", False),
                (FONTS + "DejaVuSans-Bold.ttf", b"bold", False)]
        return same, same + [(MONO, b"m" * 343140, False), (FONT_CACHE, b"c" * 8208, False)]

    def test_reject_other_cache_architectures_and_incomplete_pairs_before_transfer(self):
        manifest = self.gpu / "engine.json"
        original = manifest.read_bytes()
        for at, field, value in ((-2, 0, LIB + "other"), (-2, 2, True), (-1, 2, True),
                                 (-1, 0, FONT_CACHE.replace("le32", "le64"))):
            changed = json.loads(original)
            changed["files"][at][field] = value
            manifest.write_text(json.dumps(changed))
            with self.assertRaisesRegex(ValueError, "font"):
                self.transfer()
            self.assertEqual(self.commands, [])


class RepairedFilms(EngineUpgrade):
    """From an engine with films to a repaired one with the same files."""
    viewers = 3, 3
    growing = {"upgrade": 1, "undo": 1}

    def parts(self):
        same = [("launch", b"same", True), ("gpu/boot", b"boot", True)]
        return tuple(same + [(LIB + "libWPEWebKit-2.0.so.1", webkit, False), (FILMS, sink, False)]
                     for webkit, sink in ((b"longer than before", b"first"), (b"repaired", b"second")))

    def test_return_from_a_later_app_release_uses_the_original_fallback(self):
        import subprocess
        # Neither system release is the Web upgrade's adjacent partner.
        root = self.system
        fixed = root / "fixed"
        fixed.mkdir()
        target = kit(fixed, self.cpu)
        installed = root / "release.tar"
        fallback = fixed / "release.tar"
        current = installed.read_bytes()
        original = fallback.read_bytes()
        self.assertNotEqual(original, (root / "rollback/release.tar").read_bytes())
        with self.assertRaisesRegex(ValueError, "Web release"):
            baseline.release.stage_update(root / "wrong", fallback, installed)
        ready = root / "return"
        (root / "engine.bin").unlink()
        (root / "SUPERSEDED").touch()
        with patch.dict(os.environ, XDG_DATA_HOME=str(root / "local")):
            self.assertEqual(baseline.stage_return(installed, fallback, ready, releases=root), target)
        back = ready / "rollback"
        before, after = baseline.release.paired(back / "release.txt", back / "release.tar")
        self.assertEqual((before["version"], after["version"]), (self.release, target))
        self.assertEqual((back / "release.tar").read_bytes(), original)
        self.assertEqual((ready / "release.tar").read_bytes(), current)
        self.assertEqual((installed.read_bytes(), fallback.read_bytes()), (current, original))
        with self.assertRaisesRegex(ValueError, "withdrawn"):
            baseline.release.prepared(ready / "release.txt", ready / "release.tar")
        self.system, self.gpu, self.cpu = ready, ready, back
        self.transfer("undo", check_only=True)
        self.assertEqual(len(self.commands), 3)
        with self.assertRaises(subprocess.CalledProcessError):
            self.transfer("undo", mismatch="cut")
        self.transfer("undo", pending=True)
        self.assertTrue(self.commands[-1].startswith("lumo-web verify-upgrade "))
        self.transfer("undo", complete=True)
        result = subprocess.check_output(
            [sys.executable, "-BI", baseline.release.__file__, back / "release.tar",
             "--plan-update", back / "release.txt"], text=True)
        self.assertEqual(result.split(), [self.release, target, digest(original), "keep"])

    def test_return_rejects_an_unapproved_or_incomplete_engine_before_delivery(self):
        ready = self.system / "return"
        installed = self.system / "release.tar"
        fixed = self.system / "rollback"
        fallback = fixed / "release.tar"
        def stage():
            baseline.stage_return(installed, fallback, ready, releases=self.system / "missing")
        with patch("install.subprocess.run") as network:
            for path in (self.system / "engine.bin", fixed / "engine.bin"):
                saved = path.read_bytes()
                path.write_bytes(saved + b"x")
                with self.assertRaises(ValueError):
                    stage()
                self.assertFalse(ready.exists())
                path.write_bytes(saved)
            (fixed / "SUPERSEDED").touch()
            with self.assertRaisesRegex(ValueError, "withdrawn"):
                stage()
            (fixed / "SUPERSEDED").unlink()
            with patch("baseline.copy_engine", side_effect=OSError("full disk")):
                with self.assertRaises(OSError):
                    stage()
            self.assertFalse(ready.exists())
            self.assertFalse(list(self.system.glob(".lumo-return-*")))
            ready.mkdir()
            with self.assertRaises(ValueError):
                stage()
            network.assert_not_called()


class OwnerTransfer(unittest.TestCase):
    def setUp(self):
        sandbox = TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        self.system = Path(sandbox.name)
        self.runtime = self.system / "runtime"
        self.runtime.mkdir()
        self.payload = digest(b"engine")
        (self.runtime / "engine.json").write_text(json.dumps({"sha256": self.payload}))
        self.package = self.system / "app.lwa"
        self.package.write_bytes(b"test")
        self.calls = []
        self.installed = []
        self.release = kit(self.system, self.runtime)

    def run_ssh(self, argv, **kwargs):
        import subprocess

        cmd = argv[-1].removeprefix("/system/bin/lumo-web ")
        self.calls.append(cmd)
        if cmd == "/system/bin/lumo-start status":
            reply = f"only system yes\nkept yes\nversion {self.release}\nanother version waits no"
        elif cmd == "verify":
            reply = "verified " + self.payload
        else:
            apps = []
            if cmd != "status":
                self.assertEqual(cmd, "add " + digest(b"test"))
                self.assertEqual(kwargs["stdin"].read(), b"test")
                apps = self.installed
            reply = json.dumps({"state": "enabled", "webkit": "test",
                                "payload_sha256": self.payload, "apps": apps})
        return subprocess.CompletedProcess(argv, 0, reply.encode())

    def transfer(self):
        with patch("install.subprocess.run", side_effect=self.run_ssh), patch("builtins.print"):
            send("root@tv.invalid", self.system, self.package, digest(b"test"),
                 runtime=self.runtime)

    def test_replacing_one_app_keeps_the_other_app_and_accepts_an_interrupted_transfer(self):
        import subprocess

        (self.runtime / "engine.json").write_text(json.dumps({"sha256": self.payload, "viewer": 3}))
        self.release = kit(self.system, self.runtime)
        old = digest(b"trial")
        data = b'{"format":1,"id":"litefin","online":true}\nasset'
        self.package.write_bytes(data)
        target = digest(data)
        app = dict(id="litefin", title="Litefin", online=True, enabled=False, saved_login=False)
        other = dict(id="immich-lite", title="Immich Lite", online=True, enabled=True)

        def ssh(argv, **options):
            command = argv[-1].removeprefix("/system/bin/lumo-web ")
            if command in ("/system/bin/lumo-start status", "verify"):
                return self.run_ssh(argv, **options)
            items = [other] if interrupted else [other, app]
            if command != "status":
                self.assertEqual(command, f"update-app litefin {old} {target}")
                self.assertEqual(options["stdin"].read(), data)
                items = [dict(other, enabled=not wrong), app]
            reply = dict(state=state, webkit="test", payload_sha256=self.payload, apps=items)
            return subprocess.CompletedProcess(argv, 0, json.dumps(reply).encode())

        def update():
            send("root@tv.invalid", self.system, self.package, target, runtime=self.runtime,
                 replace_app=old)

        with patch("install.subprocess.run", side_effect=ssh), patch("builtins.print"):
            for state, interrupted in [("enabled", False), ("disabled", False), ("enabled", True)]:
                wrong = False
                update()
                wrong = True
                with self.assertRaisesRegex(ValueError, "unexpected app change"):
                    update()

    def test_reject_unreviewed_app_updates_before_contacting_owner(self):
        data = b'{"format":1,"id":"litefin","online":true}\nasset'
        self.package.write_bytes(data)
        with patch("install.subprocess.run", side_effect=AssertionError("unexpected SSH")):
            for old, new in [(digest(data), digest(data)), ("bad", digest(data)),
                             (digest(b"old"), digest(b"bad")), (digest(b"old"), digest(data))]:
                with self.assertRaises(ValueError):
                    send("root@tv.invalid", self.system, self.package, new,
                         runtime=self.runtime, replace_app=old)
            (self.runtime / "engine.json").write_text(json.dumps({"sha256": self.payload, "viewer": 3}))
            for trial in [data.replace(b"litefin", b"other"), data.replace(b"true", b"false")]:
                self.package.write_bytes(trial)
                with self.assertRaisesRegex(ValueError, "unexpected TV app"):
                    send("root@tv.invalid", self.system, self.package, digest(trial),
                         runtime=self.runtime, replace_app=digest(b"old"))

    def rejects_before_ssh(self, **options):
        with patch("install.subprocess.run", side_effect=AssertionError("unexpected SSH")) as ssh:
            with self.assertRaisesRegex(ValueError, "superseded package"):
                send("root@tv.invalid", self.system, **options)
            ssh.assert_not_called()

    def test_withdrawn_support_runtime_and_refresh_sources_stop_locally(self):
        previous = self.system / "previous"
        previous.mkdir()
        for folder in (self.system, self.runtime, previous):
            with self.subTest(folder=folder.name):
                marker = folder / "SUPERSEDED"
                marker.touch()
                self.rejects_before_ssh(runtime=self.runtime, previous=previous)
                if folder != previous:
                    self.rejects_before_ssh(runtime=self.runtime)
                    self.rejects_before_ssh(runtime=self.runtime, app=self.package)
                marker.unlink()

    def test_links_and_nested_app_packages_honor_the_kit_marker(self):
        retired = self.system / "retired"
        apps = retired / "apps"
        apps.mkdir(parents=True)
        (retired / "SUPERSEDED").touch()
        package = apps / "demo.lwa"
        package.write_bytes(b"test")
        alias = self.system / "demo.lwa"
        alias.symlink_to(package)
        for path in (package, alias):
            self.rejects_before_ssh(runtime=self.runtime, app=path, expected=digest(b"test"))
        package.unlink()
        apps.rmdir()
        apps.symlink_to(self.system)
        self.rejects_before_ssh(runtime=self.runtime, app=apps / "app.lwa")
        target = retired / "release.tar"
        archive = self.system / "release.tar"
        archive.rename(target)
        archive.symlink_to(target)
        self.rejects_before_ssh()

    def test_a_retired_file_cannot_be_linked_into_an_unmarked_refresh_folder(self):
        retired = self.system / "retired"
        retired.mkdir()
        (retired / "SUPERSEDED").symlink_to("missing")
        previous = self.system / "previous"
        previous.mkdir()
        for folder in (self.runtime, previous):
            with self.subTest(folder=folder.name):
                link = folder / "engine.bin"
                link.symlink_to(retired / "engine.bin")
                self.rejects_before_ssh(runtime=self.runtime, previous=previous)
                link.unlink()

    def test_current_cpu_viewer_can_refresh_a_legacy_receipt(self):
        import subprocess

        previous = self.system / "previous"
        previous.mkdir()
        for folder, data in [(previous, b"old"), (self.runtime, b"engine")]:
            receipt = {"format": 1, "engine": "2.54.6", "sha256": digest(data),
                       "files": [["foreground/view", len(data), True, digest(data)]]}
            if folder == self.runtime:
                receipt["viewer"] = 2
            (folder / "engine.json").write_text(json.dumps(receipt))
            (folder / "engine.bin").write_bytes(data)
        self.release = kit(self.system, self.runtime, previous)

        def reply(argv, **kwargs):
            command = argv[-1].removeprefix("/system/bin/lumo-web ")
            if command == "status":
                body = {"state": "incompatible", "payload_sha256": self.payload, "apps": []}
            elif command == f"refresh {digest(b'old')} 0":
                self.assertEqual(kwargs["stdin"].read(), b"engine")
                body = {"state": "enabled", "apps": [], "webkit": "test"}
            else:
                return self.run_ssh(argv, **kwargs)
            return subprocess.CompletedProcess(argv, 0, json.dumps(body).encode())

        with patch("install.subprocess.run", side_effect=reply), patch("builtins.print"):
            send("root@tv.invalid", self.system, runtime=self.runtime, previous=previous)
        self.assertEqual(self.calls[-1], "verify")

    def test_match_both_receipts_before_sending(self):
        self.release = "000000000002"
        with self.assertRaisesRegex(ValueError, "settled"):
            self.transfer()
        self.assertEqual(len(self.calls), 1)
        self.release = kit(self.system, self.runtime)
        self.payload = digest(b"another engine")
        with self.assertRaisesRegex(ValueError, "different Web Engine"):
            self.transfer()
        self.assertEqual(self.calls[-1], "status")
        self.assertEqual(len(self.calls), 3)

    def test_app_transfer_after_a_one_way_update_checks_the_starting_archive(self):
        first = self.system / "rollback/release.tar"
        ready = self.system / "forward"
        baseline.release.stage_update(ready, self.system / "release.tar", first)
        self.assertFalse((ready / "rollback").exists())
        self.installed = [{"id": "photos", "enabled": True}]
        with patch("install.subprocess.run", side_effect=self.run_ssh), patch("builtins.print"):
            send("root@tv.invalid", ready, self.package, digest(b"test"), source_release=first)
        self.assertEqual(self.calls[-1], "verify")
        with patch("install.subprocess.run", side_effect=AssertionError("unexpected SSH")):
            with self.assertRaisesRegex(ValueError, "different installed release"):
                send("root@tv.invalid", ready, self.package, digest(b"test"),
                     source_release=ready / "release.tar")
            with self.assertRaisesRegex(ValueError, "app transfer only"):
                send("root@tv.invalid", ready, source_release=first)
            (ready / "components.json").write_text("{}")
            with self.assertRaises(ValueError):
                send("root@tv.invalid", ready, self.package, digest(b"test"), source_release=first)

    def test_requires_one_new_enabled_app_and_full_readback(self):
        with self.assertRaisesRegex(ValueError, "inventory"):
            self.transfer()
        self.installed = [{"id": "photos", "enabled": True}]
        self.transfer()
        self.assertEqual(self.calls[-1], "verify")


class Assets(unittest.TestCase):
    def setUp(self):
        sandbox = TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        self.site = Path(sandbox.name) / "site"
        self.site.mkdir()
        self.entry = self.site / "index.html"
        self.entry.write_bytes(b"<html>test</html>")

    def test_reproducible_files_and_permission(self):
        script = self.site / "js" / "main.js"
        script.parent.mkdir()
        script.write_bytes(b"hello")
        data = package(self.site, "events", "Event list")
        self.assertEqual(data, package(self.site, "events", "Event list"))
        header, body = data.split(b"\n", 1)
        index = json.loads(header)
        self.assertFalse(index["online"])
        self.assertEqual(index["files"][1], ["js/main.js", 5, False, digest(b"hello")])
        self.assertEqual(body, self.entry.read_bytes() + b"hello")
        permitted = package(self.site, "events", "Event list", True)
        self.assertNotEqual(digest(data), digest(permitted))
        self.assertTrue(json.loads(permitted.split(b"\n", 1)[0])["online"])

    def test_names(self):
        for app, title in (("screen","A"),("../id","B"),("123","C"),
                           ("pictures","<title>"),("pictures","bad\nentry")):
            with self.assertRaises(ValueError):
                package(self.site, app, title)

    def test_links_native_programs_and_oversize(self):
        item = self.site / "extra"
        item.symlink_to(self.entry)
        with self.assertRaises(ValueError):
            package(self.site, "id", "Title")
        item.unlink()
        item.write_bytes(b"\x7fELF")
        with self.assertRaises(ValueError):
            package(self.site, "id", "Title")
        with item.open("wb") as stream:
            stream.truncate((8 << 20) + 1)
        with self.assertRaises(ValueError):
            package(self.site, "id", "Title")

    def test_no_entry(self):
        self.entry.unlink()
        with self.assertRaises(ValueError):
            package(self.site, "id", "Title")


if __name__ == "__main__":
    unittest.main()
