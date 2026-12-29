// SPDX-License-Identifier: GPL-2.0-or-later
//! The intro, the recap and the credits of a film, if Jellyfin knows them.
//!
//! The server only stores these parts. A plugin has to find them, and without one its list is empty.
//! Then the names of the chapters have to do, see `library::skips`. Nobody waits long for this,
//! because the film plays without it.
use super::*;
use crate::library::skips::{named, useful};
use lumo_line::player::skip::{Part, Skip};

/// The page of a film waits for this answer.
const PATIENCE: Duration = Duration::from_secs(2);

impl Active {
    pub(super) fn skips(&self, title: &Title, until: Instant) -> Vec<Skip> {
        let path = format!("/MediaSegments/{}", title.item.id);
        let until = until.min(Instant::now() + PATIENCE);
        let answer = self.client.json(&path, None, until).unwrap_or_default();
        let known = useful(read(&answer), title.item.length);
        match known.is_empty() {
            true => useful(named(&title.marks), title.item.length),
            false => known,
        }
    }
}

fn read(answer: &Value) -> Vec<Skip> {
    let list = answer["Items"].as_array().into_iter().flatten();
    let skip = |data: &Value| {
        let part = match data["Type"].as_str()? {
            "Intro" => Part::Intro,
            "Recap" => Part::Recap,
            "Outro" => Part::Credits,
            // A preview or an advertisement. No server here has had one.
            _ => return None,
        };
        let time = |name: &str| data[name].as_u64().map(|t| Duration::from_micros(t / 10));
        let (from, to) = (time("StartTicks")?, time("EndTicks")?);
        Some(Skip { part, from, to })
    };
    list.filter_map(skip).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_has_other_words_for_them() {
        let one =
            |kind: &str| json!({"Type":kind,"StartTicks":480_000_000,"EndTicks":1_100_400_000});
        let list =
            json!({"Items":[one("Intro"), one("Commercial"), one("Outro"), {"Type":"Recap"}]});
        let skips = read(&list);
        let parts: Vec<_> = skips.iter().map(|skip| skip.part).collect();
        assert_eq!(parts, [Part::Intro, Part::Credits]);
        let times = [skips[0].from, skips[0].to].map(|time| time.as_millis());
        assert_eq!(times, [48_000, 110_040]);
        assert!(read(&Value::Null).is_empty());
    }
}
