// SPDX-License-Identifier: GPL-2.0-or-later
//! Text from masks that were made when the program was built.
//!
//! `fonts.py` turns the letters of DejaVu Sans into masks in a few sizes. Each size is a
//! `Font` here, so the TV needs no font and no library for it. `LOGO` only has the letters
//! of Lumo's name and `NUMBER` only digits. All others have what English needs, and `TITLE`
//! what Spanish and French need, too. `SMALL`, `BODY`, `LABEL` and `NAME` also have the Latin
//! letters of the names that people and makers give to devices. A letter that a font does not have becomes a question mark.
//! `CODE` is for passwords: all its letters have the same width, and none looks like
//! another.
//!
//! Positions along a line are counted in 1/64 pixel, so that the rounding of one letter
//! does not move the next ones. Each letter then stands on a whole pixel.
use crate::area::Area;
use crate::canvas::Canvas;
use crate::color::{FULL, Ink};
use std::borrow::Cow;
use std::ops::Range;

include!(concat!(env!("OUT_DIR"), "/letters.rs"));

/// The letters of one size.
///
/// The mask of a letter is a chain of bytes, row by row. `00` to `3f` stand for 1 to 64
/// clear pixels and `40` to `7f` for 1 to 64 full ones. `81` to `ff` is one pixel at an
/// edge, covered by 1/128 to 127/128. No byte goes beyond the end of a row.
pub struct Font {
    /// The size of the font in pixels, and the height of a capital letter.
    pub size: i32,
    pub capital: i32,
    /// The rows that its letters reach, seen from the line that they stand on.
    rows: Range<i32>,
    kerning: &'static Kerning,
    /// In the order of their codes. Those of ASCII have no gap between them.
    letters: &'static [Letter],
    masks: &'static [u8],
}

/// How much two letters stand closer together (or apart). `EM` is the size of the font.
struct Kerning {
    /// A bit for every ASCII letter that is the first one of a pair. Most are not.
    ascii: [u32; 4],
    /// In the order of the first letter in the upper 16 bits and the second one in the
    /// lower.
    pairs: &'static [(u32, i16)],
}

const EM: i32 = 2048;

/// A letter: where its mask is, and how it stands on the line.
struct Letter {
    mask: u32,
    code: u16,
    /// The way to the next letter, in 1/64 pixel.
    advance: u16,
    size: [u8; 2],
    /// The upper left corner of the mask, seen from the place on the line.
    corner: [i8; 2],
}

impl Letter {
    /// The rectangle occupied by the letter, including any overhang.
    fn area(&self, x: i32, y: i32, place: i32) -> Area {
        let [width, height] = self.size.map(i32::from);
        let left = x + (place + 32) / 64 + i32::from(self.corner[0]);
        Area::new(left, y + i32::from(self.corner[1]), width, height)
    }

    const fn new(code: u16, mask: u32, size: [u8; 2], corner: [i8; 2], advance: u16) -> Self {
        Self {
            mask,
            code,
            advance,
            size,
            corner,
        }
    }
}

const CUT: char = '…';

