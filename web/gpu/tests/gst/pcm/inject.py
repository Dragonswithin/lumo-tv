#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Inject the Web PCM half of the emulator cue test into $TMPDIR/audioguest only."""
import argparse
from hashlib import sha256
import os
from pathlib import Path
import stat


# Only the known worker, gates and timing code. Never rewrite the working tree.
EXPECTED = {
    "media.rs": "3a5fc45dd105c6024478ef489a1576056c3e3c8e2fa96907a7ddcb667c58e2d4",
    "media/audio.rs": "b991871b13e922e282ebe3d01c0724f0fbfdc30a69c84f91a06664b6d66443e3",
    "media/ring.rs": "e0adf76ceb26b9db3687912aae948e954de7d942f875d085473fcfdbea3fc481",
    "media/turn.rs": "731ce4b1a5342c96cc1bedc4701ddf7edd57d764921759c1263bde2b993c3668",
    "worker.rs": "9d649f512a0b2b838aea2b0fc65414aca8d491c186b34a127722a6d1834701fe",
    "sound.rs": "97c7af4fd6e723186fad94965dbe89381f009558d9d9125074984909401baaa8",
    "wiring.rs": "bf9c1732c5256c913bd2a731da7cd0f46a1728d2dd3a092d9766e07c9e0b0761",
}


def checked(path, digest):
    status = path.lstat()
    if (path.resolve(strict=True) != path or not stat.S_ISREG(status.st_mode)
            or status.st_nlink != 1 or status.st_uid != os.getuid()):
        raise SystemExit(f"Expected a private regular copy of {path.name}")
    data = path.read_bytes()
    pins = digest if isinstance(digest, tuple) else (digest,)
    if sha256(data).hexdigest() not in pins:
        raise SystemExit(f"Unexpected guest source for {path.name}")
    return data.decode()


