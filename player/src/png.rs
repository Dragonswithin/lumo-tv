// SPDX-License-Identifier: GPL-2.0-or-later
//! Reads the pictures of a library, as the PNG specification (ISO/IEC 15948) describes them.
//!
//! A server is asked for this format in the size of the screen, and Jellyfin then sends eight bits for
//! each color, with or without an alpha. If a file has the right size already, it comes as it is. So
//! grays and palettes work, too. Files with sixteen bits or in seven passes are too rare for more code,
//! and have no picture. `inflate` unpacks the data.
//!
//! Every file comes from outside. One that is damaged, too large or longer than it says is no picture,
//! and nothing here can fail in another way or take more memory than the largest picture.
mod inflate;

use inflate::inflate;

const MARK: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, PartialEq, Eq)]
pub struct Image {
    pub size: [u16; 2],
    /// Red, green and blue of each point, row by row. What can be seen through is black behind.
    pub colors: Vec<u8>,
}

/// How a file says the color of a point.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Gray,
    Colors,
    Palette,
    GrayAlpha,
    ColorsAlpha,
}

impl Form {
    fn read(number: u8) -> Option<(Self, usize)> {
        Some(match number {
            0 => (Self::Gray, 1),
            2 => (Self::Colors, 3),
            3 => (Self::Palette, 1),
            4 => (Self::GrayAlpha, 2),
            6 => (Self::ColorsAlpha, 4),
            _ => return None,
        })
    }
}

/// The kind of the next piece of a file, its data, and the rest.
fn piece(file: &[u8]) -> Option<(&[u8; 4], &[u8], &[u8])> {
    let (length, file) = file.split_first_chunk::<4>()?;
    let (kind, file) = file.split_first_chunk::<4>()?;
    let length = u32::from_be_bytes(*length).try_into().ok()?;
    let (data, file) = file.split_at_checked(length)?;
    // The checksum of a piece. The connection has its own.
    let (_, file) = file.split_first_chunk::<4>()?;
    Some((kind, data, file))
}

/// Every row says how far each byte is away from what its neighbors let expect: the one at the left,
/// the one above and the one between both. `step` is how far the left one is.
fn restore(rows: &mut [u8], length: usize, step: usize) -> Option<()> {
    let mut above = vec![0; length];
    for row in rows.chunks_exact_mut(1 + length) {
        let (filter, row) = row.split_first_mut()?;
        for i in 0..length {
            let (left, corner) = match i.checked_sub(step) {
                Some(left) => (row[left], above[left]),
                None => (0, 0),
            };
            let expected = match filter {
                0 => break,
                1 => left,
                2 => above[i],
                3 => ((u16::from(left) + u16::from(above[i])) / 2) as u8,
                4 => nearest(left, above[i], corner),
                _ => return None,
            };
            row[i] = row[i].wrapping_add(expected);
        }
        above.copy_from_slice(row);
    }
    Some(())
}

/// The one of the three that is nearest to `left + above - corner`.
fn nearest(left: u8, above: u8, corner: u8) -> u8 {
    let [a, b, c] = [left, above, corner].map(i16::from);
    let distances = [(b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs()];
    match distances {
        [to_left, to_above, to_corner] if to_left <= to_above && to_left <= to_corner => left,
        [_, to_above, to_corner] if to_above <= to_corner => above,
        _ => corner,
    }
}

/// The picture in a file, if it is no larger than `most`.
pub fn read(file: &[u8], most: [u16; 2]) -> Option<Image> {
    let (kind, head, mut file) = piece(file.strip_prefix(MARK)?)?;
    let (size, rest) = head.split_first_chunk::<8>()?;
    let (width, height) = size.split_at(4);
    let way = |bytes: &[u8]| u32::from_be_bytes(bytes.try_into().ok()?).try_into().ok();
    let size: [u16; 2] = [way(width)?, way(height)?];
    let is_small = size
        .iter()
        .zip(most)
        .all(|(way, most)| (1..=most).contains(way));
    let [8, form, 0, 0, 0] = *rest else {
        return None;
    };
    let (form, step) = Form::read(form).filter(|_| is_small && kind == b"IHDR")?;
    let mut palette = Vec::new();
    let mut packed = Vec::new();
    loop {
        let (kind, data, rest) = piece(file)?;
        match kind {
            b"PLTE" => palette = data.as_chunks::<3>().0.to_vec(),
            b"IDAT" => packed.extend(data),
            b"IEND" => break,
            _ => {}
        }
        file = rest;
    }
    let [width, height] = size.map(usize::from);
    let mut rows = inflate(&packed, height * (1 + width * step))?;
    restore(&mut rows, width * step, step)?;
    let mut colors = Vec::with_capacity(width * height * 3);
    for row in rows.chunks_exact(1 + width * step) {
        let row = &row[1..];
        if form == Form::Colors {
            colors.extend(row);
            continue;
        }
        for point in row.chunks_exact(step) {
            let color = match form {
                Form::Palette => *palette.get(usize::from(point[0]))?,
                Form::Gray | Form::GrayAlpha => [point[0]; 3],
                Form::Colors | Form::ColorsAlpha => [point[0], point[1], point[2]],
            };
            let alpha = match form {
                Form::GrayAlpha | Form::ColorsAlpha => point[step - 1].into(),
                _ => 255,
            };
            colors.extend(color.map(|part| ((u32::from(part) * alpha + 127) / 255) as u8));
        }
    }
    Some(Image { size, colors })
}

#[cfg(test)]
mod tests;