impl Font {
    fn find(&self, letter: char) -> Option<&'static Letter> {
        let code = u16::try_from(u32::from(letter)).unwrap_or(u16::MAX);
        let place = usize::from(code.wrapping_sub(self.letters[0].code));
        let near = self.letters.get(place).filter(|known| known.code == code);
        near.or_else(|| {
            let found = self.letters.binary_search_by_key(&code, |known| known.code);
            Some(&self.letters[found.ok()?])
        })
    }

    fn letter(&self, letter: char) -> &'static Letter {
        let found = self.find(letter).or_else(|| self.find('?'));
        found.unwrap_or(&self.letters[0])
    }

    /// A name as this font can show it, without signs that it does not have, such as small
    /// pictures. There is none if a letter is missing, because question marks name nothing.
    pub fn name(&self, name: &str) -> Option<String> {
        let has = |letter: char| self.find(letter).is_some();
        if name.chars().any(|c| c.is_alphanumeric() && !has(c)) {
            return None;
        }
        let name: String = name.chars().filter(|c| has(*c)).collect();
        Some(name.trim().into()).filter(|name: &String| !name.is_empty())
    }

    fn between(&self, first: &Letter, second: &Letter) -> i32 {
        let Kerning { ascii, pairs } = self.kerning;
        let bits = ascii.get(usize::from(first.code / 32));
        if bits.is_some_and(|bits| bits >> (first.code % 32) & 1 == 0) {
            return 0;
        }
        let pair = u32::from(first.code) << 16 | u32::from(second.code);
        let found = pairs.binary_search_by_key(&pair, |known| known.0);
        found.map_or(0, |i| i32::from(pairs[i].1) * self.size * 64 / EM)
    }

    /// Every letter of a text with its place on the line, and the end of the text.
    fn line(&self, text: &str, mut each: impl FnMut(i32, &Letter)) -> i32 {
        let (mut place, mut before) = (0, None);
        for letter in text.chars().map(|c| self.letter(c)) {
            place += before.map_or(0, |before| self.between(before, letter));
            each(place, letter);
            place += i32::from(letter.advance);
            before = Some(letter);
        }
        place
    }

    /// Bounds of the letter masks, before clipping. A space can move
    /// the pen without adding any ink to the line.
    pub(crate) fn bounds(&self, x: i32, y: i32, text: &str) -> Area {
        let mut bounds = Area::default();
        self.line(text, |place, letter| {
            let area = letter.area(x, y, place);
            if !area.is_empty() {
                bounds = bounds.around(area);
            }
        });
        bounds
    }

    /// How wide a text is, in pixels.
    pub fn width(&self, text: &str) -> i32 {
        (self.line(text, |_, _| ()) + 63) / 64
    }

    /// Where each letter of a text begins, in pixels, and at last where the text ends.
    pub fn places(&self, text: &str) -> Vec<i32> {
        let mut places = Vec::new();
        let end = self.line(text, |place, _| places.push((place + 32) / 64));
        places.push((end + 63) / 64);
        places
    }

    /// The text if it is no wider than `width` pixels, or its beginning and three dots.
    pub fn fit<'a>(&self, text: &'a str, width: i32) -> Cow<'a, str> {
        if self.width(text) <= width {
            return text.into();
        }
        let dots = self.letter(CUT);
        let fits = |end: i32| end + i32::from(dots.advance) <= width * 64;
        if !fits(0) {
            return "".into();
        }
        let (mut place, mut before, mut fitting) = (0, None, 0);
        for (start, c) in text.char_indices() {
            let letter = self.letter(c);
            place += before.map_or(0, |before| self.between(before, letter));
            place += i32::from(letter.advance);
            before = Some(letter);
            // The dots do not stand behind a space.
            if c.is_whitespace() {
                continue;
            }
            if !fits(place + self.between(letter, dots)) {
                break;
            }
            fitting = start + c.len_utf8();
        }
        format!("{}{CUT}", &text[..fitting]).into()
    }

    /// Break a text into at most `count` lines that are no wider than `width` pixels.
    /// What does not fit into them ends with three dots.
    pub fn lines<'a>(&self, text: &'a str, width: i32, count: usize) -> Vec<Cow<'a, str>> {
        let (mut lines, mut rest) = (Vec::new(), text.trim());
        while !rest.is_empty() && lines.len() < count {
            let spaces = rest.match_indices(' ').map(|(space, _)| space);
            let (mut end, mut ends) = (0, spaces.chain([rest.len()]));
            // The last line takes all the rest.
            let last = lines.len() + 1 == count;
            while let Some(next) = ends.next()
                && (last || end == 0 || self.width(&rest[..next]) <= width)
            {
                end = next;
            }
            lines.push(self.fit(&rest[..end], width));
            rest = rest[end..].trim_start();
        }
        lines
    }
}

impl Canvas {
    /// Write a line of text. It begins at `x` and stands on the row above `y`.
    pub fn text(&mut self, font: &Font, x: i32, y: i32, color: u32, text: &str) {
        let height = font.rows.end - font.rows.start;
        // As wide as it could be, because nobody has asked for the width yet.
        let around = Area::new(x - font.size, y + font.rows.start, i32::MAX / 2, height);
        if color >> 24 == 0 || self.visible(around).is_empty() {
            return;
        }
        let mut drawn = Area::default();
        font.line(text, |place, letter| {
            let area = self.placed(letter.area(x, y, place));
            let seen = self.on_canvas(area);
            if !seen.is_empty() {
                self.letter(area, seen, &font.masks[letter.mask as usize..], color);
                drawn = drawn.around(seen);
            }
        });
        self.has_changed(drawn);
    }

