# SPDX-License-Identifier: GPL-2.0-or-later
"""Draw TV notices on the independent canvas of the clocked guest only."""


def notices(here, change, publisher):
    paint, layer = (here / "notices.rs").read_text().split("// base/src/dual.rs\n")
    change("screen.rs", "self.graphics.controls.clone_from(&self.view.controls);",
           "self.layer.notices(&self.view.controls);")
    change("screen.rs", "\n                && self.view.controls == crate::graphics::Controls::default()", "")
    change("dual.rs", "    upper: Upper,", """    upper: Upper,
    notices: crate::graphics::Controls,
    repaint: bool,""")
    change("dual.rs", "        self.graphics = false;", """        self.graphics = false;
        self.dual.repaint = false;""")
    change("dual.rs", "pub fn enabled() -> bool {", layer + "\npub fn enabled() -> bool {")
    change("frames.rs", "use crate::area::Rows;", "use crate::area::Rows;\n" + paint)
    if publisher:
        # A pending movie can already have a newer strip waiting. Keep
        # the exact visible paint alive until its replacement is eligible.
        change("dual.rs", "use std::sync::{Arc, Weak};", "use std::sync::Arc;")
        change("dual.rs", "shown: Option<Weak<AppControls>>", "shown: Option<Arc<AppControls>>")
        change("dual.rs", "let next = upper.map(Arc::downgrade);", "let next = upper.cloned();")
        change("dual.rs", "match (&self.dual.upper.shown, &next) {",
               "match (&self.dual.upper.shown, &next) {\n            _ if self.dual.repaint => (),")
        change("dual.rs", "if a.ptr_eq(b)", "if Arc::ptr_eq(a, b)")
        change("dual.rs", "if held.serial() < since {\n            return Ok(());",
               """if held.serial() < since {
            let shown = self.dual.upper.shown.clone();
            return self.apply_strips(shown.as_ref());""")
        change("dual.rs", "self.frames.strips(None)?", "self.frames.strips(None, &self.dual.notices)?")
        change("dual.rs", "self.frames.strips(upper.map(Arc::as_ref))?",
               "self.frames.strips(upper.map(Arc::as_ref), &self.dual.notices)?")
        change("frames.rs", "fn strips(&mut self, source: Option<&AppControls>)",
               "fn strips(&mut self, source: Option<&AppControls>, tv: &crate::graphics::Controls)")
        change("frames.rs", "bands.draw(y, line.row(0))?;",
               "bands.draw(y, line.row(0))?;\n            notices(y, line.row(0), tv)?;")
    else:
        # Do not poll the guest's control file for every TV animation step.
        change("dual.rs", "        let n = wanted()?;", """        self.card(wanted()?)
    }

    fn card(&mut self, n: u8) -> Result<()> {
        let changed = self.dual.upper.shown != Some(n);""")
        change("dual.rs", "if self.dual.upper.shown == Some(n) {", "if !changed && !self.dual.repaint {")
        change("dual.rs", "self.frames.card(n)?", "self.frames.card(n, &self.dual.notices)?")
        change("dual.rs", "self.dual.upper.shown = Some(n);",
               "if !changed { return Ok(()); }\n        self.dual.upper.shown = Some(n);")
        change("dual.rs", """        if self.dual.upper.next.is_some_and(|next| next <= now)
            && let Err(e) = self.initial(now)
        {""", """        let result = match (self.dual.upper.next, self.dual.upper.shown) {
            (Some(next), _) if next <= now => self.initial(now),
            (_, Some(n)) if self.dual.repaint => self.card(n),
            _ => Ok(()),
        };
        if let Err(e) = result {""")
        change("frames.rs", "fn card(&mut self, n: u8)",
               "fn card(&mut self, n: u8, tv: &crate::graphics::Controls)")
        change("frames.rs", """        for y in 0..HEIGHT {
            let mut row = shadow.row(y);""", """        let mut line = Raster::new(WIDTH, 1);
        for y in 0..HEIGHT {
            let mut row = line.row(0);""")
        change("frames.rs", """            if !stripe && row.color(0..WIDTH) == Some(0) {
                continue;
            }
""", "")
        change("frames.rs", "if let Err(e) = call(&self.driver, hidden * HEIGHT + y, shadow, y, 0..WIDTH) {",
               """notices(y, row, tv)?;
            let span = shadow.row(y).follow(&line, 0, 0..WIDTH, &mut [(); WIDTH / 2], |(), _| ());
            if !span.is_empty() && let Err(e) = call(&self.driver, hidden * HEIGHT + y, shadow, y, span) {""")
