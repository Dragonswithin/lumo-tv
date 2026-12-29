#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Run under project_step.py with python3 -BI. No viewer or server is started."""
from contextlib import chdir
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
WEB = HERE.parents[1]
sys.path[:0] = [str(HERE), str(WEB)]
import bind
import pack
import stage

TEST = r'''
#[test]
fn reviewed_movie() {
    use crate::package::{App, RELEASE};
    let release = Receipt::read(RELEASE).unwrap();
    let id = std::env::var("TEST_ID").unwrap();
    let approved = include_bytes!("approved.lwa").as_slice();
    let other = include_bytes!("other.lwa").as_slice();
    let mode = std::env::var("TEST_MODE").unwrap();
    for data in [approved, other] {
        let ok = mode == "control" || (mode == "bound" && data == approved);
        let t = Trial::new();
        let store = Store::new(&t.dir, &release);
        let _guard = store.lock().unwrap();
        store.install(include_bytes!("engine.bin").as_slice()).unwrap();
        let folder = t.dir.join(APPS).join(&id);
        let disabled = t.dir.join(APPS).join(format!(".off-{id}"));
        assert_eq!(store.add(data, &hash(data)).is_ok(), ok);
        assert_eq!(folder.exists(), ok);
        if ok {
            store.toggle(Some(&id), false).unwrap();
        } else {
            // Model an already-installed copy. Receive writes the complete
            // directory before invoking the same check used at launch.
            fs::create_dir_all(&disabled).unwrap();
            assert!(App::receive(&disabled, data, &hash(data)).is_err());
            assert!(disabled.join("receipt").is_file());
        }
        assert_eq!(App::check(&disabled, &id).is_ok(), ok);
        assert_eq!(store.check().is_ok(), ok);
        assert_eq!(store.toggle(Some(&id), true).is_ok(), ok);
        if ok {
            fs::write(folder.join("assets/index.html"), b"tampered").unwrap();
            assert!(App::check(&folder, &id).is_err());
        } else {
            // A lying digest cannot replace normal full asset verification.
            fs::write(disabled.join("digest"), hash(approved)).unwrap();
            assert!(App::check(&disabled, &id).is_err());
        }
    }
}
'''


def run(root):
    src = root / "web/src"
    for project in ["web", "line"]:
        folder = WEB.parent / project
        shutil.copytree(folder / "src", root / project / "src")
        for file in ["Cargo.toml", "Cargo.lock"]:
            shutil.copy(folder / file, root / project)
    shutil.copy(WEB / "build.rs", root / "web")
    with (src / "tests.rs").open("a") as tests:
        tests.write(TEST)
    cargo = root / "cargo"
    cargo.mkdir()
    vendor = Path(os.environ.get("LUMO_SOURCES", WEB.parent / "sources")) / "vendor"
    (cargo / "config.toml").write_text(
        '[source.crates-io]\nreplace-with="vendor"\n[source.vendor]\n'
        f'directory="{vendor.resolve(strict=True)}"\n')

    # Build a real miniature receipt from inert, synthetic files.
    trial = root / "trial"
    trial.mkdir()
    with chdir(trial):
        for name in ["launch", "child-bin/WPEWebProcess", "child-bin/WPENetworkProcess",
                     "foreground/view", "foreground/usr/bin/bwrap", "gpu/boot", "gpu/renderer",
                     "gpu/libMali.so", "gpu/liblumo_window.so", "foreground/app/index.html",
                     "foreground/usr/lib/gstreamer-1.0/libgstlumomedia.so"]:
            path = stage.ROOT / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"test")
            path.chmod(0o644 if path.suffix else 0o755)
        stage.pack(3)
        Path("engine.bin").rename(src / "engine.bin")

    receipt = trial / "engine.json"
    original = (src / "package.rs").read_bytes()
    engine = receipt.read_bytes()
    site = root / "site"
    site.mkdir()
    for app in bind.APPS:
        (src / "package.rs").write_bytes(original)
        receipt.write_bytes(engine)
        for kind in ["approved", "other"]:
            (site / "index.html").write_text(kind)
            (src / f"{kind}.lwa").write_bytes(pack.package(site, app, "Sample"))
        body = (src / "approved.lwa").read_bytes()
        expected = pack.digest(body)

        def set_package(data):
            (trial / "fixture.lwa").write_bytes(data)
            (trial / "sum").write_text(pack.digest(data) + "\n")

        def reject(label=app, digest=expected):
            before = (src / "package.rs").read_bytes()
            try:
                bind.bind(root, trial, label, digest)
            except SystemExit:
                assert (src / "package.rs").read_bytes() == before
                return
            raise AssertionError("accepted the wrong fixture")

        def check(mode):
            env = dict(os.environ, CARGO_HOME=str(cargo), CARGO_TARGET_DIR=str(root / "target"),
                       CARGO_BUILD_JOBS="1", CARGO_PROFILE_TEST_DEBUG="0",
                       LUMO_WEB_RECEIPT=str(receipt), TEST_ID=app, TEST_MODE=mode)
            out = subprocess.check_output(["cargo", "test", "--quiet", "--offline", "--locked",
                                           "--", "--exact", "tests::reviewed_movie"],
                                          cwd=root / "web", env=env, text=True)
            assert "1 passed" in out, out
            print(app, mode, "passed")

        check("control")
        for bad in [pack.package(site, app, "Sample", online=True),
                    body.replace(b'"online":false', b'"online":false,"remember":"test"')]:
            set_package(bad)
            reject(digest=pack.digest(bad))
        set_package((src / "other.lwa").read_bytes())
        reject()
        (trial / "fixture.lwa").write_bytes(body)
        reject()
        set_package(body)
        reject(next(label for label in bind.APPS if label != app))
        receipt.write_bytes(engine.replace(b"libgstlumomedia", b"ordinary"))
        reject()
        receipt.write_bytes(engine)
        alias = root / "duplicate"
        alias.hardlink_to(src / "package.rs")
        reject()
        alias.unlink()
        bind.bind(root, trial, app, expected)
        reject()
        check("bound")
        receipt.write_bytes(engine + b"\n")
        check("wrong-receipt")


if __name__ == "__main__":
    with TemporaryDirectory(dir=bind.scratch()) as work:
        run(Path(work))
