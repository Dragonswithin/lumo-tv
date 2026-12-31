// SPDX-License-Identifier: GPL-2.0-or-later
//! The same selection serves the title page and the film.
use super::*;
use crate::library::{Item, Kind, Mark, Medium, Track, Wish};
use std::time::Duration;

/// The row that says whether somebody has seen it.
pub(super) const MARK: &str = "mark";
/// The page with the chapters of the title whose name follows.
pub(super) const CHAPTERS: &str = "chapters.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub sound: Option<u32>,
    pub subtitles: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub video_only: bool,
    pub title: Title,
    pub from: Duration,
    pub selected: Selection,
}

impl Start {
    pub fn wish(&self) -> Wish {
        Wish {
            video_only: self.video_only,
            id: self.title.item.id.clone(),
            sound: self.selected.sound,
            from: self.from,
            drawn: self.title.drawn(self.selected.subtitles),
        }
    }
}

#[derive(Default)]
pub(super) struct Languages {
    sound: Option<String>,
    subtitles: Option<String>,
    off: bool,
    /// The last ones that somebody has chosen were drawn. Then those of the next film may be, too.
    drawn: bool,
}

pub(super) struct Details {
    pub title: Title,
    pub selected: Selection,
    /// All files of a film that has several, in their order. The server gives them the same name.
    files: Vec<Item>,
    /// The server has given up on 4K for this film, see `Library::reduced`.
    pub reduced: bool,
}

/// A phone clip can lack a playable copy. Leave its explanation
/// visible until the viewer tries again or goes back to the same tile.
pub(super) fn unavailable(item: &Item, why: &str) -> Page {
    let choice = |id, text, value| {
        Row::new(id, text, value)
            .with_help(why)
            .with_art(item.art.as_deref())
    };
    Page {
        title: words::cut(&item.name, 64),
        about: "Video unavailable".into(),
        summary: String::new(),
        rows: vec![
            choice("back", "Back", Value::Leave),
            choice("retry", "Try Again", Value::Action),
        ],
    }
}

impl Details {
    pub fn new(title: Title, languages: &Languages) -> Self {
        let preferred = |medium, language: &Option<String>| {
            let tracks = title
                .tracks
                .iter()
                .filter(|t| t.medium == medium && words::obstacle(t).is_empty());
            let with = |is_drawn| {
                let language = language.as_ref()?;
                let mut tracks = tracks.clone().filter(|t| t.is_drawn == is_drawn);
                tracks.find(|t| t.language.as_ref() == Some(language))
            };
            let preferred = with(false).or_else(|| with(true).filter(|_| languages.drawn));
            let tracks = tracks.clone().filter(|t| !t.is_drawn);
            preferred
                .or_else(|| tracks.clone().find(|t| t.is_usual))
                .or_else(|| {
                    (medium == Medium::Sound)
                        .then(|| tracks.clone().next())
                        .flatten()
                })
                .map(|t| t.number)
        };
        let selected = Selection {
            sound: preferred(Medium::Sound, &languages.sound),
            subtitles: if languages.off {
                None
            } else {
                preferred(Medium::Subtitles, &languages.subtitles)
            },
        };
        let mut files = title.parts.clone();
        if !files.is_empty() {
            files.insert(0, title.item.clone());
        }
        Self {
            title,
            selected,
            files,
            reduced: false,
        }
    }

    /// The same for the page after this one. Only the first file names the others, so another one
    /// has them from here.
    pub fn after(title: Title, languages: &Languages, before: Option<Self>) -> Self {
        let mut details = Self::new(title, languages);
        let is_it = |file: &Item| file.id == details.title.item.id;
        if details.files.is_empty()
            && let Some(before) = before.filter(|before| before.files.iter().any(is_it))
        {
            details.files = before.files;
        }
        details
    }

    /// Which of its files this is, counted from one, and how many there are.
    fn part(&self) -> Option<(usize, usize)> {
        let is_it = |file: &Item| file.id == self.title.item.id;
        let at = self.files.iter().position(is_it)?;
        Some((at + 1, self.files.len()))
    }

    /// Every file of the film, also if this is one in the middle.
    pub fn items_mut(&mut self) -> impl Iterator<Item = &mut Item> {
        [&mut self.title.item].into_iter().chain(&mut self.files)
    }

