#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Assemble only the guest Web PCM worker in a private Base source copy."""
import argparse
from hashlib import sha256
import os
from pathlib import Path
import stat


HERE = Path(__file__).resolve().parent
PCM = HERE.parents[1] / "gpu/tests/gst/pcm"
PINS = {
    "media.rs": "3a5fc45dd105c6024478ef489a1576056c3e3c8e2fa96907a7ddcb667c58e2d4",
    "media/audio.rs": "b991871b13e922e282ebe3d01c0724f0fbfdc30a69c84f91a06664b6d66443e3",
    "media/movie.rs": "7c6c0c52e9d5e6b98f398c20eb72f2a992fe35c6b3ab9d04d158c09d5c2245d7",
    "media/ring.rs": "e0adf76ceb26b9db3687912aae948e954de7d942f875d085473fcfdbea3fc481",
    "media/turn.rs": "731ce4b1a5342c96cc1bedc4701ddf7edd57d764921759c1263bde2b993c3668",
    "worker.rs": "9d649f512a0b2b838aea2b0fc65414aca8d491c186b34a127722a6d1834701fe",
    "sound.rs": "97c7af4fd6e723186fad94965dbe89381f009558d9d9125074984909401baaa8",
    "sound/doors.rs": "f8873ac2b228f6dc572e9460c048aa46317137f4b252bdc8450a4af1a1a65e4b",
    "amplifier.rs": "49043a247a7b187c072813c12b3da2aada76889798a7cdc16cf302f0573f3a48",
    "wiring.rs": "bf9c1732c5256c913bd2a731da7cd0f46a1728d2dd3a092d9766e07c9e0b0761",
}


def checked(path, digest):
    info = path.lstat()
    if (path.resolve(strict=True) != path or not stat.S_ISREG(info.st_mode)
            or info.st_nlink != 1 or info.st_uid != os.getuid()):
        raise SystemExit(f"Expected a private regular copy of {path.name}")
    data = path.read_bytes()
    pins = digest if isinstance(digest, tuple) else (digest,)
    if sha256(data).hexdigest() not in pins:
        raise SystemExit(f"Unexpected guest source for {path.name}")
    return data.decode()