    /// Lay a mask that begins with the first of these links over the visible part of an
    /// area of its size.
    fn letter(&mut self, area: Area, seen: Area, links: &[u8], color: u32) {
        let mut links = links.iter().copied();
        let columns = seen.x as usize..seen.right() as usize;
        let ground = self.raster.row(seen.y as usize).open(columns.clone())[0];
        let ink = self.inks.of(color, ground);
        // Before the visible part, only the links are counted.
        for _ in area.y..seen.y {
            let mut left = area.width;
            while left > 0 {
                left -= links.next().map_or(64, length);
            }
        }
        for y in seen.y as usize..seen.bottom() as usize {
            let row = self.raster.row(y).open(columns.clone());
            if seen.width == area.width {
                ink.write(row, &mut links);
            } else {
                ink.write_part(row, seen.x - area.x, area.width, &mut links);
            }
        }
    }
}

/// How many pixels a link stands for.
fn length(link: u8) -> i32 {
    if link < 0x80 {
        i32::from(link & 0x3f) + 1
    } else {
        1
    }
}

impl Ink {
    /// Write a row of a letter.
    fn write(&mut self, row: &mut [u32], links: &mut impl Iterator<Item = u8>) {
        let color = self.color;
        let mut pixels = row.iter_mut();
        while let Some(pixel) = pixels.next() {
            match links.next().unwrap_or(0) {
                0 => {}
                clear @ 1..0x40 => _ = pixels.nth(usize::from(clear) - 1),
                full @ 0x40..0x80 => {
                    let others = pixels.by_ref().take(usize::from(full - 0x40));
                    if color >> 24 == 255 {
                        *pixel = color;
                        others.for_each(|pixel| *pixel = color);
                    } else {
                        let all = [pixel].into_iter().chain(others);
                        all.for_each(|pixel| *pixel = self.on(*pixel, FULL));
                    }
                }
                edge => *pixel = self.on(*pixel, edge - 0x80),
            }
        }
    }