    pub fn names(&self) -> Vec<String> {
        match &self.files[..] {
            [] => vec![self.title.item.id.clone()],
            files => files.iter().map(|file| file.id.clone()).collect(),
        }
    }

    /// Whether somebody has seen all of it and has not begun again.
    pub fn is_seen(&self) -> bool {
        let is_over = |item: &Item| item.is_seen && item.position.is_zero();
        match &self.files[..] {
            [] => is_over(&self.title.item),
            files => files.iter().all(is_over),
        }
    }

    pub fn start(&self, from: Duration) -> Effect {
        self.play(from, false)
    }

    pub fn play(&self, from: Duration, video_only: bool) -> Effect {
        Effect::Play(Box::new(Start {
            video_only: video_only || self.title.only_picture,
            title: self.title.clone(),
            from,
            selected: self.selected,
        }))
    }

    pub fn resume(&self) -> Effect {
        self.start(self.title.item.position)
    }

    /// Where the chapter of this row begins.
    pub fn chapter(&self, row: &str) -> Option<Duration> {
        let number: usize = row.strip_prefix("chapter.")?.parse().ok()?;
        let (from, _) = self.title.marks.get(number)?;
        Some(*from)
    }

    /// `position` is where the film is at the moment. If it does not play, the saved place counts.
    pub fn chapters(&self, position: Option<Duration>) -> Page {
        let item = &self.title.item;
        let saved = Some(item.position).filter(|saved| !saved.is_zero());
        let here = position.or(saved);
        let marks = &self.title.marks;
        let current = here.and_then(|here| marks.iter().rposition(|(from, _)| *from <= here));
        let row = |(at, (from, name)): (usize, &Mark)| {
            let name = name
                .clone()
                .unwrap_or_else(|| format!("Chapter {}", at + 1));
            let value = Value::Pick {
                chosen: current == Some(at),
                note: words::place(*from),
            };
            let row = Row::new(&format!("chapter.{at}"), &words::cut(&name, 64), value);
            row.with_art(item.art.as_deref())
        };
        Page {
            title: "Chapters".into(),
            about: words::cut(&item.name, 64),
            summary: String::new(),
            rows: marks.iter().enumerate().map(row).collect(),
        }
    }

    fn lookup(&self, medium: Medium) -> Option<&Track> {
        let chosen = match medium {
            Medium::Sound => self.selected.sound,
            Medium::Subtitles => self.selected.subtitles,
        };
        self.title
            .tracks
            .iter()
            .find(|t| t.medium == medium && Some(t.number) == chosen)
    }

    pub fn form(&self) -> String {
        let [sound, subtitles] = [Medium::Sound, Medium::Subtitles].map(|of| self.lookup(of));
        words::form(&self.title, sound, subtitles, self.reduced)
    }

