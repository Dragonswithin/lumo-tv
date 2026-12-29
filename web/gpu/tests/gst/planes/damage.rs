// SPDX-License-Identifier: GPL-2.0-or-later
// Inserted in the optional two-plane comparison only. The two CPU slots
// alternate. Each may still have TV artwork from two exchanges ago.
pub(crate) struct NoticeAreas([lumo_line::web::Bounds; 2]);

impl NoticeAreas {
    fn new(tv: &crate::graphics::Controls) -> Result<Self> {
        let mut areas = [(0, 0, 0, 0); 2];
        for (place, image) in areas.iter_mut().zip(&tv.0) {
            if let Some(image) = image {
                let (x, y, w, h) = image.area;
                if x >= WIDTH
                    || y >= HEIGHT
                    || w == 0
                    || h == 0
                    || w > WIDTH - x
                    || h > HEIGHT - y
                    || image.pixels.len() != w * h
                {
                    return Err(ErrorKind::InvalidData.into());
                }
                *place = image.area;
            }
        }
        Ok(Self(areas))
    }

    fn span(&self, old: Option<&Self>, y: usize) -> Range<usize> {
        let Some(old) = old else {
            return 0..WIDTH;
        };
        let mut left = WIDTH;
        let mut right = 0;
        for &(x, top, w, h) in old.0.iter().chain(&self.0) {
            if (top..top + h).contains(&y) {
                left = left.min(x);
                right = right.max(x + w);
            }
        }
        // Row::follow copies whole blocks. Rebuild even the pixels
        // outside the overlay in both boundary blocks from app artwork.
        if left < right {
            left / BLOCK * BLOCK..right.div_ceil(BLOCK) * BLOCK
        } else {
            0..0
        }
    }
}
