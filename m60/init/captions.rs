// SPDX-License-Identifier: GPL-2.0-or-later
//! A bounded subset of SubRip for the short lab films. Render plain
//! text against video timestamps without changing the encoded video.
use crate::media;
use std::time::Duration;

pub const LIMIT: usize = 512 * 1024;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    #[default]
    Off,
    Standard,
    Large,
}

impl Size {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Standard,
            Self::Standard => Self::Large,
            Self::Large => Self::Off,
        }
    }
}

struct Cue {
    start: Duration,
    end: Duration,
    text: String,
}

pub struct Track {
    cues: Vec<Cue>,
    pub index: Option<u16>,
}

fn number(field: &str, length: usize, limit: u64) -> Option<u64> {
    if field.len() != length || !field.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    field.parse::<u64>().ok().filter(|v| *v < limit)
}

fn time(raw: &str) -> Option<Duration> {
    let (h, rest) = raw.split_once(':')?;
    let (m, rest) = rest.split_once(':')?;
    let (s, ms) = rest.split_once(',')?;
    let seconds = number(h, 2, 24)? * 3600 + number(m, 2, 60)? * 60 + number(s, 2, 60)?;
    Some(Duration::from_millis(seconds * 1000 + number(ms, 3, 1000)?))
}

impl Track {
    pub fn parse(data: &[u8], index: Option<u16>, timeline: media::Timeline) -> Option<Self> {
        if data.len() > LIMIT {
            return None;
        }
        let data = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(data);
        let body = std::str::from_utf8(data).ok()?.replace("\r\n", "\n");
        let mut cues = Vec::new();
        let mut previous = Duration::ZERO;
        for block in body.trim().split("\n\n") {
            let mut lines = block.lines();
            let number: usize = lines.next()?.parse().ok()?;
            let (start, end) = lines.next()?.split_once(" --> ")?;
            let (start, end) = (time(start)?, time(end)?);
            let text = lines.next()?;
            if number != cues.len() + 1
                || number > 4096
                || start < previous
                || start >= end
                || end > timeline.duration()
                || text.trim().is_empty()
                || text.len() > 32
                || !text.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
                || lines.next().is_some()
            {
                return None;
            }
            previous = end;
            cues.push(Cue {
                start,
                end,
                text: text.to_owned(),
            });
        }
        Some(Self { cues, index })
    }

    pub fn text(&self, frame: usize) -> Option<&str> {
        let position = Duration::from_nanos(frame as u64 * 1_000_000_000 / media::FPS as u64);
        let at = self.cues.partition_point(|cue| cue.end <= position);
        self.cues
            .get(at)
            .filter(|cue| cue.start <= position)
            .map(|cue| cue.text.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_minutes_and_a_late_backward_seek() {
        let timeline = media::Timeline::from_ticks(108_000_000_000).unwrap();
        let text =
            "1\n00:00:59,800 --> 00:01:00,300\nEarly\n\n2\n02:35:04,000 --> 02:35:05,000\nLate\n";
        let track = Track::parse(text.as_bytes(), None, timeline).unwrap();
        assert_eq!(track.text(9304 * media::FPS), Some("Late"));
        assert_eq!(track.text(9305 * media::FPS), None);
        assert_eq!(track.text(60 * media::FPS), Some("Early"));
        for bad in ["03:00:00,001", "00:60:04,000", "00:00:60,000", "02:35:04,3"] {
            let invalid = text.replace("02:35:05,000", bad);
            assert!(Track::parse(invalid.as_bytes(), None, timeline).is_none());
        }
    }

    #[test]
    fn cue_boundaries_gaps_and_backward_seeks() {
        let captions = Track::parse(
            include_bytes!("../ui/first-light.srt"),
            None,
            media::Timeline::CLIP,
        )
        .unwrap();
        assert_eq!(captions.text(0), Some("[Soft chords begin]"));
        for (frame, cue) in [
            (12, "[A high chime rings]"),
            (96, "[A second chime rings]"),
            (180, "[One last chime]"),
        ] {
            assert_eq!(captions.text(frame), Some(cue));
            assert_ne!(captions.text(frame - 1), Some(cue));
        }
        assert_eq!(captions.text(192), None);
        assert_eq!(captions.text(42), None);
        assert_eq!(captions.text(41), Some("[A high chime rings]"));
    }

    #[test]
    fn accept_windows_lines_and_reject_bad_timing_or_unrenderable_text() {
        let valid = "1\r\n00:00:00,000 --> 00:00:01,000\r\n[Music]\r\n";
        let track = Track::parse(valid.as_bytes(), Some(0), media::Timeline::CLIP).unwrap();
        assert_eq!(track.index, Some(0));
        assert_eq!(track.text(23), Some("[Music]"));
        for invalid in [
            valid.replace("01,000", "00,000"),
            valid.replace("01,000", "08,001"),
            valid.replace("Music", "café"),
            valid.replace("Music", "a\nb"),
            valid.replace("Music", &"x".repeat(32)),
            format!("{valid}\r\n2\r\n00:00:00,100 --> 00:00:02,000\r\n[Note]"),
            String::new(),
        ] {
            assert!(Track::parse(invalid.as_bytes(), None, media::Timeline::CLIP).is_none());
        }
        assert!(Track::parse(&vec![b' '; LIMIT + 1], None, media::Timeline::CLIP).is_none());
    }
}
