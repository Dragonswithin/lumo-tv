// SPDX-License-Identifier: GPL-2.0-or-later
//! What the decoder gets of a film, for the panel that Info shows over it.
//!
//! The player reads it from the headers of the pictures and the sound that it sends to the TV, never from what a
//! library says about the file. So a film that the server makes smaller and without HDR has its new form here.
//! It comes with the film as `"format":"3840x2160 hdr10 hevc 24/s eac3 6ch original"`. Every word says by itself
//! what it is. What the player does not know is not there, and the base ignores a word that it does not know.
//! `heading` is the same in all languages. The base puts the rest into words.
use crate::cast::{sound, video};

/// What the picture is made for, as the TV's decoder takes it from the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Sdr,
    Hdr10,
    Hlg,
}

impl Range {
    const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Sdr, "sdr", "SDR"),
        (Self::Hdr10, "hdr10", "HDR10"),
        (Self::Hlg, "hlg", "HLG"),
    ];
}

/// What the server did with the film.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Original,
    /// The picture is that of the file, and the sound is not.
    NewSound,
    /// The picture is a new one.
    Converted,
}

impl Way {
    const ALL: [(Self, &'static str); 3] = [
        (Self::Original, "original"),
        (Self::NewSound, "new-sound"),
        (Self::Converted, "converted"),
    ];
}

const PICTURES: [(video::Code, &str, &str); 4] = [
    (video::Code::H264, "h264", "H.264"),
    (video::Code::Hevc, "hevc", "HEVC"),
    (video::Code::Vp9, "vp9", "VP9"),
    (video::Code::Vp8, "vp8", "VP8"),
];
const SOUNDS: [(sound::Code, &str, &str); 3] = [
    (sound::Code::Aac, "aac", "AAC"),
    (sound::Code::DolbyDigital, "ac3", "Dolby Digital"),
    (sound::Code::DolbyDigitalPlus, "eac3", "Dolby Digital Plus"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Format {
    /// As the picture looks with square dots.
    pub size: Option<[u16; 2]>,
    pub range: Option<Range>,
    pub picture: Option<video::Code>,
    /// Pictures per second as a whole number, so 24 also stands for 23.976.
    pub rate: Option<u8>,
    pub sound: Option<sound::Code>,
    pub channels: Option<u8>,
    pub way: Option<Way>,
}

/// How people call a picture of this size, or nothing for a small one. A wide film has fewer rows, and one from a
/// phone can stand upright.
pub fn size_name(width: u32, height: u32) -> Option<&'static str> {
    let long = width.max(height);
    let short = width.min(height);
    match long.max(short.saturating_mul(16) / 9) {
        3200.. => Some("4K"),
        2240.. => Some("1440p"),
        1600.. => Some("1080p"),
        1200.. => Some("720p"),
        _ => None,
    }
}

impl Format {
    pub(super) fn write(&self) -> String {
        let mut words = Vec::new();
        words.extend(self.size.map(|[width, height]| format!("{width}x{height}")));
        let range = Range::ALL
            .iter()
            .find(|(range, ..)| Some(*range) == self.range);
        words.extend(range.map(|(_, word, _)| word.to_string()));
        let picture = PICTURES
            .iter()
            .find(|(code, ..)| Some(*code) == self.picture);
        words.extend(picture.map(|(_, word, _)| word.to_string()));
        words.extend(self.rate.map(|rate| format!("{rate}/s")));
        let sound = SOUNDS.iter().find(|(code, ..)| Some(*code) == self.sound);
        words.extend(sound.map(|(_, word, _)| word.to_string()));
        words.extend(self.channels.map(|count| format!("{count}ch")));
        let way = Way::ALL.iter().find(|(way, _)| Some(*way) == self.way);
        words.extend(way.map(|(_, word)| word.to_string()));
        words.join(" ")
    }

    pub(super) fn read(text: &str) -> Self {
        let mut format = Self::default();
        for word in text.split(' ').take(16) {
            let count = |end: &str| word.strip_suffix(end)?.parse().ok().filter(|n| *n != 0);
            if let Some((range, ..)) = Range::ALL.iter().find(|(_, known, _)| *known == word) {
                format.range = Some(*range);
            } else if let Some((code, ..)) = PICTURES.iter().find(|(_, known, _)| *known == word) {
                format.picture = Some(*code);
            } else if let Some((code, ..)) = SOUNDS.iter().find(|(_, known, _)| *known == word) {
                format.sound = Some(*code);
            } else if let Some((way, _)) = Way::ALL.iter().find(|(_, known)| *known == word) {
                format.way = Some(*way);
            } else if let Some(rate) = count("/s") {
                format.rate = Some(rate);
            } else if let Some(channels) = count("ch") {
                format.channels = Some(channels);
            } else if let Some((width, height)) = word.split_once('x')
                && let (Ok(width @ 1..), Ok(height @ 1..)) = (width.parse(), height.parse())
            {
                format.size = Some([width, height]);
            }
        }
        format
    }

    /// Such as `4K HDR10` or `1080p SDR`. A small picture has its number of rows. `None` while nobody knows the size.
    pub fn heading(&self) -> Option<String> {
        let [width, height] = self.size?.map(u32::from);
        let size =
            size_name(width, height).map_or_else(|| format!("{}p", width.min(height)), Into::into);
        let range = Range::ALL
            .iter()
            .find(|(range, ..)| Some(*range) == self.range);
        Some(match range {
            Some((.., name)) => format!("{size} {name}"),
            None => size,
        })
    }

    pub fn picture_name(&self) -> Option<&'static str> {
        let found = PICTURES
            .iter()
            .find(|(code, ..)| Some(*code) == self.picture);
        found.map(|(.., name)| *name)
    }

    pub fn sound_name(&self) -> Option<&'static str> {
        let found = SOUNDS.iter().find(|(code, ..)| Some(*code) == self.sound);
        found.map(|(.., name)| *name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_arrives_as_it_was_and_an_unknown_word_costs_nothing() {
        let whole = Format {
            size: Some([3840, 1606]),
            range: Some(Range::Hdr10),
            picture: Some(video::Code::Hevc),
            rate: Some(24),
            sound: Some(sound::Code::DolbyDigitalPlus),
            channels: Some(6),
            way: Some(Way::Original),
        };
        assert_eq!(whole.write(), "3840x1606 hdr10 hevc 24/s eac3 6ch original");
        assert_eq!(Format::read(&whole.write()), whole);
        let odd = "0x9 hdr99 300/s -1ch 0/s x 1920x1080 sdr ch";
        let some = Format::read(odd);
        assert_eq!(some.write(), "1920x1080 sdr");
        assert_eq!(Format::read(""), Format::default());
        for (range, word, _) in Range::ALL {
            assert_eq!(Format::read(word).range, Some(range));
        }
        for (way, word) in Way::ALL {
            assert_eq!(Format::read(word).way, Some(way));
        }
        for (code, word, name) in PICTURES {
            let format = Format::read(word);
            assert_eq!(
                (format.picture, format.picture_name()),
                (Some(code), Some(name))
            );
        }
        for (code, word, name) in SOUNDS {
            let format = Format::read(word);
            assert_eq!(
                (format.sound, format.sound_name()),
                (Some(code), Some(name))
            );
        }
    }

    #[test]
    fn the_heading_names_size_and_range() {
        let of = |text: &str| Format::read(text).heading();
        for (text, words) in [
            ("3840x1606 hdr10", "4K HDR10"),
            ("2560x1440 hlg", "1440p HLG"),
            ("1920x804 sdr", "1080p SDR"),
            // From a phone.
            ("1080x1920 sdr", "1080p SDR"),
            ("960x720 sdr", "720p SDR"),
            ("1024x576 sdr", "576p SDR"),
            ("3840x2160", "4K"),
        ] {
            assert_eq!(of(text).as_deref(), Some(words), "{text}");
        }
        assert_eq!(of("hdr10 hevc 24/s"), None);
    }
}
