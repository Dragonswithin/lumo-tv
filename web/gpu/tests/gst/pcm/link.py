#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Prepare an ephemeral cue-only base in the foreground guest build tree."""
from pathlib import Path
import argparse
from hashlib import sha256
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parents[1]))
from inject import checked, inject
from main_pins import PCM as MAIN


def replace(source, text, value):
    if source.count(text) != 1:
        raise SystemExit("Unexpected Web visit source")
    return source.replace(text, value)


def change_main(read, path, versions, text, value):
    source = read(path, tuple(versions))
    expected = versions[sha256(source.encode()).hexdigest()]
    result = replace(source, text, value)
    if sha256(result.encode()).hexdigest() != expected:
        raise SystemExit("Unexpected injected main.rs")
    return result


def prepare(root, *, litefin=False, controls=False, litefin_seek=False):
    if sum((controls, litefin, litefin_seek)) > 1:
        raise SystemExit("Pick only one cue test.")
    segments = controls or litefin_seek
    root = root.absolute()
    folder = root / "base/src"
    web = checked(folder / "web.rs", "2722e3b49949c05abb6eb2603067c9aa5e618b7483b2a2768eae04763407b660")
    display = checked(folder / "tv/hub/web.rs", "056ebba262c9341410b6aa44c315b73fdfb14fe8a14f46fa989e9db643ae33eb")
    display = replace(display, "impl Tv {", """impl Tv {
    pub fn cue_progress(&self, ticket: u64) -> Option<u32> {
        let visit = self.hub.as_ref()?.web.as_ref()?;
        (visit.id == "film-lab" && visit.ticket == ticket && !self.asleep && !self.listening
            && visit.graphics.phase == Some("ready"))
            .then(|| visit.graphics.video.saturating_sub(visit.graphics.redraws))
    }
""")
    display = replace(display, "    fn frame() -> Frame {", """    #[test]
    fn only_a_ready_current_cue_visit_counts_new_video_flips() {
        let now = Instant::now();
        let mut tv = tv(now, None);
        assert_eq!(tv.cue_progress(7), None);
        let mut status = crate::graphics::Status {
            visit: Some(7),
            phase: Some("ready"),
            video: 3,
            redraws: 2,
            ..Default::default()
        };
        tv.hub.as_mut().unwrap().web = Some(Visit::open(7, "web.other", now));
        tv.web_graphics(status);
        assert_eq!(tv.cue_progress(7), None);
        tv.hub.as_mut().unwrap().web = Some(Visit::open(7, "web.film-lab", now));
        assert_eq!(tv.cue_progress(7), None);
        tv.web_graphics(status);
        assert_eq!(tv.cue_progress(8), None);
        assert_eq!(tv.cue_progress(7), Some(1));
        status.video += 1;
        status.redraws += 1;
        tv.web_graphics(status);
        assert_eq!(tv.cue_progress(7), Some(1));
        tv.asleep = true;
        assert_eq!(tv.cue_progress(7), None);
        tv.asleep = false;
        tv.listening = true;
        assert_eq!(tv.cue_progress(7), None);
        tv.listening = false;
        status.phase = Some("unavailable");
        tv.web_graphics(status);
        assert_eq!(tv.cue_progress(7), None);
    }
    fn frame() -> Frame {""")
    entry = change_main(
        checked, folder / "main.rs", MAIN,
        "        let wait = next.saturating_duration_since(Instant::now());",
        """        let next = programs.web.cue_progress(&tv, jobs)
            .map_or(next, |expiry| next.min(expiry));
        let wait = next.saturating_duration_since(Instant::now());""")
    web = replace(web, "struct Keys {", """struct Keys {
    display: cue::Display,
    permit: Arc<cue::Permission>,""")
    web = replace(web, "impl Keys {", """#[path = "cue.rs"]
mod cue;

impl Drop for Keys {
    fn drop(&mut self) { self.permit.close(); }
}

impl Keys {""")
    web = replace(web, "            ticket,\n            queued: Arc::default(),",
                  "            ticket,\n            display: cue::Display::default(),\n"
                  "            permit: cue::Permission::new(ticket),\n            queued: Arc::default(),")
    web = replace(web, "    fn push(&self, key: Input) -> bool {",
                  "    fn push(&self, key: Input) -> bool {\n        self.permit.key(&key);")
    web = replace(web, "struct Visit {", "struct Visit {\n    permit: Arc<cue::Permission>,")
    web = replace(web, "        Ok(Some(Visit {", "        Ok(Some(Visit {\n            permit: keys.permit.clone(),")
    web = replace(web, "pub fn follow(&mut self, tv: &mut Tv) {", """pub fn cue_progress(&mut self, tv: &Tv, jobs: &Sender<super::Job>) -> Option<Instant> {
        let keys = self.current.as_mut()?;
        keys.display.update(&keys.permit, tv.cue_progress(keys.ticket), jobs);
        keys.display.deadline(&keys.permit)
    }

    pub fn follow(&mut self, tv: &mut Tv) {""")
    web = replace(web, "        let name = id.to_owned();",
                  '        let trial = cue::Trial::new(id == "film-lab", keys.permit.clone());\n'
                  "        let name = id.to_owned();")
    web = replace(web, "visit(&events, ticket, &name, keys)", "visit(&events, ticket, &name, keys, trial)")
    web = replace(web, "id: &str, keys: Visit)", "id: &str, keys: Visit, mut trial: cue::Trial)")
    web = replace(web, "Message::following(&mut output, last.as_ref())", "trial.read(&mut output, last.as_ref())")

    source = Path(__file__).with_name("controls.rs" if segments else "visit.rs").read_text()
    if segments:
        web = replace(web, "display: cue::Display::default(),", "display: cue::Display,")
        display = replace(display, "impl Tv {", """impl Tv {
    pub fn cue_shown(&self, ticket: u64) -> u32 {
        self.hub.as_ref().and_then(|v| v.web.as_ref())
            .filter(|v| v.ticket == ticket).map_or(0, |v| v.shown)
    }
""")
        web = replace(web, "tv.cue_progress(keys.ticket), jobs",
                      "tv.cue_progress(keys.ticket), tv.cue_shown(keys.ticket), jobs")
    if litefin:
        source = replace(source, 'const KEYS: &[u8] = b"O";', 'const KEYS: &[u8] = b"DOO";')
    if litefin_seek:
        source = replace(source, "const LITEFIN_SEEK: bool = false;", "const LITEFIN_SEEK: bool = true;")
    if litefin or litefin_seek:
        web = replace(web, 'id == "film-lab"', 'id == "litefin"')
        display = replace(display, 'visit.id == "film-lab"', 'visit.id == "litefin"')
        display = replace(display, '"web.film-lab"', '"web.litefin"')
    if litefin_seek:
        web = replace(web, '        let trial = cue::Trial::new(id == "litefin", keys.permit.clone());',
                      '        let mut trial = cue::Trial::new(id == "litefin", keys.permit.clone());\n'
                      '        trial.wake_on_load = Some(self.events.clone());')
    # inject() checks the scratch root and every affected source before
    # any writes. No real release builder accepts this trial.
    inject(root, controls=segments)
    with (folder / "cue.rs").open("xb") as f:
        f.write(source.encode())
    for name, data in (("web.rs", web), ("main.rs", entry), ("tv/hub/web.rs", display)):
        dest = folder / name
        with dest.with_suffix(".private").open("x", encoding="utf-8") as f:
            f.write(data)
        dest.with_suffix(".private").replace(dest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--controls", action="store_true", help="Flushing pause/resume and seeks")
    modes.add_argument("--litefin", action="store_true", help="Offline Sample 01 fixture only")
    modes.add_argument("--litefin-seek", action="store_true", help="Offline Sample 01 with one Left to zero")
    args = parser.parse_args()
    prepare(args.root, litefin=args.litefin, controls=args.controls, litefin_seek=args.litefin_seek)
