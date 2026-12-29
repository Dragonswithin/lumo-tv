# SPDX-License-Identifier: GPL-2.0-or-later
"""Combine a fresh, clocked Web visit with a fixed movie window in a private guest."""
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
VISIT = HERE.parents[3] / "media/visit"
WIDTH = {720: 1280, 1080: 1920}


def window(root, height, read, replace):
    """Keep the adapter's pitch, shader target and display description together."""
    gpu = root / "web/gpu"
    surface = gpu / "window/window.rs"
    header = gpu / "compositor.h"
    adapter = read(surface, "7c0cf0a9b1a97a1778b4b41632c38f750edbf988af4d4cef7de1cba978c6aba3")
    compositor = read(header, "63a73c6b20e479cdc533e8540e169324dcb23c2ffecccb3a8ad238b8d1834499")
    if height == 1080:
        return {}
    width = WIDTH[height]
    return {
        header: replace(compositor, "WIDTH = 1920, HEIGHT = 1080", f"WIDTH = {width}, HEIGHT = {height}"),
        surface: replace(adapter, "pub use super::slots::{COUNT, FRAME, HEIGHT, MEMORY, ROW, WIDTH};",
                         f"""pub use super::slots::{{COUNT, FRAME, MEMORY}};
    pub const WIDTH: u32 = {width};
    pub const HEIGHT: u32 = {height};
    pub const ROW: u32 = WIDTH * 4;
    const _: () = assert!(ROW * HEIGHT <= FRAME);"""),
    }


def prepare(root, litefin):
    src = root / "base/src"
    if any(os.path.lexists(src / name) for name in
           ("cue.rs", "media/guest.rs", "media_visit", "media_visit.rs")):
        raise SystemExit("Expected private unmodified source before the clocked visit")
    # The visit verifies all its inputs including main.rs and the player.
    # Its PCM module and the older cue adapter both have a module named
    # inject. Run in a separate interpreter to keep the two independent.
    flags = ["--prime", "--clock", "--sync-start"]
    if litefin:
        flags.append("--litefin")
    subprocess.run([sys.executable, "-BI", VISIT / "inject.py", *flags, root], check=True)
    return {name: (src / name).read_text() for name in
            ("main.rs", "tv/hub/web.rs", "media_visit/timeline.rs")}


