// SPDX-License-Identifier: GPL-2.0-or-later
//! Subtitles as SubRip, and which of them belong on the screen at a place in the film.
//!
//! The text comes from a stranger's file. So nothing in it is an error: what has no time is left
//! out, marks for italics and colors go away, and lines get so short that the base has room for
//! them, see `lumo_line::player`.
use lumo_line::player::{LETTERS, LINES};
use std::time::Duration;

/// More are left out. A long film has two thousand.
const MOST: usize = 20_000;
/// Long position tags are possible, but a line many times the width of
/// three subtitle rows is never useful. Bound work on malformed marks.
const INPUT_LINE: usize = 4096;

#[derive(Debug, PartialEq, Eq)]
struct Cue {
    from: Duration,
    to: Duration,
    lines: Vec<String>,
}

/// In the order of their beginnings.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Subtitles(Vec<Cue>);

impl Subtitles {
    pub fn read(text: &str) -> Self {
        let mut cues: Vec<Cue> = Vec::new();
        let mut is_open = false;
        let text = text.trim_start_matches('\u{feff}');
        let lines = text.lines().filter(|line| line.len() <= INPUT_LINE);
        let mut lines = lines.map(str::trim).peekable();
        while let Some(line) = lines.next() {
            if let Some((from, to)) = times(line) {
                if cues.len() == MOST {
                    break;
                }
                is_open = true;
                let lines = Vec::new();
                cues.push(Cue { from, to, lines });
            } else if line.is_empty() {
                // What comes next is the number of another one.
                is_open = false;
            } else if line.bytes().all(|b| b.is_ascii_digit())
                && lines.peek().is_some_and(|next| times(next).is_some())
            {
                // Some files have no empty line before that number.
            } else if let Some(cue) = cues.last_mut().filter(|_| is_open) {
                cue.lines.extend(short(&plain(line)));
                cue.lines.drain(..cue.lines.len().saturating_sub(LINES));
            }
        }
        cues.retain(|cue| cue.from < cue.to && !cue.lines.is_empty());
        cues.sort_by_key(|cue| cue.from);
        Self(cues)
    }

    pub(crate) fn has_words(&self) -> bool {
        !self.0.is_empty()
    }

    /// The lines at this place, and the place where that changes if the film goes on.
    pub fn at(&self, position: Duration) -> (Vec<String>, Option<Duration>) {
        let begun = self.0.partition_point(|cue| cue.from <= position);
        let now = self.0[..begun].iter().filter(|cue| position < cue.to);
        let next = self.0.get(begun).map(|cue| cue.from);
        let change = now.clone().map(|cue| cue.to).chain(next).min();
        // Two people at once have a cue each. The newer one stands below.
        let mut lines: Vec<_> = now
            .rev()
            .flat_map(|cue| cue.lines.iter().rev())
            .take(LINES)
            .cloned()
            .collect();
        lines.reverse();
        (lines, change)
    }
}

/// `00:01:02,500 --> 00:01:04,000`. Something about the place on the screen can follow.
fn times(line: &str) -> Option<(Duration, Duration)> {
    let (from, to) = line.split_once("-->")?;
    let to = to.split_whitespace().next()?;
    Some((time(from.trim())?, time(to)?))
}

fn time(text: &str) -> Option<Duration> {
    let (clock, part) = text.split_once([',', '.']).unwrap_or((text, "0"));
    let mut seconds = 0_u64;
    for number in clock.split(':') {
        let number = number.parse::<u32>().ok()?;
        seconds = seconds.checked_mul(60)?.checked_add(number.into())?;
    }
    // Tenths and hundredths are there, too.
    let part = format!("{part:0<3}");
    let part = part.get(..3)?.parse::<u16>().ok()?;
    Some(Duration::from_secs(seconds) + Duration::from_millis(part.into()))
}

/// The sign that has this name in the text after `&`, such as `amp;` or `#39;`, and what follows.
fn named(text: &str) -> Option<(char, &str)> {
    // The longest is that of the last letter there is, `#x10ffff`.
    let end = text.bytes().take(9).position(|b| b == b';')?;
    let sign = match &text[..end] {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "shy" => '\u{ad}',
        "lrm" => '\u{200e}',
        "rlm" => '\u{200f}',
        name => {
            let number = name.strip_prefix('#')?;
            let (digits, radix) = match number.strip_prefix(['x', 'X']) {
                Some(digits) => (digits, 16),
                None => (number, 10),
            };
            char::from_u32(u32::from_str_radix(digits, radix).ok()?)?
        }
    };
    Some((sign, &text[end + 1..]))
}

