// SPDX-License-Identifier: GPL-2.0-or-later
// The injected test uses only the existing hidden CPU slot and its
// shadow. Restore the ordinary canvas through its normal damage path.
impl Frames {
    pub(crate) fn card(&mut self, n: u8) -> Result<usize> {
        let hidden = 1 - self.shown;
        let (left, right) = match n {
            0 => (0, 0),
            1 => (0xff6040e0, 0x80e06020),
            2 => (0xff20c0c0, 0x8020c060),
            _ => return Err(ErrorKind::InvalidInput.into()),
        };
        self.missing[hidden] = Rows::all();
        // At 320 × 180 these occupy the gap between the digits and progress
        // marks. All horizontal boundaries are exact CPU raster blocks.
        let shadow = &mut self.copies[hidden];
        for y in 0..HEIGHT {
            let mut row = shadow.row(y);
            let stripe = n != 0 && (132 * 6..140 * 6).contains(&y);
            if !stripe && row.color(0..WIDTH) == Some(0) {
                continue;
            }
            row.fill(0..WIDTH, 0);
            if stripe {
                row.fill(88 * 6..152 * 6, left);
                row.fill(168 * 6..232 * 6, right);
            }
            if let Err(e) = call(&self.driver, hidden * HEIGHT + y, shadow, y, 0..WIDTH) {
                shadow.forget();
                return Err(e);
            }
        }
        Ok(hidden)
    }
}
