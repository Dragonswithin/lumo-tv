// SPDX-License-Identifier: GPL-2.0-or-later
//! The language of the screen.
//!
//! The state of the TV and its network interface are always in English. While `Screen` puts
//! a picture together, it does so inside of `speak`, and whatever then asks `say`, `tell` or
//! `place` for a text gets it in the language that the person has chosen. All else, such as an
//! answer to a phone, is outside of it and in English.
//!
//! A text goes through here once, where the menu or the view takes it. A name that somebody has
//! given, such as that of an input, does not, so it can be the same as a word of the menu.
//! `lumo_line::language` has the words.
use crate::clock::Local;
pub use lumo_line::language::Language;
use std::borrow::Cow;
use std::cell::Cell;

thread_local! {
    static SPOKEN: Cell<Language> = const { Cell::new(Language::English) };
}

/// Do something in this language. After that, it is the one from before again.
pub fn speak<T>(language: Language, something: impl FnOnce() -> T) -> T {
    /// Also gives it back if the work panics, as it may in a test.
    struct Before(Language);
    impl Drop for Before {
        fn drop(&mut self) {
            SPOKEN.set(self.0);
        }
    }
    let _before = Before(SPOKEN.replace(language));
    something()
}

/// A text that is always the same.
pub fn say(english: &'static str) -> &'static str {
    #[cfg(test)]
    check::note(english);
    SPOKEN.get().say(english)
}

/// A text with something in it, or one from another program.
pub fn tell(english: &str) -> String {
    #[cfg(test)]
    check::note(english);
    SPOKEN.get().tell(english).into_owned()
}

/// The same for help, most of which is always the same.
pub fn explain(english: Cow<'static, str>) -> Cow<'static, str> {
    #[cfg(test)]
    check::note(&english);
    SPOKEN.get().translate(&english).unwrap_or(english)
}

/// The name of a time zone or of a part of the world, or the places there.
pub fn place(english: &'static str) -> &'static str {
    SPOKEN.get().place(english)
}

/// A day as people write it, such as `Thursday, December 24, 2026`.
pub fn date(day: &Local) -> String {
    let (weekday, month) = day.names();
    let (weekday, month) = (say(weekday), say(month));
    // Only English writes a month with a capital letter.
    let small = month.to_lowercase();
    let Local { day, year, .. } = day;
    match SPOKEN.get() {
        Language::English => format!("{weekday}, {month} {day}, {year}"),
        // Three letters of the day are enough there, and the whole would not fit.
        Language::Spanish => {
            let weekday: String = weekday.chars().take(3).collect();
            format!("{weekday}, {day} de {small} de {year}")
        }
        // The first day of a month has a number of its own kind.
        Language::French if *day == 1 => format!("{weekday} 1er {small} {year}"),
        Language::French => format!("{weekday} {day} {small} {year}"),
    }
}

/// What the tests of the menu and of the screen find missing.
#[cfg(test)]
pub mod check {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    thread_local! {
        static MISSING: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    }

    pub(super) fn note(english: &str) {
        let has_words = english.chars().any(|letter| letter.is_alphabetic());
        let language = SPOKEN.get();
        if language != Language::English && has_words && language.translate(english).is_none() {
            MISSING.with_borrow_mut(|missing| missing.insert(english.into()));
        }
    }

    /// All texts without a translation since the last call, in this thread.
    pub fn missing() -> Vec<String> {
        MISSING.take().into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Language::{English, French, Spanish};

    #[test]
    fn a_language_is_spoken_only_inside() {
        assert_eq!(say("Picture"), "Picture");
        let inside = speak(Spanish, || {
            let french = speak(French, || say("Picture"));
            (french, say("Picture"), tell("The TV cannot show 4K."))
        });
        let expected = ("Image", "Imagen", "La TV no puede mostrar 4K.".into());
        assert_eq!(inside, expected);
        let broken = std::panic::catch_unwind(|| speak(French, || panic!("on purpose")));
        assert!(broken.is_err());
        assert_eq!(say("Picture"), "Picture");
    }

    #[test]
    fn a_day_has_the_form_of_the_language() {
        let day = |seconds| {
            let day = Local::at(seconds);
            Language::ALL.map(|language| speak(language, || date(&day)))
        };
        assert_eq!(
            day(1_798_070_400),
            [
                "Thursday, December 24, 2026",
                "Jue, 24 de diciembre de 2026",
                "Jeudi 24 décembre 2026",
            ]
        );
        assert_eq!(day(1_801_440_000)[2], "Lundi 1er février 2027");
        assert_eq!(speak(English, || date(&Local::at(0))), Local::at(0).date());
    }

    #[test]
    fn what_has_no_translation_is_noted() {
        speak(Spanish, || {
            tell("Nobody knows this");
            tell("50 – 60");
            say("Picture");
        });
        tell("Nor this, but it is English");
        assert_eq!(check::missing(), ["Nobody knows this"]);
        assert!(check::missing().is_empty());
    }
}
