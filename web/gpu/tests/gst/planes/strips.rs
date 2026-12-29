// SPDX-License-Identifier: GPL-2.0-or-later
// Inserted beside Frames::prepare only in the private publisher build.
use lumo_line::web::AppControls;

fn bad_strips() -> Error {
    Error::other("invalid player strips")
}

// WebKit sends premultiplied BGRA. The display mixer takes straight ARGB.
fn straight(pixel: [u8; 4]) -> Result<u32> {
    let [b, g, r, a] = pixel;
    if b.max(g).max(r) > a {
        return Err(bad_strips());
    }
    if a == 0 || a == 255 {
        return Ok(u32::from_le_bytes(pixel));
    }
    let a = u32::from(a);
    let channel = |x| (u32::from(x) * 255 + a / 2) / a;
    Ok(a << 24 | channel(r) << 16 | channel(g) << 8 | channel(b))
}

struct Bands<'a> {
    top: usize,
    bottom: usize,
    table: Option<&'a [u8]>,
    pixels: &'a [u8],
}

impl<'a> Bands<'a> {
    fn open(bands: Option<&'a AppControls>) -> Result<Self> {
        let Some(b) = bands else {
            return Ok(Self {
                top: 0,
                bottom: 0,
                table: None,
                pixels: &[],
            });
        };
        let (top, bottom) = (usize::from(b.top), usize::from(b.bottom));
        let rows = top + bottom;
        if !(1..=HEIGHT / 2).contains(&rows) {
            return Err(bad_strips());
        }
        let raw = rows * WIDTH * 4;
        let (table, pixels) = match (b.spans, b.payload.len()) {
            (false, n) if n == raw => (None, b.payload.as_ref()),
            (true, n) if (8 * rows..raw).contains(&n) => {
                let (table, pixels) = b.payload.split_at(8 * rows);
                (Some(table), pixels)
            }
            _ => return Err(bad_strips()),
        };
        Ok(Self {
            top,
            bottom,
            table,
            pixels,
        })
    }

    fn draw(&mut self, y: usize, mut row: crate::raster::Row<'_>) -> Result<()> {
        if (self.top..HEIGHT - self.bottom).contains(&y) {
            row.fill(0..WIDTH, 0);
            return Ok(());
        }
        let (left, count, fill) = if let Some(table) = &mut self.table {
            let (desc, rest) = table.split_first_chunk::<8>().ok_or_else(bad_strips)?;
            *table = rest;
            let &[x0, x1, n0, n1, b, g, r, a] = desc;
            (
                usize::from(u16::from_le_bytes([x0, x1])),
                usize::from(u16::from_le_bytes([n0, n1])),
                [b, g, r, a],
            )
        } else {
            (0, WIDTH, [0; 4])
        };
        if left + count > WIDTH {
            return Err(bad_strips());
        }
        let (span, rest) = self
            .pixels
            .split_at_checked(4 * count)
            .ok_or_else(bad_strips)?;
        self.pixels = rest;
        let mut last = (fill, straight(fill)?);
        row.fill(0..WIDTH, last.1);
        if count > 0 {
            let target = row.renew(left..left + count);
            for (dest, &p) in target.iter_mut().zip(span.as_chunks::<4>().0) {
                if p != last.0 {
                    last = (p, straight(p)?);
                }
                *dest = last.1;
            }
        }
        Ok(())
    }
}

impl Frames {
    pub(crate) fn strips(&mut self, source: Option<&AppControls>) -> Result<usize> {
        let mut bands = Bands::open(source)?;
        let hidden = 1 - self.shown;
        self.missing[hidden] = Rows::all();
        let shadow = &mut self.copies[hidden];
        // One staging row, including for compressed replacements. Only
        // changed blocks reach the device. Never exchange a partial strip.
        let mut line = Raster::new(WIDTH, 1);
        for y in 0..HEIGHT {
            bands.draw(y, line.row(0))?;
            let span = shadow
                .row(y)
                .follow(&line, 0, 0..WIDTH, &mut [(); WIDTH / 2], |(), _| ());
            if !span.is_empty()
                && let Err(e) = call(&self.driver, hidden * HEIGHT + y, shadow, y, span)
            {
                shadow.forget();
                return Err(e);
            }
        }
        if !bands.pixels.is_empty() || bands.table.is_some_and(|t| !t.is_empty()) {
            return Err(bad_strips());
        }
        Ok(hidden)
    }
}