def inject(root, *, controls=False):
    scratch = Path(os.environ["TMPDIR"]).resolve(strict=True)
    if (scratch.parent != Path("/var/tmp") or not scratch.name.startswith("project-step.")
            or scratch.stat().st_uid != os.getuid() or stat.S_IMODE(scratch.stat().st_mode) != 0o700
            or root.absolute() != scratch / "audioguest" or root.resolve(strict=True) != root.absolute()):
        raise SystemExit("Use a disposable $TMPDIR/audioguest copy in project_step.py.")
    root = root.absolute()
    # The Cast transport gained video credits, then a comment clarifying
    # catch-up. All supply the same sound_prefix used by this fixture.
    checked(root / "line/src/cast/media.rs", (
        "9bfb7155a735089a7a601e178925992a9e2cfe06da810562cdb2e4f31924fd7a",
        "d7670182c52caa41ce094c7e63a8960ad2c00f157366f568ada84b23eef08bf9",
        "db9b9bb957b6ea50e41149481d96740bf35f018d870b3d724cc2adbd45f23f47",
    ))
    folder = root / "base/src"
    src = {name: checked(folder / name, digest) for name, digest in EXPECTED.items()}
    updated = src.copy()

    def replace(name, old, new):
        if updated[name].count(old) != 1:
            raise SystemExit("Unknown anchor in " + name)
        updated[name] = updated[name].replace(old, new)

    audio = "media/audio.rs"
    if controls:
        replace(audio, "    running: bool,", "    running: bool,\n    retired: bool,")
        replace(audio, "            running: false,", "            running: false,\n            retired: false,")
        replace(audio, "    fn drop(&mut self) {", """    fn drop(&mut self) {
        if self.retired { return; }""")
        retire = Path(__file__).with_name("retire.rs").read_text()
    else:
        retire = """
impl Audio {
    pub(super) fn web_prime(&mut self, _: &Sound, _: Turn) -> Result<()> {
        Err(ErrorKind::InvalidData.into()) // A one-play visit has no successor.
    }

    pub(super) fn web_release(self) -> Result<()> {
        drop(self);
        Ok(())
    }
}
"""
    replace(audio, "#[cfg(test)]\nmod tests", retire + "\n#[cfg(test)]\nmod tests")

    replace("media.rs", "mod audio;", "mod audio;\npub(crate) mod guest;")
    replace("media.rs", "impl Turn {", "impl Turn<'_> {")
    # Audio::open/play already check the turn before subsequent calls and
    # before enabling the outputs. Keep Drop independent of these checks.
    turn = "media/turn.rs"
    replace(turn, "struct Turn(Instant);", "struct Turn<'a>(Instant, Option<&'a super::guest::WebPcm>);")
    replace(turn, "impl Turn {", """impl<'a> Turn<'a> {
    pub fn web(pcm: &'a super::guest::WebPcm) -> Self {
        Self(Instant::now(), Some(pcm))
    }
""")
    replace(turn, "Self(Instant::now())", "Self(Instant::now(), None)")
    replace(turn, "Self(Instant::now() - time)", "Self(Instant::now() - time, None)")
    replace(turn, "        if self.0.elapsed() >= STALLED {", """        if self.1.is_some_and(|pcm| !pcm.active()) {
            return Err(ErrorKind::Interrupted.into());
        }
        if self.0.elapsed() >= STALLED {""")

    # Internal playback is a sound route only. Never select a Cast picture.
    replace("wiring.rs", "        match input.path() {", """        Self::for_path(input.path())
    }

    pub fn inside() -> Self {
        Self::for_path(Path::Inside)
    }

    fn for_path(path: Path) -> Self {
        match path {""")
    replace("sound.rs", """        self.silence();
        if input == Input::CAST {""", """        self.choose_ways(input == Input::CAST, Ways::from(input));
    }

    pub(crate) fn web_route(&mut self) -> u32 {
        let previous = std::mem::take(&mut self.picture);
        self.choose_ways(true, Ways::inside());
        previous
    }

    pub(crate) fn web_done(&mut self, delay: u32, restore: Option<Input>) {
        self.picture = delay;
        if let Some(input) = restore {
            self.choose(input);
        } else {
            self.silence();
        }
    }

    fn choose_ways(&mut self, inside: bool, ways: Ways) {
        self.silence();
        if inside {""")
    replace("sound.rs", "        let ways = Ways::from(input);\n", "")

    worker = "worker.rs"
    replace(worker, "use crate::media::Player;", """use crate::media::Player;
use crate::media::guest::Guest;
pub use crate::media::guest::WebPcm;""")
    replace(worker, "pub enum Job {", "pub enum Job {\n    WebPcm(Arc<WebPcm>),")
    replace(worker, "struct Waiting {", """struct Waiting {
    web: Option<Arc<WebPcm>>,
    interrupted: bool,""")
    replace(worker, "        match job {", """        if matches!(job, Job::Screen(false) | Job::Media(_)) {
            self.interrupted = true;
        }
        match job {
            Job::WebPcm(pcm) => {
                if let Some(old) = self.web.replace(pcm) {
                    old.revoke();
                }
            }""")
    replace(worker, "    let mut player = Player::new();", """    let mut player = Player::new();
    let mut web = Guest::default();""")
    replace(worker, """        let Some(waiting) = Waiting::take(jobs, player.pause_between_looks(pause)) else {
            return;
        };""", """        let pause = web.pause(player.pause_between_looks(pause));
        let Some(mut waiting) = Waiting::take(jobs, pause) else {
            break;
        };
        let switching = waiting.rest || waiting.off.is_some() || waiting.show.is_some();
        web.jobs(&player, sound.as_mut(), waiting.web.take(), waiting.interrupted, switching);""")
    replace(worker, "        let new_picture = now != signal;", """        web.follow(sound.as_mut());
        let new_picture = now != signal;""")
    replace(worker, "            if signal.is_some() &&", "            if !web.active() && signal.is_some() &&")
    replace(worker, "    use crate::look::Mode;", """    use crate::look::Mode;

    #[test]
    fn superseded_web_jobs_are_revoked_even_before_playback() {
        let (first, second) = (WebPcm::new(2, 1), WebPcm::new(2, 2));
        let mut waiting = Waiting::default();
        waiting.add(Job::WebPcm(first.clone()));
        waiting.add(Job::WebPcm(second.clone()));
        assert!(!first.active() && second.active());
        assert!(Arc::ptr_eq(waiting.web.as_ref().unwrap(), &second));
        waiting.add(Job::Screen(false));
        waiting.add(Job::Screen(true));
        assert!(waiting.interrupted);
    }""")
    replace(worker, """            news(News::Lost);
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
    web.close(sound.as_mut(), false, false);""")
    # All sources and anchors verified before creating or replacing any file.
    guest = Path(__file__).with_name("guest.rs").read_bytes()
    with (folder / "media/guest.rs").open("xb") as out:
        out.write(guest)
    for name, text in updated.items():
        if text != src[name]:
            (folder / name).write_text(text)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    inject(parser.parse_args().root)
