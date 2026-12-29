// SPDX-License-Identifier: GPL-2.0-or-later
//! The parts of a film that many people have seen often enough, such as the intro of a series.
//!
//! The player sends them with the film, as `"skips":"intro 48000 110000,credits 5000000 5100000"`:
//! what it is, where it begins and where the film goes on, in milliseconds. The lines between the
//! two are flat, see `json::read`, so this is a text and not a list. The player has left out what
//! is not worth a key. The base knows when the display is in such a part, says so in its own language and
//! answers OK with an ordinary `Order::Seek`. A base that does not know the word ignores it.
use std::time::Duration;

/// A film has one or two of them. The base trusts nothing and reads no more than these.
pub const MOST: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Intro,
    /// What has happened in the episodes before.
    Recap,
    /// Only if something comes after them.
    Credits,
}

impl Part {
    pub const ALL: [Self; 3] = [Self::Intro, Self::Recap, Self::Credits];

    fn word(self) -> &'static str {
        match self {
            Self::Intro => "intro",
            Self::Recap => "recap",
            Self::Credits => "credits",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skip {
    pub part: Part,
    pub from: Duration,
    /// Where the film goes on without it.
    pub to: Duration,
}

impl Skip {
    fn read(text: &str) -> Option<Self> {
        let mut words = text.split(' ');
        let word = words.next()?;
        let part = Part::ALL.into_iter().find(|part| part.word() == word)?;
        let mut time = || words.next()?.parse().ok().map(Duration::from_millis);
        let (from, to) = (time()?, time()?);
        (from < to && words.next().is_none()).then_some(Self { part, from, to })
    }
}

pub(super) fn write(skips: &[Skip]) -> String {
    let one = |skip: &Skip| {
        let [from, to] = [skip.from, skip.to].map(|time| time.as_millis());
        format!("{} {from} {to}", skip.part.word())
    };
    skips.iter().map(one).collect::<Vec<_>>().join(",")
}

/// Those that make sense. Another one next to them costs nothing.
pub(super) fn read(text: &str) -> Vec<Skip> {
    text.split(',').take(MOST).filter_map(Skip::read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_arrive_as_they_were_and_nonsense_does_not() {
        let time = Duration::from_millis;
        let all = Part::ALL.map(|part| Skip {
            part,
            from: time(48_000),
            to: time(110_040),
        });
        assert_eq!(read(&write(&all)), all);
        assert_eq!(write(&all[..1]), "intro 48000 110040");
        let odd = "intro 5 5,intro 9 5,song 1 2,intro 1,intro 1 2 3,intro -1 2,,recap 1 2";
        assert_eq!(write(&read(odd)), "recap 1 2");
        assert!(read("").is_empty());
        assert_eq!(read(&"intro 1 2,".repeat(99)).len(), MOST);
    }
}
