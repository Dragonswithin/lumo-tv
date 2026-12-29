# SPDX-License-Identifier: GPL-2.0-or-later
"""Compare per-slot TV damage with the clocked guest's full row traversal."""


def damage(here, change, publisher):
    # Upper is dropped on handback. Within that ownership interval both
    # slots become unknown whenever the underlying card or paint changes.
    change("dual.rs", "struct Upper {", """struct Upper {
    areas: [Option<crate::frames::NoticeAreas>; 2],""")
    change("dual.rs", "fn upper_frame(&mut self, hidden: usize) -> Result<()> {",
           "fn upper_frame(&mut self, (hidden, areas): (usize, crate::frames::NoticeAreas)) -> Result<()> {")
    change("dual.rs", "self.frames.shown = hidden;", """self.frames.shown = hidden;
        self.dual.upper.areas[hidden] = Some(areas);""")

    change("frames.rs", "fn notices(", (here / "damage.rs").read_text() + "\nfn notices(")
    change("frames.rs", "tv: &crate::graphics::Controls) -> Result<usize> {",
           """tv: &crate::graphics::Controls, old: Option<&NoticeAreas>) -> Result<(usize, NoticeAreas)> {
        let current = NoticeAreas::new(tv)?;""")
    change("frames.rs", "        Ok(hidden)", "        Ok((hidden, current))")
    change("frames.rs", ".follow(&line, 0, 0..WIDTH,", ".follow(&line, 0, clip,")
    if not publisher:
        change("dual.rs", "let hidden = self.frames.card(n, &self.dual.notices)?;", """if changed {
            self.dual.upper.areas = [None, None];
        }
        let old = self.dual.upper.areas[1 - self.frames.shown].as_ref();
        let hidden = self.frames.card(n, &self.dual.notices, old)?;""")
        change("frames.rs", "let mut row = line.row(0);", """let clip = current.span(old, y);
            if clip.is_empty() { continue; }
            let mut row = line.row(0);""")
        return

    change("dual.rs", "self.frames.strips(None, &self.dual.notices)?",
           "self.frames.strips(None, &self.dual.notices, None)?")
    change("dual.rs", """match (&self.dual.upper.shown, &next) {
            _ if self.dual.repaint => (),
            (None, None) => return Ok(()),
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => return Ok(()),
            _ => (),
        }
        let hidden = self.frames.strips(upper.map(Arc::as_ref), &self.dual.notices)?;""",
           """let same = match (&self.dual.upper.shown, &next) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if !same {
            self.dual.upper.areas = [None, None];
        } else if !self.dual.repaint {
            return Ok(());
        }
        let old = self.dual.upper.areas[1 - self.frames.shown].as_ref();
        let hidden = self.frames.strips(upper.map(Arc::as_ref), &self.dual.notices, old)?;""")

    # Always consume the complete row descriptor and literal span, even
    # on skipped rows. A new payload takes the full validation path first.
    change("frames.rs", "fn draw(&mut self, y: usize, mut row: crate::raster::Row<'_>)",
           "fn draw(&mut self, y: usize, mut row: crate::raster::Row<'_>, clip: &Range<usize>)")
    change("frames.rs", "            row.fill(0..WIDTH, 0);\n            return Ok(());",
           "            if !clip.is_empty() { row.fill(clip.clone(), 0); }\n            return Ok(());")
    change("frames.rs", """        let mut last = (fill, straight(fill)?);
        row.fill(0..WIDTH, last.1);
        if count > 0 {
            let target = row.renew(left..left + count);""", """        if clip.is_empty() { return Ok(()); }
        let mut last = (fill, straight(fill)?);
        row.fill(clip.clone(), last.1);
        let start = left.max(clip.start);
        let end = (left + count).min(clip.end);
        if start < end {
            let span = &span[4 * (start - left)..4 * (end - left)];
            let target = row.renew(start..end);""")
    change("frames.rs", "bands.draw(y, line.row(0))?;", """let clip = current.span(old, y);
            bands.draw(y, line.row(0), &clip)?;
            if clip.is_empty() { continue; }""")
