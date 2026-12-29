// SPDX-License-Identifier: GPL-2.0-or-later
//! The poster of a title, the cover of an album or a photo, on its way from the player to the base.
//!
//! A row of a page and a song can have the name of a picture. The base asks for one on the connection
//! of the visit, with `{"look":"NAME"}`, when somebody can see where it belongs. It asks for the next
//! one after the answer. The answer has a connection of its own to the socket `DOOR`, which is there
//! during a visit, because the other one waits for the base after each line.
//!
//! The player reads the file of the server, which can be damaged or worse. The base gets only plain
//! colors, of no more than `MOST` beside a list. A photo for the whole screen has a name of its own, see
//! `page::Value::Photo`, and is no larger than `WHOLE`. An answer without any colors says that there is
//! no picture, so that the base does not ask again.
//!
//! On the wire: the length of the name in one byte, the width and the height in two bytes each with
//! the low one first, the name, and then red, green and blue of each point, row by row.
use crate::hub::valid;
use crate::json::Value as Json;
use crate::page::Fields;
use std::io::{ErrorKind, Read, Result, Write};

/// Not with the beginning of `player::DOOR`, by which a release knows the version of the player.
pub const DOOR: &str = "/tmp/lumo-base/posters.sock";
/// The room for a picture on the screen. A poster is as high as this, and a photo as wide.
pub const MOST: [u16; 2] = [784, 440];
/// The whole screen, for a photo.
pub const WHOLE: [u16; 2] = [1920, 1080];
const HEADER: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Art {
    pub name: String,
    pub size: [u16; 2],
    /// Three bytes for each point.
    pub colors: Vec<u8>,
}

/// How many bytes the colors take. `None` if it is more than there is room for.
fn length([width, height]: [u16; 2]) -> Option<usize> {
    let fits = width <= WHOLE[0] && height <= WHOLE[1] && (width == 0) == (height == 0);
    fits.then(|| usize::from(width) * usize::from(height) * 3)
}

impl Art {
    /// The answer if there is no picture with this name, or none that anybody can read.
    pub fn none(name: &str) -> Self {
        Self {
            name: name.into(),
            size: [0; 2],
            colors: Vec::new(),
        }
    }

    pub fn is_none(&self) -> bool {
        self.colors.is_empty()
    }

    /// Whether there is room for it. That is not the same for each name.
    pub fn fits(&self, room: [u16; 2]) -> bool {
        self.size.iter().zip(room).all(|(way, most)| *way <= most)
    }

    pub fn write(&self, mut to: impl Write) -> Result<()> {
        if !valid(&self.name) || length(self.size) != Some(self.colors.len()) {
            return Err(ErrorKind::InvalidInput.into());
        }
        let mut head = vec![self.name.len() as u8];
        head.extend(self.size.iter().flat_map(|way| way.to_le_bytes()));
        head.extend(self.name.as_bytes());
        to.write_all(&head)?;
        to.write_all(&self.colors)
    }

    /// The base trusts nothing. Everything has to be there and nothing more is read.
    pub fn read(mut from: impl Read) -> Result<Self> {
        let mut head = [0; HEADER];
        from.read_exact(&mut head)?;
        let [name, size @ ..] = head;
        let size = [[size[0], size[1]], [size[2], size[3]]].map(u16::from_le_bytes);
        let length = length(size).ok_or(ErrorKind::InvalidData)?;
        let mut text = vec![0; name.into()];
        from.read_exact(&mut text)?;
        let name = String::from_utf8(text).ok().filter(|name| valid(name));
        let name = name.ok_or(ErrorKind::InvalidData)?;
        let mut colors = vec![0; length];
        from.read_exact(&mut colors)?;
        Ok(Self { name, size, colors })
    }
}

/// The line that asks for a picture.
pub fn look(name: &str) -> String {
    Json::Object(vec![("look", name.into())]).to_string()
}

/// `None` if the line is something else.
pub fn read_look(line: &str) -> Option<String> {
    let fields = Fields::read(line)?;
    let name = fields.text("look").filter(|name| valid(name));
    name.map(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_arrives_as_it_was_sent() {
        let art = Art {
            name: "0a1b".into(),
            size: [2, 3],
            colors: (0..18).collect(),
        };
        let mut sent = Vec::new();
        art.write(&mut sent).unwrap();
        assert_eq!(sent.len(), HEADER + 4 + 18);
        assert_eq!(Art::read(&*sent).unwrap(), art);
        for part in 0..sent.len() {
            assert!(Art::read(&sent[..part]).is_err());
        }
        let mut none = Vec::new();
        Art::none("x").write(&mut none).unwrap();
        assert!(Art::read(&*none).unwrap().is_none());
    }

    #[test]
    fn nothing_larger_than_its_room_and_no_other_name() {
        let [width, height] = WHOLE;
        let head = |name: &str, size: [u16; 2]| {
            let mut head = vec![name.len() as u8];
            head.extend(size.iter().flat_map(|way| way.to_le_bytes()));
            head.extend(name.as_bytes());
            head.resize(7 * 1024 * 1024, 7);
            Art::read(&*head).is_ok()
        };
        assert!(head("a", WHOLE) && head("a", [1, 1]));
        let poster = |size| Art {
            size,
            ..Art::none("a")
        };
        assert!(poster(MOST).fits(MOST) && poster([0; 2]).fits(MOST));
        assert!(!poster([MOST[0], MOST[1] + 1]).fits(MOST) && poster(WHOLE).fits(WHOLE));
        for size in [
            [width + 1, 1],
            [1, height + 1],
            [0, 4],
            [4, 0],
            [u16::MAX; 2],
        ] {
            assert!(!head("a", size), "{size:?}");
        }
        for name in ["", "../a", "A", "\u{e9}"] {
            assert!(!head(name, [1, 1]), "{name:?}");
        }
        let art = |size, count| Art {
            name: "a".into(),
            size,
            colors: vec![0; count],
        };
        let mut out = Vec::new();
        assert!(art([2, 2], 11).write(&mut out).is_err());
        assert!(
            art([width + 1, 1], 3 * (usize::from(width) + 1))
                .write(&mut out)
                .is_err()
        );
        assert!(out.is_empty());
    }

    #[test]
    fn the_question_is_no_order() {
        assert_eq!(read_look(&look("0a1b")).as_deref(), Some("0a1b"));
        assert_eq!(read_look(&look("../x")), None);
        assert_eq!(read_look("{\"order\":\"play\"}"), None);
        assert_eq!(super::super::Order::read(&look("a")), None);
    }
}
