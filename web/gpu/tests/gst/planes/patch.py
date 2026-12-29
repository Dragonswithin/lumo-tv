#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Test separate movie and menu planes in an isolated M60 guest."""
import argparse
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
import os
import stat
import sys

HERE = Path(__file__).resolve().parent
PCM = HERE.parent / "pcm"
sys.path.insert(0, str(PCM))
sys.path.insert(0, str(HERE.parents[1]))
sys.path.insert(0, str(HERE))
from inject import checked
from link import change_main, replace
from main_pins import PLANES as MAIN

# The first three checks identify the generated --controls variant. Check
# the presenter and its calibration acknowledgement even though they stay intact.
EXPECTED = {
    "tv/hub/web.rs": "ded236477cb7928c89b16ecb03dcbd759aa98d34ecd5702b2e527def4092888e",
    "cue.rs": "74a577322d4193a95aec50423a3d0c5b1fd161a1486a9664e7571d4e156af720",
    "web.rs": "bc4bdc37123e425ff9a239be355da7455396c32dac09706cd5e23f1a898ba1f5",
    "input.rs": "8fb7f563f6e7339a234283ff79946c5fef703e3a345bfe5d9a8e51cccab3c283",
    # Original and resource-bounded network/phone supervisors.
    "parts.rs": ("1f1ed6a2d05e150407666e2c05c0ab0c106660eea5f5b29b0db01dfc9d6c11aa",
                 "c94935be17ba1cf8967ec437fd1eaee6c798e1a7979be9e89db651c9bd268db8"),
    "layer.rs": "fa2fe5b65b37c1edea0250536bc15221cec2592f8178e9e5a8518b21f548c15c",
    "frames.rs": "46d742eaa17c79a621de5152aae173a11645a1245065f40e47a922efc17fb950",
    # The second version also passes the selected input's purpose to the view.
    "screen.rs": ("b002e7a0386e481179fbb51967a1ec8deb7d4d962b32678539b067b0bfe0856d",
                  "643c5daa635e51e545e4f2f602943920c1ce98e7a749441738c11801619da7ad"),
    "graphics/renderer.rs": "2f12bf95a43aaacb7eb7aef59dce5279e01bacebfa58c21e72884ce22954698b",
    # Also accept the correction to completed scroll accounting.
    "graphics.rs": ("15204bc649e590017262c524b2bed93dadf36f47ea9fb97c2b6f0eb42dfd7f31",
                    "d2e15f72d1f7d0a5fb544f234e0b86bfa93e59db2b29d193f27e015630a8d384"),
}

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("root", type=Path)
parser.add_argument("--litefin-seek", action="store_true", help="Closed publisher fixture with player strips")
parser.add_argument("--captions", action="store_true", help="Generated film-lab with native subtitle strips")
parser.add_argument("--movie-height", type=int, choices=(720, 1080),
                    help="Use a fresh source copy, the synchronized Web visit and a movie-only window")
parser.add_argument("--page-gpu", action="store_true",
                    help="Animate Litefin pages in the same qualified 1080p guest window")
parser.add_argument("--notice-damage", action="store_true",
                    help="Repaint only changed TV areas over a known movie control background")
args = parser.parse_args()
if args.captions and (not args.movie_height or args.litefin_seek):
    parser.error("--captions requires --movie-height and excludes --litefin-seek")
if args.page_gpu and (not args.litefin_seek or args.movie_height != 1080):
    parser.error("--page-gpu requires --litefin-seek --movie-height 1080")
strips = args.litefin_seek or args.captions
if args.notice_damage and not args.movie_height:
    parser.error("--notice-damage requires --movie-height")
if args.movie_height:
    from movie import prepare, route, window
    # The visit injector checks its own unmodified main, hub and worker sources.
    for key in ("tv/hub/web.rs", "cue.rs", "web.rs"):
        del EXPECTED[key]
elif args.litefin_seek:
    EXPECTED.update({
        "tv/hub/web.rs": "02cf06ec768a3a66a42fcd5964eceb20195dd46c8f84e5413c349d14df78dd3b",
        "cue.rs": "94611f07947e40c3b0cb3481f46564edf3e13ff6433bc0e29f85e4be5fc7b432",
        "web.rs": "4e0198bb9a77c6c0458e380fe43b4125810776f1ffac13883c280d0df3f7a905",
    })