def inject(root, *, prime=False):
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (scratch.parent != Path("/var/tmp") or not scratch.name.startswith("project-step.")
            or scratch.stat().st_uid != os.getuid() or stat.S_IMODE(scratch.stat().st_mode) != 0o700
            or root.absolute() != scratch / "audioguest" or root.resolve(strict=True) != root.absolute()):
        raise SystemExit("Use a disposable $TMPDIR/audioguest copy in project_step.py.")
    base = root.absolute() / "base/src"
    line = root.absolute() / "line/src/cast/media.rs"
    original = {base / name: checked(base / name, digest) for name, digest in PINS.items()}
    # The second snapshot only revises the Cast video credit comment.
    original[line] = checked(line, (
        "d7670182c52caa41ce094c7e63a8960ad2c00f157366f568ada84b23eef08bf9",
        "db9b9bb957b6ea50e41149481d96740bf35f018d870b3d724cc2adbd45f23f47",
    ))
    retire = checked(PCM / "retire.rs", "bd6119b28480e859a5d8ac046a915eaab42ac0d9d09f912ce1cf2005a1a3b33f")
    changed = original.copy()

    def patch(name, old, new):
        path = base / name
        if changed[path].count(old) != 1:
            raise SystemExit("Unexpected anchor in " + path.name)
        changed[path] = changed[path].replace(old, new)

    # Only expose whether a partial Cast packet is already buffered.
    patch(line, "    pub fn take(&mut self)", """    pub fn receiving(&self) -> bool {
        self.read != 0
    }

    pub fn take(&mut self)""")
    patch("media.rs", "mod audio;", "mod audio;\npub(crate) mod output;\npub mod web_queue;")
    patch("media.rs", "impl Turn {", "impl Turn<'_> {")
    turn = "media/turn.rs"
    patch(turn, "struct Turn(Instant);", "struct Turn<'a>(Instant, Option<&'a dyn Fn() -> bool>);")
    patch(turn, "impl Turn {", """impl<'a> Turn<'a> {
    pub fn web(valid: &'a dyn Fn() -> bool) -> Self {
        Self(Instant::now(), Some(valid))
    }

    pub fn guarded(self) -> bool {
        self.1.is_some()
    }
""")
    patch(turn, "Self(Instant::now())", "Self(Instant::now(), None)")
    patch(turn, "Self(Instant::now() - time)", "Self(Instant::now() - time, None)")
    patch(turn, "        if self.0.elapsed() >= STALLED {", """        if self.1.is_some_and(|ok| !ok()) {
            return Err(ErrorKind::Interrupted.into());
        }
        if self.0.elapsed() >= STALLED {""")

    # Even cancellation during setup must check decoder closure.
    audio = "media/audio.rs"
    patch(audio, "    running: bool,", "    running: bool,\n    retired: bool,")
    patch(audio, "            running: false,", "            running: false,\n            retired: false,")
    patch(audio, "    fn drop(&mut self) {", """    fn drop(&mut self) {
        if self.retired { return; }""")
    patch(audio, "        let chip = &audio.chip;", """        let setup = (|| -> Result<()> {
        let chip = &audio.chip;""")
    patch(audio, "        Ok(audio)", """        Ok(())
        })();
        if let Err(error) = setup {
            if turn.guarded() {
                audio.web_release().map_err(|_| ErrorKind::ConnectionAborted)?;
            }
            return Err(error);
        }
        Ok(audio)""")
    patch(audio, "#[cfg(test)]\nmod tests", retire + "\n#[cfg(test)]\nmod tests")

    patch("wiring.rs", "        match input.path() {", """        Self::for_path(input.path())
    }

    pub fn inside() -> Self {
        Self::for_path(Path::Inside)
    }

    fn for_path(path: Path) -> Self {
        match path {""")
    patch("sound.rs", """        self.silence();
        if input == Input::CAST {""", """        self.choose_ways(input == Input::CAST, Ways::from(input));
    }

    pub(crate) fn web_route(&mut self) -> Duration {
        let previous = std::mem::take(&mut self.picture);
        self.choose_ways(true, Ways::inside());
        Duration::from_millis(previous.into())
    }

    pub(crate) fn web_done(&mut self, delay: Duration, restore: Option<Input>) {
        self.picture = delay.as_millis().min(LONGEST.into()) as u32;
        if let Some(input) = restore {
            self.choose(input);
        } else {
            self.silence();
        }
    }

    fn choose_ways(&mut self, inside: bool, ways: Ways) {
        self.silence();
        if inside {""")
    patch("sound.rs", "        let ways = Ways::from(input);\n", "")

    worker = "worker.rs"
    patch(worker, "use crate::media::Player;", """use crate::media::{Player, output};
pub use crate::media::web_queue;""")
    patch(worker, "pub enum Job {", "pub enum Job {\n    Web(web_queue::Segment),\n    WebWake,")
    patch(worker, "struct Waiting {", """struct Waiting {
    web: Option<web_queue::Segment>,
    interrupted: bool,""")
    patch(worker, "        match job {", """        if matches!(job, Job::Screen(false) | Job::Media(_)) {
            self.interrupted = true;
        }
        match job {
            Job::Web(segment) => output::queue(&mut self.web, segment),
            // A lost grant wakes the worker. This carries no ownership
            // and cannot cancel a newer grant even when it arrives late.
            Job::WebWake => (),""")
    patch(worker, "    let mut player = Player::new();", """    let mut player = Player::new();
    let mut web = output::Output::default();
    let mut screen = true;""")
    patch(worker, """        let Some(waiting) = Waiting::take(jobs, player.pause_between_looks(pause)) else {
            return;
        };""", """        let pause = web.pause(player.pause_between_looks(pause));
        let Some(mut waiting) = Waiting::take(jobs, pause) else { break };
        let switching = waiting.rest || waiting.off.is_some() || waiting.show.is_some();
        screen = waiting.screen.unwrap_or(screen);
        if let Err(error) = web.jobs(&player, sound.as_mut(), waiting.web.take(),
            waiting.interrupted || !screen, switching) {
            note!("Web audio shutdown: {error}");
            news(News::Lost);
            return;
        }""")
    patch(worker, """            sound.as_mut(),
        );
        let new_picture = now != signal;""", """            if web.active() { None } else { sound.as_mut() },
        );
        if let Err(error) = web.follow(&player, sound.as_mut()) {
            note!("Web audio shutdown: {error}");
            news(News::Lost);
            return;
        }
        let new_picture = now != signal;""")
    patch(worker, "                    Ok(time) => sound.picture_takes(time),", """                    Ok(time) if web.remember(time) => {}
                    Ok(time) => sound.picture_takes(time),""")
    patch(worker, "    use crate::look::Mode;", """    use crate::look::Mode;

    #[test]
    fn web_jobs_preserve_the_screen_off_barrier_and_ignore_late_epochs() {
        let owner = web_queue::Visit::new(0);
        let first = owner.begin(1, 0, 1, Instant::now()).unwrap();
        let mut waiting = Waiting::default();
        waiting.add(Job::Web(first.clone()));
        first.seek().unwrap();
        let next = owner.begin(2, 0, 2, Instant::now()).unwrap();
        waiting.add(Job::Web(next.clone()));
        waiting.add(Job::Web(first));
        waiting.add(Job::Screen(false));
        waiting.add(Job::Screen(true));
        assert!(waiting.interrupted && next.alive(Instant::now()));
        assert_eq!(waiting.web.unwrap().identity(), (0, 2));
    }""")
    patch(worker, """            news(News::Lost);
            return;
        }
        if !news(News::Alive) {
            return;
        }
    }""", """            news(News::Lost);
            break;
        }
        if !news(News::Alive) {
            break;
        }
    }
    if let Err(error) = web.close(sound.as_mut()) {
        note!("Web audio shutdown: {error}");
    }""")

    # Validate all destinations before writing anything. No existing
    # directory, file or symlink may be reused for an overlay module.
    modules = ("web_queue", "output")
    files = {}
    for module in modules:
        if any(os.path.lexists(base / "media" / name) for name in (module, module + ".rs")):
            raise SystemExit("Guest overlay already present")
        for name in (module + ".rs", module + "/tests.rs"):
            dest = base / "media" / name
            files[dest] = (HERE / name).read_bytes()
    if prime:
        path = base / "media/output.rs"
        flag = b"const EARLY: bool = false;"
        if files[path].count(flag) != 1:
            raise SystemExit("Unknown Web PCM priming control")
        files[path] = files[path].replace(flag, b"const EARLY: bool = true;")
    for module in modules:
        (base / "media" / module).mkdir()
    for path, payload in files.items():
        with path.open("xb") as out:
            out.write(payload)
    for path, text in changed.items():
        if text != original[path]:
            path.write_text(text)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--prime", action="store_true",
                        help="start generated silence while awaiting actual presentation")
    args = parser.parse_args()
    inject(args.root, prime=args.prime)
