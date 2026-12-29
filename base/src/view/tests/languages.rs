// SPDX-License-Identifier: GPL-2.0-or-later
//! The rules for all languages of the screen: every text on it has a translation, the fonts
//! have its letters, and it fits into the place of the English one.
//!
//! The pages that a TV has by itself are walked through in `pages`. What the other programs
//! say is in the same file of words, so this looks at the longest texts there. Their own tests
//! look whether they say anything else.
use super::*;
use crate::language::{Language, check, say, speak, tell};
use crate::text::{Font, LABEL, SMALL, TITLE};
use crate::view::sheet;

const FILE: &str = include_str!("../../../../line/words/menu.txt");

/// The entries of the file below this remark, or all.
fn entries(part: &str) -> impl Iterator<Item = &'static str> {
    let start = FILE.find(part).expect(part);
    let mut started = false;
    let entries = FILE[start..].split("\n\n").take_while(move |entry| {
        let is_next = started && entry.starts_with('#');
        started = true;
        !is_next || part.is_empty()
    });
    let english = entries.filter_map(|entry| entry.lines().find(|line| !line.starts_with('#')));
    english.filter(|line| !line.is_empty())
}

/// The text in each language, with a long name in every open place.
fn versions(english: &'static str) -> Vec<String> {
    let name = match english.contains("port {}") {
        true => "65535",
        false => "192.168.178.254",
    };
    let filled = english.replace("{=}", "Red").replace("{}", name);
    let versions = Language::ALL.map(|language| speak(language, || tell(&filled)));
    versions.into()
}

fn others() -> [Language; 2] {
    [Language::Spanish, Language::French]
}

#[test]
fn the_fonts_have_all_letters() {
    let all = |font: &Font, text: &str| font.name(text).as_deref() == Some(text);
    let texts: Vec<_> = entries("").collect();
    assert!(texts.len() > 500);
    for text in texts {
        for text in versions(text) {
            // A name begins and ends with a letter, and so do these.
            for font in [&SMALL, &BODY, &LABEL, &NAME] {
                assert!(all(font, &text), "{text}");
            }
        }
    }
    for state in [State::Empty, picture(3840, 2160, 60)] {
        for language in others() {
            let trouble = words::Trouble::new(&socket(1, None, state), Instant::now());
            let (title, _) = speak(language, || trouble.words());
            assert!(all(&TITLE, title), "{title}");
        }
    }
}

#[test]
fn sentences_have_room_in_every_language() {
    let mut faults = Vec::new();
    let mut look = |font: &Font, text: &str, width, most| {
        let lines = font.lines(text, width, usize::MAX).len();
        if lines > most {
            faults.push(format!("{lines} lines: {text}"));
        }
    };
    let messages: Vec<_> = entries("# Messages").collect();
    assert!(messages.len() > 25);
    for text in &messages {
        for text in versions(text) {
            look(&BODY, &text, words::LINE_WIDTH, 3);
        }
    }
    // Everything else that is longer than a row is a help.
    let is_help = |text: &&str| text.ends_with('.') && !messages.contains(text);
    let helps: Vec<_> = entries("").filter(is_help).collect();
    assert!(helps.len() > 200);
    for text in helps {
        for text in versions(text) {
            look(&SMALL, &text, sheet::WIDTH, sheet::LINES);
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

#[test]
fn the_words_on_the_picture_fit_in_every_language() {
    let now = Instant::now();
    let states = [
        State::Empty,
        State::Connected,
        State::Asleep,
        picture(3840, 2160, 60),
    ];
    let mut faults = Vec::new();
    let mut expect = |fits: bool, words: &str| {
        if !fits {
            faults.push(words.to_owned());
        }
    };
    for language in Language::ALL {
        speak(language, || {
            for state in states {
                let socket = socket(1, None, state);
                let card = choice::words(&socket);
                expect(SMALL.width(&card) <= choice::ROOM, &card);
                // It only wanders so far that a line of this width stays on the screen.
                let trouble = words::Trouble::new(&socket, now);
                let (title, lines) = trouble.words();
                let width = trouble.area().width;
                expect(TITLE.width(title) <= width, title);
                for line in lines {
                    expect(BODY.width(&line) <= width, &line);
                }
            }
            let menu = say("Menu");
            expect(SMALL.width(menu) <= choice::MENU, menu);
            let number = say(pin::WORDS);
            let lines = SMALL.lines(number, pin::WIDTH, usize::MAX);
            expect(lines.len() <= 3, number);
        });
        let missing = check::missing();
        assert!(missing.is_empty(), "{missing:#?}");
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}