/// The words without marks such as `<i>`, `</font>` and `{\an8}`, and without signs that nobody can
/// see. The base has no letters for a few signs that look like others.
fn plain(line: &str) -> String {
    let mut text = String::new();
    let mut rest = line;
    while let Some(letter) = rest.chars().next() {
        let after = &rest[letter.len_utf8()..];
        let is_mark = match letter {
            '<' => after.starts_with(|c: char| c == '/' || c.is_ascii_alphabetic()),
            '{' => after.starts_with('\\'),
            _ => false,
        };
        let end = if letter == '<' { '>' } else { '}' };
        if is_mark && let Some(end) = after.find(end) {
            rest = &after[end + 1..];
            continue;
        }
        // Not before the marks, or `&lt;i&gt;` would be one.
        let (letter, after) = match letter {
            '&' => named(after).unwrap_or((letter, after)),
            // A space where no line may end. The server leaves it in the text of an ASS file.
            '\\' if after.starts_with('h') => (' ', &after[1..]),
            _ => (letter, after),
        };
        match letter {
            '\u{2010}' | '\u{2011}' => text.push('-'),
            '\u{2015}' => text.push('—'),
            '\t' | '\u{a0}' | '\u{2002}'..='\u{200a}' | '\u{202f}' => text.push(' '),
            '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' => {}
            '\u{2060}'..='\u{2069}' | '\u{feff}' => {}
            _ if letter.is_control() => {}
            _ => text.push(letter),
        }
        rest = after;
    }
    text.trim().into()
}

