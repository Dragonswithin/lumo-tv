#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Build only in the private, generated-media M60 guest. Never a release option."""
import argparse
import os
from pathlib import Path
import shutil
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "gpu/tests"))
from main_pins import MAIN
sys.path.insert(0, str(HERE.parent / "base"))
from inject import checked, inject


def change(source, before, after):
    if source.count(before) != 1:
        raise SystemExit("Unexpected private Web visit source")
    return source.replace(before, after)


def assemble(root, litefin, prime, clock, sync_start):
    if sync_start and not (prime and clock):
        raise SystemExit("Synchronized startup requires the silent primer and reverse clock.")
    root = root.absolute()
    if root != Path(os.environ["TMPDIR"]).resolve(strict=True) / "audioguest":
        raise SystemExit("Use a private project_step.py build.")
    src = root / "base/src"
    files = (src / "web.rs", src / "tv/hub/web.rs", src / "main.rs", src / "screen.rs")
    web, tv, main, screen = [
        checked(path, digest) for path, digest in zip(files, (
            "2722e3b49949c05abb6eb2603067c9aa5e618b7483b2a2768eae04763407b660",
            "056ebba262c9341410b6aa44c315b73fdfb14fe8a14f46fa989e9db643ae33eb",
            MAIN,
            # Both menu versions supported by the clocked movie fixture.
            ("b002e7a0386e481179fbb51967a1ec8deb7d4d962b32678539b067b0bfe0856d",
             "643c5daa635e51e545e4f2f602943920c1ce98e7a749441738c11801619da7ad"),
        ), strict=True)]
    checked(root / "line/src/web.rs", "913200ba3dcb75f0f4b94b2486bb5466ba90cb280788a55dcf85f64118df7d82")
    checked(root / "line/src/web/motion.rs", "fa30ad1366649fe80003b81a83d3c29d92a5271e2a25400b733c61ae097e38cb")
    target = src / "media_visit"
    if target.exists() or target.is_symlink():
        raise SystemExit("Expected unmodified Web visit in a fresh copy.")

    # Cut the active grant as soon as an event covers the player. In
    # particular, do not wait for a large Settings redraw to finish.
    orders = "        let orders = [order, tv.pass(Instant::now())];"
    main = change(main, orders, orders + "\n        programs.web.withdraw_if_hidden(&mut tv, jobs);")
    main = change(main, "        let wait = next.saturating_duration_since(Instant::now());", """
        let next = match programs.web.progress(&mut tv, jobs) {
            Ok((Some(deadline), false)) => next.min(deadline),
            Ok((None, false)) => next,
            Ok((_, true)) | Err(()) => {
                programs.web.follow(&mut tv);
                screen.look_at(&tv);
                continue;
            }
        };
        let wait = next.saturating_duration_since(Instant::now());""")
    # Keep the current visit, page and renderer alive. A cancelled start
    # withdraws just the pending movie, including an already queued offer.
    screen = change(screen, "let frame = self.view.graphics();",
                    "let frame = self.view.graphics().filter(|f| tv.web_allows_frame(f));")
    tv = change(tv, "    back_inside: bool,", "    back_inside: bool,\n    cancelled_start: bool,")
    tv = change(tv, "            back_inside: false,",
                "            back_inside: false,\n            cancelled_start: false,")
    tv = change(tv, "impl Tv {", """impl Tv {
    pub fn set_web_start_cancelled(&mut self, ticket: u64, cancelled: bool) {
        if let Some(web) = self.hub.as_mut().and_then(|h| h.web.as_mut())
            && web.ticket == ticket
        {
            web.cancelled_start = cancelled;
        }
    }

    pub(crate) fn web_allows_frame(&self, frame: &Frame) -> bool {
        frame.video().is_none() || !self.hub.as_ref().and_then(|h| h.web.as_ref())
            .is_some_and(|w| w.cancelled_start)
    }

    pub fn media_progress(&self, ticket: u64, app: &str) -> Option<(u32,u32)> {
        let visit = self.hub.as_ref()?.web.as_ref()?;
        let g = &visit.graphics;
        (visit.id == app && visit.ticket == ticket && g.visit == Some(ticket)
            && g.phase == Some("ready") && !self.asleep && !self.listening
            && self.hub_selected() && self.menu.is_none() && self.choice.is_none()
            && self.pin.is_none() && visit.typing.is_none())
            .then_some((visit.shown, g.video.saturating_sub(g.redraws)))
    }
""")
    # Both readers can discard a late movie paint after numbering it.
    # Only this fixture supplies local ordinals, never the Web page.
    app = "litefin" if litefin else "film-lab"
    tv = change(tv, "            web.received = web.received.saturating_add(1);", """
            if web.id == "APP" && frame.serial() != 0 {
                if frame.serial() <= web.received { return; }
                web.received = frame.serial();
            } else {
                web.received = web.received.saturating_add(1);
            }""".replace('"APP"', f'"{app}"'))
    web = change(web, "pub enum Event {", """#[path = "media_visit/mod.rs"]
mod media_visit;

pub enum Event {
    MediaWake,""")
    web = change(web, "        match self {", """        match self {
            Self::MediaWake => (),""")
    web = change(web, "struct Keys {", """struct Keys {
    media: Arc<media_visit::Permit>,""")
    web = change(web, "impl Keys {", """impl Drop for Keys {
    fn drop(&mut self) { self.media.close(); }
}

impl Keys {""")
    web = change(web, "            ticket,\n            queued: Arc::default(),",
                 "            ticket,\n            media: media_visit::Permit::new(ticket),\n"
                 "            queued: Arc::default(),")
    web = change(web, "        self.queued.fetch_add(1, Ordering::Relaxed);", """
        if !self.media.key(&key) { return false; }
        self.queued.fetch_add(1, Ordering::Relaxed);""")
    # Only Back can enter pre-display retirement. A new OK cannot
    # reopen it until the return paint and both STOPs are confirmed.
    web = change(web, "        let keys = match self.queue(ticket, key) {", """
        let check_start = id == media_visit::APP && matches!(key, Some(Input::Key(b'B' | b'O')));
        let keys = match self.queue(ticket, key) {""")
    web = change(web, "            Ok(None) => return,", """            Ok(None) => {
                if check_start && let Some(keys) = &self.current {
                    tv.set_web_start_cancelled(keys.ticket, keys.media.cancelling_start());
                }
                return;
            }""")
    web = change(web, "struct Visit {", "struct Visit {\n    media: Arc<media_visit::Permit>,")
    web = change(web, "        Ok(Some(Visit {", "        Ok(Some(Visit {\n            media: keys.media.clone(),")
    web = change(web, "    pub fn follow(&mut self, tv: &mut Tv) {", """
    pub fn withdraw_if_hidden(&self, tv: &mut Tv, jobs: &Sender<super::Job>) {
        // Input changes and standby deliver their own route orders.
        if let Some(keys) = self.current.as_ref()
            && tv.hub_selected() && !tv.is_asleep()
            && tv.media_progress(keys.ticket, media_visit::APP).is_none()
            && keys.media.withdraw_if_active()
        {
            let _ = jobs.send(super::Job::WebWake);
            tv.web_stopped(keys.ticket, Instant::now());
        }
    }

    pub fn progress(&mut self, tv: &mut Tv, jobs: &Sender<super::Job>) -> Result<(Option<Instant>, bool), ()> {
        let Some(keys) = self.current.as_ref() else { return Ok((None, false)) };
        let display = tv.media_progress(keys.ticket, media_visit::APP);
        let (next, staged) = keys.media.pulse(display, jobs).map_err(|e| {
            keys.media.close();
            eprintln!("Web media ended on a failed display or audio grant ({:?})", e.kind());
            tv.web_stopped(keys.ticket, Instant::now());
        })?;
        if let Some(frame) = staged {
            tv.web_picture(keys.ticket, frame);
            return Ok((next, true));
        }
        Ok((next, false))
    }

    pub fn follow(&mut self, tv: &mut Tv) {""")
    web = change(web, "    let frames = events.clone();", """    let frames = events.clone();
    let mut playback = media_visit::Reader::new(id, keys.media.clone());""")
    web = change(web, "        while !reader.is_finished() {", """        let mut clock = media_visit::Feedback::default();
        while !reader.is_finished() {
            let Ok(poll) = clock.poll(&keys.media, &mut input) else { break };""")
    web = change(web, "match keys.next(Duration::from_millis(90)) {", "match keys.next(poll) {")
    web = change(web, "            while let Ok(message) = Message::following(&mut output, last.as_ref()) {",
                 """            loop {
                let mut message = match playback.read(&mut output, last.as_ref(), || {
                    let _ = frames.send(super::Event::Web(Event::MediaWake));
                }) {
                    Ok(m) => m,
                    Err(e) => {
                        eprintln!("Web media reader ended ({:?})", e.kind());
                        break;
                    }
                };""")
    web = change(web, """                if let Message::Picture(frame) = &message {
                    last = Some(frame.clone());""", """                if let Message::Picture(frame) = &mut message {
                    last = Some(frame.clone());
                    match playback.stage(frame, || {
                        let _ = frames.send(super::Event::Web(Event::MediaWake));
                    }) {
                        Ok(true) => continue,
                        Ok(false) => (),
                        Err(_) => break,
                    }""")
    inject(root, prime=prime)
    target.mkdir(mode=0o700)
    for name in ("track.rs", "timeline.rs", "tests.rs"):
        shutil.copyfile(HERE / name, target / name)
    module = (HERE / "mod.rs").read_text()
    if clock:
        module = change(module, "pub const CLOCK: bool = false;", "pub const CLOCK: bool = true;")
    if sync_start:
        module = change(module, "pub const SYNC_START: bool = false;", "pub const SYNC_START: bool = true;")
    module = change(module, 'pub const APP: &str = "film-lab";', f'pub const APP: &str = "{app}";')
    (target / "mod.rs").write_text(module)
    for path, text in zip(files, (web, tv, main, screen), strict=True):
        path.write_text(text)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--litefin", action="store_true")
    parser.add_argument("--prime", action="store_true")
    parser.add_argument("--clock", action="store_true")
    parser.add_argument("--sync-start", action="store_true")
    parser.add_argument("root", type=Path)
    options = parser.parse_args()
    assemble(options.root, options.litefin, options.prime, options.clock, options.sync_start)
