// SPDX-License-Identifier: GPL-2.0-or-later
//! Which parts of a film are worth a key that jumps over them.
//!
//! A server can know them, or the file has a chapter with such a name. `useful` has the rules for both.
//! The base shows the offer, see `lumo_line::player::skip`.
use super::Mark;
use lumo_line::player::skip::{MOST, Part, Skip};
use std::time::Duration;

/// A jump takes a second or two by itself.
const LEAST: Duration = Duration::from_secs(5);
/// What has to be left after it. Credits at the end lead nowhere, and Back is the way out of them.
const REST: Duration = Duration::from_secs(5);
/// A name is only a guess. An opening of ten minutes is the first scene and no intro.
const LONGEST: Duration = Duration::from_secs(180);

/// In their order. `length` is zero if nobody knows it.
pub fn useful(mut skips: Vec<Skip>, length: Duration) -> Vec<Skip> {
    skips.retain(|skip| {
        let is_worth_it = skip.from + LEAST <= skip.to;
        is_worth_it && (length.is_zero() || skip.to + REST <= length)
    });
    skips.sort_by_key(|skip| skip.from);
    skips.truncate(MOST);
    skips
}

/// Those that the chapters have by their names. The next chapter is where the film goes on.
pub fn named(marks: &[Mark]) -> Vec<Skip> {
    let pairs = marks.iter().zip(marks.iter().skip(1));
    let skips = pairs.filter_map(|((from, name), (to, _))| {
        let part = part(name.as_deref()?)?;
        let (from, to) = (*from, *to);
        let is_scene = part != Part::Credits && to.saturating_sub(from) > LONGEST;
        (!is_scene).then_some(Skip { part, from, to })
    });
    skips.collect()
}

fn part(name: &str) -> Option<Part> {
    Some(match name.trim().to_lowercase().as_str() {
        "intro" | "opening" | "opening credits" | "opening titles" | "op" | "title sequence" => {
            Part::Intro
        }
        "recap" | "previously" | "previously on" => Part::Recap,
        // Not "ending", because that can be the one of the story.
        "credits" | "end credits" | "closing credits" | "outro" | "ed" => Part::Credits,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn second(number: u64) -> Duration {
        Duration::from_secs(number)
    }

    fn skip(part: Part, from: u64, to: u64) -> Skip {
        let (from, to) = (second(from), second(to));
        Skip { part, from, to }
    }

    #[test]
    fn chapters_with_such_a_name_can_be_left_out() {
        let marks = |all: &[(u64, &str)]| -> Vec<Mark> {
            let mark = |(at, name): &(u64, &str)| (second(*at), Some((*name).into()));
            all.iter().map(mark).collect()
        };
        let episode = marks(&[
            (0, "Recap"),
            (40, " OPENING "),
            (130, "Part 1"),
            (1_300, "End Credits"),
            (1_390, "One More Thing"),
        ]);
        let expected = [
            skip(Part::Recap, 0, 40),
            skip(Part::Intro, 40, 130),
            skip(Part::Credits, 1_300, 1_390),
        ];
        assert_eq!(named(&episode), expected);
        // The first scene of a film, and credits at its end.
        let film = marks(&[(0, "Opening"), (600, "Harbor"), (5_000, "Credits")]);
        assert!(named(&film).is_empty());
        assert!(named(&[(second(0), None), (second(90), None)]).is_empty());
    }

    #[test]
    fn only_what_leads_somewhere_is_worth_a_key() {
        let intro = skip(Part::Intro, 40, 130);
        let credits = skip(Part::Credits, 1_300, 1_396);
        let odd = [
            skip(Part::Recap, 0, 4),
            skip(Part::Intro, 9, 3),
            credits,
            intro,
        ];
        assert_eq!(useful(odd.into(), second(1_400)), [intro]);
        assert_eq!(useful(odd.into(), second(1_401)), [intro, credits]);
        assert_eq!(useful(odd.into(), Duration::ZERO), [intro, credits]);
        assert_eq!(useful(vec![intro; 40], Duration::ZERO).len(), MOST);
    }
}
