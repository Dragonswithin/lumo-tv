// SPDX-License-Identifier: GPL-2.0-or-later
// The TV draws straight-alpha notice and volume images in canvas order.
// Composite over a freshly prepared app row before touching the hidden
// slot. A transparent edge exposes the app, not a previous TV notice.
fn notices(
    y: usize,
    mut row: crate::raster::Row<'_>,
    controls: &crate::graphics::Controls,
) -> Result<()> {
    for image in controls.0.iter().flatten() {
        let (x, top, w, h) = image.area;
        if x >= WIDTH
            || top >= HEIGHT
            || w == 0
            || w > WIDTH - x
            || h == 0
            || h > HEIGHT - top
            || image.pixels.len() != w * h
        {
            return Err(ErrorKind::InvalidData.into());
        }
        if (top..top + h).contains(&y) {
            let start = (y - top) * w;
            let above = &image.pixels[start..start + w];
            for (pixel, &ink) in row.again().open(x..x + w).iter_mut().zip(above) {
                *pixel = crate::color::laid(*pixel, ink, 255);
            }
        }
    }
    Ok(())
}

// base/src/dual.rs
impl Layer {
    // Only Screen owns this state. The next upper exchange takes the
    // current artwork even if the renderer is still drawing a movie.
    pub(crate) fn notices(&mut self, controls: &crate::graphics::Controls) {
        if self.dual.notices != *controls {
            self.dual.notices.clone_from(controls);
            self.dual.repaint = true;
        }
    }
}