os.umask(0o077)
tmp = Path(os.environ["TMPDIR"]).resolve(strict=True)
root = args.root.absolute()
if (tmp.parent != Path("/var/tmp") or not tmp.name.startswith("project-step.")
        or tmp.stat().st_uid != os.getuid() or stat.S_IMODE(tmp.stat().st_mode) != 0o700
        or root != tmp / "audioguest" or root.resolve(strict=True) != root):
    raise SystemExit("Expected private $TMPDIR/audioguest")
folder = root / "base/src"


def read(path, digest):
    try:
        if path.lstat().st_size > 128 * 1024:
            raise SystemExit("Oversize guest source")
        return checked(path, digest)
    except OSError:
        raise SystemExit(f"Unexpected guest source for {path.name}") from None


read(root / "line/src/graphics.rs", "556a951bcb8c7e50828f6f499c12a83f6afa006786475310779280e196c2a657")
if not args.movie_height:
    read(folder / "media/guest.rs", sha256((PCM / "guest.rs").read_bytes()).hexdigest())
old = {name: read(folder / name, digest) for name, digest in EXPECTED.items()}
if os.path.lexists(folder / "dual.rs"):
    raise SystemExit("Expected a fresh controls guest")
extra = {}
if args.movie_height:
    extra = window(root, args.movie_height, read, replace)
    old.update(prepare(root, args.litefin_seek))
controller = "publisher.rs" if strips else "generated.rs"
pixels = "strips.rs" if strips else "card.rs"
new = {"dual.rs": (HERE / "dual.rs").read_text() + "\n" + (HERE / controller).read_text()}


def change(name, before, after):
    new[name] = replace(new[name] if name in new else old[name], before, after)


startup = "    let Ok(settings) = settings(&arguments) else {"
guarded = """    if !arguments.is_empty() || !lumo_base::layer::dual::enabled() {
        eprintln!("isolated M60 dual-layer guest only");
        return ExitCode::from(2);
    }
    let Ok(settings) = settings(&arguments) else {"""
if args.movie_height:
    change("main.rs", startup, guarded)
else:
    new["main.rs"] = change_main(read, folder / "main.rs", MAIN, startup, guarded)
change("input.rs", "            1 => Path::Chip(0x22),", "            1 => Path::Inside,")
change("parts.rs", "        let there = PROGRAMS.iter().filter(|program| {",
        "        let there = PROGRAMS.iter().filter(|p| p.switch != &GOOGLE_TERMS).filter(|program| {")
change("tv/hub/web.rs", "impl Tv {", """impl Tv {
    pub(crate) fn dual_film(&self) -> bool {
        !self.asleep && !self.listening && self.hub_selected() && !self.has_cast()
            && self.input() == crate::input::Input::HDMI_1
            && self.signal().is_some_and(|s| s.width == 1920 && s.height == 1080
                && !s.interlaced && s.rate == 60 && s.hdr.is_none())
            && self.hub.as_ref().and_then(|h| h.web.as_ref()).is_some_and(|v| v.id == "film-lab")
    }
""")
change("layer.rs", "use crate::canvas::Canvas;", """#[path = "dual.rs"]
pub mod dual;
use crate::canvas::Canvas;""")
change("layer.rs", "    graphics: bool,", """    graphics: bool,
    dual: dual::Dual,""")
change("layer.rs", "            graphics: false,", """            graphics: false,
            dual: Default::default(),""")
tests = "#[cfg(test)]\nmod tests {"
change("frames.rs", tests, (HERE / pixels).read_text() + "\n" + tests)
# Two independent exchanges have no single-plane exchange duration.
change("screen.rs", """        let frame = self.view.graphics();
        let result = self.graphics.update(tv.web_visit(), frame, now, |slot| {
            let path = match slot {
                None => timing::Path::Canvas,
                Some(_) if frame.is_some_and(|f| f.video().is_some()) => timing::Path::Video,
                Some(_) => timing::Path::Motion,
            };
            let start = Instant::now();
            let shown = match slot {
                Some(slot) => self.layer.graphics(slot).map(|()| true),
                None => self.layer.update(canvas),
            };
            tv.timing.exchange(path, draw, start, Instant::now(), shown)
        });""", """        let _ = (draw, timing::Timing::exchange, timing::Path::Canvas,
            timing::Path::Motion, timing::Path::Video);
        let frame = self.view.graphics().filter(|f| f.video().is_none()
            || (tv.dual_film() && self.layer.dual_available() && f.app_controls().is_none()
                && self.view.controls == crate::graphics::Controls::default()));
        let movie = frame.is_some_and(|f| f.video().is_some());
        let result = self.graphics.update(tv.web_visit(), frame, now,
            |slot| self.layer.route(slot, movie, canvas, now))
            .and_then(|(shown, wake)| {
                let poll = self.layer.refresh(now, canvas)?;
                Ok((shown, wake.into_iter().chain(poll).min()))
            });""")