/// A line in parts of at most `LETTERS`, between two words if that is possible.
fn short(line: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in line.split_whitespace() {
        let mut word = word;
        if let Some(last) = lines.last_mut()
            && last.chars().count() + 1 + word.chars().count() <= LETTERS
        {
            last.push(' ');
            last.push_str(word);
            continue;
        }
        while let Some((end, _)) = word.char_indices().nth(LETTERS) {
            lines.push(word[..end].into());
            word = &word[end..];
        }
        lines.push(word.into());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\u{feff}1\r\n00:00:01,000 --> 00:00:03,500\r\n<i>Where were you?</i>\r\n\
        At the harbor.\r\n\r\n2\r\n00:00:05,000 --> 00:00:07,000 X1:40 X2:600\r\n\
        {\\an8}The <font color=\"#ffff00\">last</font> ferry, 2 < 3\r\n\r\n";

    fn at(subtitles: &Subtitles, ms: u64) -> (Vec<String>, Option<u64>) {
        let (lines, change) = subtitles.at(Duration::from_millis(ms));
        (lines, change.map(|change| change.as_millis() as u64))
    }

    #[test]
    fn a_line_is_there_for_its_time() {
        let subtitles = Subtitles::read(FILE);
        let first: Vec<String> = vec!["Where were you?".into(), "At the harbor.".into()];
        let second: Vec<String> = vec!["The last ferry, 2 < 3".into()];
        for (ms, lines, change) in [
            (0, vec![], Some(1_000)),
            (999, vec![], Some(1_000)),
            (1_000, first.clone(), Some(3_500)),
            (3_499, first, Some(3_500)),
            (3_500, vec![], Some(5_000)),
            (5_000, second, Some(7_000)),
            (7_000, vec![], None),
            (9_000_000, vec![], None),
        ] {
            assert_eq!(at(&subtitles, ms), (lines, change), "{ms}");
        }
    }

    #[test]
    fn two_at_once_stand_one_below_the_other() {
        let text = "00:00:04,000 --> 00:00:06,000\nB\n\n\
            00:00:01,000 --> 00:00:05,000\nA\n\n00:00:04,500 --> 00:00:05,500\nC\nD\n";
        let subtitles = Subtitles::read(text);
        assert_eq!(
            at(&subtitles, 4_200),
            (vec!["A".into(), "B".into()], Some(4_500))
        );
        // There is room for three.
        let three = ["B", "C", "D"].map(String::from).to_vec();
        assert_eq!(at(&subtitles, 4_700), (three.clone(), Some(5_000)));
        assert_eq!(at(&subtitles, 5_200), (three, Some(5_500)));
    }

    #[test]
    fn the_number_of_the_next_one_is_no_text() {
        let text = "1\n00:00:01,000 --> 00:00:02,000\nA\nB\nC\n2\n00:00:03,000 --> 00:00:04,000\n\
            42\n3\r\n00:00:05,000 --> 00:00:06,000\n1984\n\n4\n00:00:07,000 --> 00:00:08,000\n7";
        let subtitles = Subtitles::read(text);
        let lines = |ms| at(&subtitles, ms).0;
        assert_eq!(lines(1_000), ["A", "B", "C"]);
        // Somebody can say a number.
        assert_eq!(lines(3_000), ["42"]);
        assert_eq!(lines(5_000), ["1984"]);
        assert_eq!(lines(7_000), ["7"]);
    }

    #[test]
    fn times_come_in_many_forms() {
        for (text, ms) in [
            ("00:01:02,500", 62_500),
            ("0:01:02.5", 62_500),
            ("01:02,05", 62_050),
            ("100:00:00,000", 360_000_000),
            ("7", 7_000),
        ] {
            assert_eq!(time(text), Some(Duration::from_millis(ms)), "{text}");
        }
        for wrong in [
            "",
            "x",
            "1:-2:3,0",
            "00:00:01,x",
            "99999999999:0:0",
            "1:2:3,é",
        ] {
            assert_eq!(time(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_strange_file_is_no_reason_to_stop() {
        let long = "word ".repeat(40);
        let text = format!(
            "no time\n\n00:00:09,000 --> 00:00:08,000\nbackwards\n\n00:00:01,000 --> 00:00:02,000\n\n\
             left over\n00:00:03,000 --> 00:00:04,000\n<b>\n{long}\n{}\n00:00:05,000 --> x\nlast",
            "x".repeat(100)
        );
        let subtitles = Subtitles::read(&text);
        let (lines, _) = at(&subtitles, 3_000);
        assert_eq!(lines.len(), LINES);
        assert!(lines.iter().all(|line| line.chars().count() <= LETTERS));
        // The last time is none, so it is a line like any other.
        assert_eq!(lines[2], "last");
        assert_eq!(subtitles.0.len(), 1);
        assert_eq!(Subtitles::read(""), Subtitles::default());
        assert_eq!(plain("a\u{200b}b\u{2011}c<i"), "ab-c<i");
    }

    #[test]
    fn signs_with_a_name_become_the_sign() {
        for (line, text) in [
            ("Salt &amp; Smoke", "Salt & Smoke"),
            (
                "&quot;I&#39;m&#x2019;s&quot;&nbsp;&apos;",
                "\"I'm\u{2019}s\" '",
            ),
            // Somebody wants to see these. Marks are gone before.
            ("<b>&lt;i&gt;</b>", "<i>"),
            ("&amp;lt;", "&lt;"),
            // The server leaves this space of an ASS file.
            ("second\\hline", "second line"),
            // What is no name stays.
            (
                "R&B; you & me; &; &#; &#xzz; &#x110000; &",
                "R&B; you & me; &; &#; &#xzz; &#x110000; &",
            ),
            (
                "caf\u{e9} &caf\u{e9}\u{e9}\u{e9}\u{e9}\u{e9};",
                "caf\u{e9} &caf\u{e9}\u{e9}\u{e9}\u{e9}\u{e9};",
            ),
            // Nobody can see these, however they are written.
            ("a&#x202e;b&lrm;c&#0;&#10;d&shy;e", "abcde"),
        ] {
            assert_eq!(plain(line), text, "{line}");
        }
    }

    #[test]
    fn long_or_hidden_text_cannot_grow_one_cue() {
        let odd = "<a".repeat(INPUT_LINE);
        let many = "gone\n".repeat(1000);
        let text = format!("\u{feff}1 --> 3\n{many}{odd}\nA\0\nB\u{202e}\nC");
        let titles = Subtitles::read(&text);
        assert_eq!(titles.0[0].lines, ["A", "B", "C"]);
        assert_eq!(at(&titles, 1000).1, Some(3000));
    }

    #[test]
    fn the_sample_has_some() {
        use crate::library::Library;
        let mut sample = crate::sample::Sample::default();
        let blue = sample.search("Blue").unwrap().remove(0).id;
        let text = sample.subtitles(&blue, 3).unwrap();
        let (lines, change) = at(&Subtitles::read(&text), 43 * 60_000);
        assert_eq!(lines, ["From 00:43:00", "until 00:43:04"]);
        assert_eq!(change, Some(43 * 60_000 + 4_000));
        assert!(sample.subtitles(&blue, 1).is_err(), "that is sound");
    }
}