def route(change, height, *, page_gpu=False):
    # Only the two confirmed, full-screen 16:9 cases. Leave the three
    # page addresses and their 1080p reservation unchanged even at 720p.
    width = WIDTH[height]
    change("dual.rs",
           "DEPTH, DESCRIBE, EXCHANGE, FRAME, HEIGHT, IN_STEP, Layer, MEMORY, ROW, Request, SHOW, WIDTH,",
           "DEPTH, DESCRIBE, EXCHANGE, FRAME, IN_STEP, Layer, MEMORY, Request, SHOW,")
    change("dual.rs", "const LOWER: u32 = 1;", f"""const LOWER: u32 = 1;
const WIDTH: usize = {width};
const HEIGHT: usize = {height};
const ROW: u32 = WIDTH as u32 * 4;
const _: () = assert!(WIDTH * HEIGHT * 4 <= FRAME);
pub(crate) const MOVIE: lumo_line::web::Bounds = (0, 0, WIDTH, HEIGHT);""")
    change("tv/hub/web.rs", "(visit.id == app && visit.ticket == ticket",
           "(self.dual_film() && visit.id == app && visit.ticket == ticket")
    if page_gpu:
        # Both uses share the qualified slots and one ordered offer stream.
        # The CPU canvas must take the movie back before the next page flip.
        change("dual.rs", "        let restoring = self.dual.touched;", """        const _: () = assert!(WIDTH == super::WIDTH && HEIGHT == super::HEIGHT && ROW == super::ROW);
        let restoring = self.dual.touched;
        if slot.is_some() && (restoring || self.dual.failed) {
            return Err(Error::other("page before movie handback"));
        }""")
        change("dual.rs", "if self.dual.touched {\n            let _ = self.primary(None, canvas);",
               "if self.dual.touched || self.graphics {\n            let _ = self.primary(None, canvas);")
        change("screen.rs", """let frame = self.view.graphics().filter(|f| f.video().is_none()
            || (tv.dual_film() && self.layer.dual_available()""",
               """let frame = self.view.graphics().filter(|f| tv.dual_film()
            && (self.layer.dual_available()""")
        # Confirm ownership before granting even a speculative draw. A
        # late offer must never be routed according to a newer frame's kind.
        change("graphics.rs", "let accept = current && !overdue;", """let accept = current && !overdue;
                if accept && (self.slot == Some(slot)
                    || frame.is_none_or(|f| f.video().is_some() != job.target.video().is_some()))
                {
                    return Err(Error::other("held or mismatched guest graphics slot"));
                }""")
    else:
        change("dual.rs", "Some(s) => self.graphics(s)?,",
               'Some(_) => return Err(Error::other("movie slot on menu layer")),')
        change("screen.rs", """let frame = self.view.graphics().filter(|f| f.video().is_none()
            || (tv.dual_film()""", """let frame = self.view.graphics().filter(|f| f.video().is_some()
            && (tv.dual_film()""")

    # This route rebuilds the exchange from the pristine screen.rs.
    # Keep the same cancellation gate as the single-layer visit.
    change("screen.rs", "self.view.graphics().filter(",
           "self.view.graphics().filter(|f| tv.web_allows_frame(f)).filter(")

    # With CPU pages the renderer never receives a page upload. Its
    # normal Done report cannot establish readiness. Only announce it
    # after checking all four hidden offers and granting the last one.
    change("graphics.rs", "enum Report {", "enum Report {\n    Qualified,")
    change("graphics.rs", "            Ok(Report::Done) => {", """            Ok(Report::Qualified) => {
                if self.status.phase != Some("starting") {
                    return Err(Error::other("unexpected graphics qualification"));
                }
                self.status.phase = Some("ready");
            }
            Ok(Report::Done) => {""")
    render = "graphics/renderer.rs"
    change(render, "launch(interrupt, |wire, flips| serve(wire, flips, input, output))",
           """launch(interrupt, |wire, flips| {
        output.send(Report::Qualified)?;
        serve(wire, flips, input, output)
    })""")
    change(render, """                let x = [WIDTH / 4, WIDTH * 3 / 4][i % 2];
                let y = [HEIGHT / 4, HEIGHT * 3 / 4][i / 2];
                let offset = u64::from(slot.offset()) + ((y * WIDTH + x) * 4) as u64;""",
           """                let (_, _, w, h) = crate::layer::dual::MOVIE;
                let x = [w / 4, w * 3 / 4][i % 2];
                let y = [h / 4, h * 3 / 4][i / 2];
                let offset = u64::from(slot.offset()) + ((y * w + x) * 4) as u64;""")
    change(render, "wire.write_all(&header(op, video.fit(), size))?;",
           """if video.fit() != FULL || video.width > 1280 || video.height > 720 {
                        return Err(Error::other("expected a 16:9 guest sample up to 720p"));
                    }
                    wire.write_all(&header(op, crate::layer::dual::MOVIE, size))?;""")
    # Keep the existing wrong-pitch regression independent of MOVIE.
    if height == 720:
        change(render, "for pitch in [WIDTH - 1, WIDTH, WIDTH + 1, 2160] {",
               "for pitch in [1279, 1280, 1281, 1440, 1920] {")
        change(render, "[(480, 270), (1440, 270), (480, 810), (1440, 810)]",
               "[(320, 180), (960, 180), (320, 540), (960, 540)]")
        change(render, "result.is_ok(), pitch == WIDTH", "result.is_ok(), pitch == 1280")
        change(render, "if pitch == WIDTH { 16 }", "if pitch == 1280 { 16 }")