    /// The same for a row that begins `hidden` columns before the visible part and is
    /// `width` columns wide.
    fn write_part(
        &mut self,
        row: &mut [u32],
        hidden: i32,
        width: i32,
        links: &mut impl Iterator<Item = u8>,
    ) {
        let (mut column, end) = (-hidden, width - hidden);
        while column < end {
            let link = links.next().unwrap_or(0);
            let cover = match link {
                ..0x40 => 0,
                0x40..0x80 => FULL,
                edge => edge - 0x80,
            };
            let place = column.max(0) as usize..(column + length(link)).max(0) as usize;
            column += length(link);
            let end = place.end.min(row.len());
            let pixels = row.get_mut(place.start..end).filter(|_| cover > 0);
            for pixel in pixels.unwrap_or_default() {
                *pixel = self.on(*pixel, cover);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FONTS: [&Font; 7] = [&SMALL, &BODY, &LABEL, &NAME, &TITLE, &CODE, &LOGO];

    /// The area that a text covers when it is written at 100, 300.
    fn covered(font: &Font, text: &str) -> Area {
        let mut canvas = Canvas::new();
        canvas.text(font, 100, 300, 0xffff_ffff, text);
        let changes = canvas.take_changes();
        let rows = changes.each().map(|(y, columns)| {
            let width = (columns.end - columns.start) as i32;
            Area::new(columns.start as i32, y as i32, width, 1)
        });
        rows.fold(Area::default(), Area::around)
    }

    #[test]
    fn line_bounds_match_the_masks_on_the_canvas() {
        for font in FONTS {
            for text in ["", "   ", " jÅg ", "VÁ Tÿ", "42…", "漢?"] {
                assert_eq!(font.bounds(100, 300, text), covered(font, text), "{text:?}");
            }
        }
    }

    #[test]
    fn every_mask_ends_exactly_with_its_last_row() {
        for font in FONTS {
            assert!(font.letters.is_sorted_by_key(|letter| letter.code));
            assert!(font.kerning.pairs.is_sorted_by_key(|pair| pair.0));
            let ends = font.letters[1..].iter().map(|next| next.mask as usize);
            for (letter, end) in font.letters.iter().zip(ends.chain([font.masks.len()])) {
                let [width, height] = letter.size.map(usize::from);
                let (mut column, mut rows) = (0, 0);
                for link in &font.masks[letter.mask as usize..end] {
                    column += match link {
                        0x80.. => 1,
                        run => usize::from(run % 0x40) + 1,
                    };
                    assert!(column <= width, "{}", letter.code);
                    if column == width {
                        (column, rows) = (0, rows + 1);
                    }
                }
                assert_eq!((column, rows), (0, height), "{}", letter.code);
            }
        }
    }

    #[test]
    fn a_capital_letter_stands_on_the_line() {
        for font in &FONTS[..6] {
            let area = covered(font, "H");
            assert_eq!((area.bottom(), area.height), (300, font.capital));
            assert!(area.x >= 100 && area.right() <= 100 + font.width("H"));
        }
    }

    #[test]
    fn the_width_is_the_one_of_the_font() {
        // 2048 units are the size of the font. From the tables of DejaVu Sans.
        let wide = |units: i32, size: i32| (units * size + 2047) / 2048;
        assert_eq!(SMALL.width("Vo"), wide(1401 + 1253 - 159, 32));
        assert_eq!(BODY.width("0000000000"), wide(13030, 36));
        // Bold letters stand 1/100 closer.
        let closer = (1585 + 1407 - 112) as f32 * 40.0 / 2048.0 - 0.8;
        assert!((LABEL.width("Vo") as f32 - closer).abs() <= 1.0);
        assert_eq!(BODY.width(""), 0);
    }

    #[test]
    fn long_names_are_cut_and_unknown_letters_replaced() {
        assert_eq!(LABEL.fit("Xbox", 272), "Xbox");
        let cut = LABEL.fit("Nintendo Switch in the kitchen", 272);
        assert!(cut.starts_with("Nintendo") && cut.ends_with(CUT));
        assert!(LABEL.width(&cut) <= 272);
        // No room for the space before the dots.
        assert_eq!(LABEL.fit("A BCDEFGHIJ", LABEL.width("A…")), "A…");
        assert_eq!(LABEL.fit("Xbox", 3), "");
        assert_eq!(covered(&NAME, "\u{1f4fa}漢"), covered(&NAME, "??"));
        assert_ne!(covered(&NAME, "Žaneta Ł ß"), covered(&NAME, "?aneta ? ?"));
    }

    #[test]
    fn a_name_with_missing_letters_is_none() {
        for (name, shown) in [
            ("Küche Čapek", Some("Küche Čapek")),
            // Some phones send the two dots as a sign of their own.
            ("Ku\u{308}che", Some("Kuche")),
            ("PS5 \u{1f3ae}", Some("PS5")),
            ("\u{1f3ae}", None),
            ("日本のテレビ", None),
            ("Телевизор 2", None),
            ("", None),
        ] {
            assert_eq!(NAME.name(name).as_deref(), shown, "{name}");
        }
    }

    #[test]
    fn a_cut_text_is_as_long_as_it_can_be() {
        // Letters with and without kerning before the dots, and several spaces.
        let text = " Ty AV.  To P\u{e4}r ";
        for font in FONTS {
            for width in 0..font.width(text) {
                let beginnings = text.char_indices().map(|(end, _)| text[..end].trim_end());
                let cut = beginnings.map(|text| format!("{text}{CUT}"));
                let longest = cut.take_while(|text| font.width(text) <= width).last();
                assert_eq!(font.fit(text, width), longest.unwrap_or_default());
            }
        }
    }

    #[test]
    fn a_long_sentence_gets_more_lines() {
        let text = "The TV turns off in one minute, because nothing is connected.";
        assert_eq!(BODY.lines(text, 5000, 3), [text]);
        let lines = BODY.lines(text, 600, 3);
        assert!(lines.len() == 2 && lines.iter().all(|line| BODY.width(line) <= 600));
        assert_eq!(lines.join(" "), text);
        // Nothing disappears without a sign of it.
        let lines = BODY.lines(text, 300, 2);
        assert!(lines.len() == 2 && lines[1].ends_with(CUT) && !lines[0].ends_with(CUT));
        let lines = BODY.lines("a Donaudampfschiff b", 100, 9);
        assert!(lines.len() == 3 && lines[1].starts_with("Do") && lines[1].ends_with(CUT));
        assert!(BODY.lines("  ", 40, 1).is_empty());
    }

    #[test]
    fn a_clip_cuts_letters() {
        let clip = Area::new(110, 280, 30, 15);
        let mut canvas = Canvas::new();
        canvas.within(clip, |canvas| {
            canvas.text(&TITLE, 90, 300, 0xffff_ffff, "HDMI");
        });
        for (y, columns) in canvas.take_changes().each() {
            assert!((280..295).contains(&y) && columns.start >= 110 && columns.end <= 140);
        }
    }
}