    pub fn page(&self, tracks: bool) -> Page {
        let item = &self.title.item;
        // A single chapter is the whole film.
        let has_chapters = self.title.marks.len() > 1;
        let title = if tracks {
            match has_chapters {
                // All three words do not fit.
                true => "Playback",
                false => "Sound and Subtitles",
            }
            .into()
        } else {
            words::cut(&item.name, 64)
        };
        let mut page = Page {
            title,
            about: words::cut(
                &words::list([
                    item.show.clone(),
                    words::full_number(item),
                    item.year.map(|year| year.to_string()),
                    words::length(item),
                    self.part()
                        .map(|(part, all)| format!("Part {part} of {all}")),
                ]),
                64,
            ),
            summary: self.form(),
            rows: vec![],
        };
        if !tracks {
            let about = words::cut(&self.title.about, 240);
            let beginning = if item.position.is_zero() {
                "Play"
            } else {
                let resume = format!("Resume at {}", words::place(item.position));
                page.rows
                    .push(Row::new("resume", &resume, Value::Action).with_help(&about));
                "Play from Beginning"
            };
            if !self.title.only_picture {
                page.rows
                    .push(Row::new("play", beginning, Value::Action).with_help(&about));
            }
            if item.kind == Kind::Video {
                page.rows.push(
                    Row::new("silent", "Play Without Sound", Value::Action).with_help(
                        if self.title.only_picture {
                            "This TV cannot play the sound in this video. You can still watch it."
                        } else {
                            "Play just the picture this time. Leave the TV volume unchanged."
                        },
                    ),
                );
            }
            let done = self.part().map_or(0, |(part, _)| part);
            for (file, number) in self.files.iter().zip(1..).skip(done) {
                let status = words::status(file).unwrap_or_else(|| words::long(file.length));
                page.rows.push(link(
                    &format!("part.{number}"),
                    &format!("Part {number}"),
                    &format!("title.{}", file.id),
                    &status,
                ));
            }
            if let Some(next) = &self.title.next {
                let page_of = format!("title.{}", next.id);
                let name = words::numbered(next);
                page.rows
                    .push(link("next", "Next Episode", &page_of, &name));
            }
        }
        if has_chapters {
            let id = format!("{CHAPTERS}{}", item.id);
            let count = self.title.marks.len().to_string();
            page.rows.push(link("chapters", "Chapters", &id, &count));
        }
        for (kind, name, medium) in [
            ("sound", "Sound", Medium::Sound),
            ("subtitles", "Subtitles", Medium::Subtitles),
        ] {
            if self.title.tracks.iter().any(|t| t.medium == medium) {
                let summary = self
                    .lookup(medium)
                    .map(words::track)
                    .unwrap_or_else(|| "Off".into());
                let id = format!("{kind}.{}", item.id);
                page.rows.push(link(kind, name, &id, &summary));
            }
        }
        // The last one, because it plays nothing. Only a video of somebody's own has no such mark.
        if !tracks && item.kind != Kind::Video {
            let (name, help) = match self.is_seen() {
                true => ("Mark as Not Watched", "It counts as new again."),
                false => ("Mark as Watched", "It leaves Continue Watching."),
            };
            page.rows
                .push(Row::new(MARK, name, Value::Action).with_help(help));
        }
        if tracks && page.rows.is_empty() {
            page.rows.push(
                Row::new("back", "Back", Value::Leave).with_help("There are no other tracks."),
            );
        }
        // The same poster beside all of them.
        for row in &mut page.rows {
            row.art = item.art.clone().unwrap_or_default();
        }
        page
    }

    pub fn picks(&self, medium: Medium) -> Page {
        let sound = medium == Medium::Sound;
        let mut page = Page {
            title: if sound { "Sound" } else { "Subtitles" }.into(),
            about: words::cut(&self.title.item.name, 64),
            summary: self.form(),
            rows: vec![],
        };
        if !sound {
            page.rows.push(Row::new(
                "off",
                "Off",
                Value::Pick {
                    chosen: self.selected.subtitles.is_none(),
                    note: String::new(),
                },
            ));
        }
        let selected = self.lookup(medium);
        for track in self
            .title
            .tracks
            .iter()
            .filter(|t| t.medium == medium)
            .take(96)
        {
            let text = words::cut(&words::track(track), 64);
            let note = if track.is_drawn {
                "Pictures".into()
            } else {
                words::channels(track)
            };
            let mut row = Row::new(
                &format!("pick.{}", track.number),
                &text,
                Value::Pick {
                    chosen: selected == Some(track),
                    note,
                },
            );
            row.obstacle = words::obstacle(track).into();
            if sound {
                let subtitles = self.lookup(Medium::Subtitles);
                row.help = words::form(&self.title, Some(track), subtitles, self.reduced);
            } else if track.is_drawn {
                let sound = self.lookup(Medium::Sound);
                row.help = words::form(&self.title, sound, Some(track), self.reduced);
            }
            page.rows.push(row);
        }
        page
    }

    pub fn pick(&mut self, medium: Medium, row: &str, prefs: &mut Languages) -> Result<()> {
        if row == "off" && medium == Medium::Subtitles {
            self.selected.subtitles = None;
            prefs.off = true;
            prefs.subtitles = None;
            return Ok(());
        }
        let number: u32 = row
            .strip_prefix("pick.")
            .and_then(|n| n.parse().ok())
            .ok_or(STALE)?;
        let track = self
            .title
            .tracks
            .iter()
            .find(|t| t.medium == medium && t.number == number && words::obstacle(t).is_empty())
            .ok_or(STALE)?;
        match medium {
            Medium::Sound => {
                self.selected.sound = Some(number);
                prefs.sound = track.language.clone();
            }
            Medium::Subtitles => {
                self.selected.subtitles = Some(number);
                prefs.off = false;
                prefs.subtitles = track.language.clone();
                prefs.drawn = track.is_drawn;
            }
        }
        Ok(())
    }
}