change("screen.rs", tests, """
impl Drop for Screen {
    fn drop(&mut self) {
        self.layer.cleanup(&mut self.canvas);
    }
}

""" + tests)

if strips:
    # Keep the reader's original picture and wire checks intact. Only the
    # GPU copy drops its controls. It keeps the original clip and sample.
    web = root / "line/src/web.rs"
    read(root / "line/src/web/motion.rs", "fa30ad1366649fe80003b81a83d3c29d92a5271e2a25400b733c61ae097e38cb")
    line = read(web, "913200ba3dcb75f0f4b94b2486bb5466ba90cb280788a55dcf85f64118df7d82")
    line = replace(line, "    pub fn app_controls(&self)", """    pub fn lower_plane(&self) -> Self {
        let Some(mut playback) = self.0.video.clone().filter(|v| v.controls.is_some()) else {
            return self.clone();
        };
        playback.controls = None;
        self.with_video(Some(playback)).numbered(self.serial())
    }

    pub fn app_controls(&self)""")
    visit = "tv/hub/web.rs"
    app = "litefin" if args.litefin_seek else "film-lab"
    if args.litefin_seek:
        change(visit, 'v.id == "film-lab"', 'v.id == "litefin"')
    change(visit, "    picture: WebView,", """    picture: WebView,
    publisher: crate::layer::dual::Publisher,""")
    change(visit, "            picture: WebView::Opening,", """            picture: WebView::Opening,
            publisher: Default::default(),""")
    change(visit, "impl Tv {", """impl Tv {
    pub(crate) fn publisher(&self) -> Option<&crate::layer::dual::Publisher> {
        self.hub.as_ref()?.web.as_ref().filter(|w| w.id == "APP").map(|w| &w.publisher)
    }
""".replace('"APP"', f'"{app}"'))
    change(visit, "            web.picture = WebView::Ready(frame.numbered(web.received));", """            let frame = frame.numbered(web.received);
            web.picture = if web.id == "APP" {
                let Ok(movie) = web.publisher.receive(frame) else {
                    self.web_stopped(ticket, Instant::now());
                    return;
                };
                WebView::Ready(movie)
            } else {
                WebView::Ready(frame)
            };""".replace('"APP"', f'"{app}"'))
    change("graphics.rs", "impl Graphics {", """impl Graphics {
    pub(crate) fn held_movie(&self) -> Option<&Frame> {
        self.session.as_ref()?.surface.as_ref().filter(|f| f.video().is_some())
    }
""")
    change("screen.rs", "self.layer.refresh(now, canvas)",
           "self.layer.refresh(tv.publisher(), frame, self.graphics.held_movie(), canvas)")

if args.movie_height:
    from notices import notices
    route(change, args.movie_height, page_gpu=args.page_gpu)
    notices(HERE, change, strips)
    if args.notice_damage:
        from damage import damage
        damage(HERE, change, strips)
    if strips:
        from staged import stage
        timeline = "media_visit/timeline.rs"
        line, new["dual.rs"], new[timeline] = stage(HERE, replace, line, new["dual.rs"], old[timeline])

# Finish all preflights before changing either plane. Keep partial
# writes in the same disposable tree and replace each file atomically.
with TemporaryDirectory(dir=root) as work:
    if strips:
        extra[web] = line
    changes = {folder / name: text for name, text in new.items()} | extra
    for dest, text in changes.items():
        path = Path(work, dest.relative_to(root))
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    for dest in changes:
        Path(work, dest.relative_to(root)).replace(dest)
