// SPDX-License-Identifier: GPL-2.0-or-later
//! The menu as a person uses it: with keys, and looking at its pages.
use super::*;
use crate::fit::{Aspect, Fit};
use crate::guest::{Ask, Reply};
use crate::input::Input;
use crate::keys::Button;
use crate::look::{Level, Look, Mode};
use crate::settings::cast::{GOOGLE_TERMS, REMEMBER_APP_DATA};
use crate::settings::general::{
    CURRENT_INPUT, MUTE, NETWORK, PHONE_CONTROL, ROOT_ACCESS, SOFTWARE_UPDATE, VOLUME,
};
use crate::settings::picture::BACKLIGHT;
use crate::settings::{Settings, all};
use crate::signal::{Hdr, Signal};
use crate::tone::Speakers;
use crate::view::{Row, Value};

mod advice;
mod calibration;
mod date;
mod desktop;
mod guests;
mod lock;
mod mode;
mod radio;
mod time;

const UP: Key = Key::Button(Button::Louder);
const DOWN: Key = Key::Button(Button::Quieter);

/// What the other programs of Lumo answer.
type Programs = Box<dyn FnMut(&Ask) -> Option<Vec<String>>>;

struct Person {
    tv: Tv,
    now: Instant,
    orders: Vec<Order>,
    /// Usually none of them answers.
    programs: Programs,
}

impl Person {
    fn new(input: u8) -> Self {
        let now = Instant::now();
        let settings = Settings::read(&format!("current_input = HDMI-{input}\n"));
        let mut tv = Tv::new(settings, now);
        let signal = Signal {
            width: 1920,
            height: 1080,
            interlaced: false,
            rate: 60,
            hdr: None,
        };
        tv.picture(Some(signal), now);
        Self {
            tv,
            now,
            orders: Vec::new(),
            programs: Box::new(|_| None),
        }
    }

    /// Somebody else in front of a TV that is just the same.
    fn copy(&self) -> Self {
        Self {
            tv: self.tv.clone(),
            now: self.now,
            orders: Vec::new(),
            programs: Box::new(|_| None),
        }
    }

    fn press(&mut self, keys: &[Key]) -> &mut Self {
        for key in keys {
            self.orders.extend(self.tv.press(*key, self.now));
            self.tv.release();
            self.pass();
        }
        self
    }

    /// Let the other programs answer, which only takes them some milliseconds.
    fn pass(&mut self) {
        loop {
            self.orders.extend(self.tv.pass(self.now));
            let asks = self.tv.asks();
            if asks.is_empty() {
                return;
            }
            for ask in asks {
                let lines = (self.programs)(&ask);
                self.tv.hear_guest(&Reply { ask, lines }, self.now);
            }
        }
    }

    fn hold(&mut self, key: Key, ms: u64) -> &mut Self {
        self.orders.extend(self.tv.press(key, self.now));
        self.wait(ms);
        self.tv.release();
        self
    }

    fn wait(&mut self, ms: u64) -> &mut Self {
        let end = self.now + Duration::from_millis(ms);
        while let Some(next) = self.tv.next().filter(|next| *next <= end) {
            self.now = next;
            self.pass();
        }
        self.now = end;
        self
    }

    fn page(&self) -> Page {
        let menu = self.tv.menu().expect("the menu is open");
        menu.page(&self.tv)
    }

    fn row(&self) -> Row {
        let page = self.page();
        page.row().expect("a row has the focus").clone()
    }

    /// Move the focus down to a row.
    fn go_to(&mut self, title: &str) -> &mut Self {
        for _ in self.page().rows {
            if self.row().title == title {
                return self;
            }
            self.press(&[Key::Down]);
        }
        panic!("{title} is not on this page: {:?}", self.page());
    }

    /// Type a text on a phone, and end it with OK.
    fn type_text(&mut self, text: &str) -> &mut Self {
        let order = format!("{{\"order\":\"type\",\"text\":\"{text}\"}}");
        let (answer, _) = self.tv.answer(&order, self.now);
        assert_eq!(answer, ["{\"done\":\"type\"}"]);
        self.press(&[Key::Ok])
    }

    fn open(&mut self, titles: &[&str]) -> &mut Self {
        for title in titles {
            self.go_to(title).press(&[Key::Ok]);
        }
        self
    }
}

#[test]
fn the_menu_says_why_lumo_has_chosen_the_mode() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).open(&["Picture"]);
    let help = person.go_to("Automatic Mode").page().help;
    assert!(help.starts_with("Lumo chooses"), "{help}");
    // It is on until somebody chooses.
    assert!(person.tv.looks().by_purpose.is_some());
    // A film begins while the page is open.
    let film = person
        .tv
        .signal()
        .map(|signal| Signal { rate: 24, ..signal });
    person.tv.picture(film, person.now);
    let help = person.page().help;
    assert!(help.starts_with("This is a film"), "{help}");
    // Off keeps the mode, and the picture hears about the light of the room.
    person.orders.clear();
    person.press(&[Key::Ok]);
    assert_eq!(person.orders, [Order::Look]);
    assert_eq!(person.tv.looks().usual, Look::CALIBRATED);
    person.press(&[Key::Ok]);
    assert_eq!(person.tv.looks().usual, person.copy().tv.looks().usual);
    assert!(person.tv.looks().by_purpose.is_some());
    // Another mode turns it off.
    person.press(&[Key::Up, Key::Right, Key::Down]);
    assert_eq!(person.row().title, "Automatic Mode");
    assert_eq!(person.tv.looks().usual, Look::CALIBRATED_DARK);
    assert!(person.tv.looks().by_purpose.is_none());
    // Chromecast has no picture that comes from somewhere.
    let mut cast = Person::new(1);
    cast.tv.found(vec![&NETWORK, &GOOGLE_TERMS]);
    cast.tv.change(&GOOGLE_TERMS, 1, cast.now);
    cast.tv.show_open(Input::CAST, cast.now);
    assert_eq!(cast.tv.input(), Input::CAST);
    let titles = cast.press(&[Key::Menu]).open(&["Picture"]).page().rows;
    assert!(titles.iter().all(|row| row.title != "Automatic Mode"));
}

#[test]
fn menu_opens_and_closes_with_the_same_key() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]);
    let page = person.page();
    assert_eq!((page.title.as_str(), page.depth), ("Menu", 0));
    assert_eq!(page.about, "HDMI-1 \u{b7} 1080p 60");
    assert!(person.press(&[Key::Menu]).tv.menu().is_none());
}

#[test]
fn a_mode_can_be_compared_in_the_list_of_all_modes() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).open(&["Picture Mode"]);
    let chosen = Value::Pick {
        chosen: true,
        note: String::new(),
    };
    let chosen = |page: Page| page.rows.iter().position(|row| row.value == chosen);
    assert_eq!(chosen(person.page()), Some(0));
    person.press(&[Key::Down, Key::Down, Key::Down, Key::Ok]);
    assert_eq!(chosen(person.page()), Some(3));
    assert_eq!(person.orders, [Order::Look]);
    assert_eq!(person.tv.looks().usual, Look::VIVID);
    person.press(&[Key::Back]);
    let value = Value::Choice {
        name: "Vivid".into(),
        place: 3,
        count: 6,
    };
    assert_eq!(person.row().value, value);
}

#[test]
fn the_page_leaves_the_picture_free_while_a_level_changes() {
    let mut person = Person::new(1);
    person
        .press(&[Key::Menu])
        .go_to("Backlight")
        .press(&[Key::Left]);
    assert!(person.page().alone);
    assert_eq!(person.tv.looks().usual.backlight, 69);
    person.wait(2000).press(&[Key::Left]).wait(2400);
    assert!(person.page().alone);
    person.wait(200);
    assert!(!person.page().alone);
    assert_eq!(person.tv.looks().usual.backlight, 68);
}

#[test]
fn back_brings_the_old_value_back_while_only_its_row_is_there() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).go_to("Backlight");
    person.press(&[Key::Right, Key::Right, Key::Back]);
    assert_eq!(person.tv.looks().usual, Look::STANDARD);
    assert!(!person.page().alone);
    // One value is settled when the page comes back. Only the next change is undone.
    person.press(&[Key::Right]).wait(3000);
    person.press(&[Key::Right, Key::Back]);
    assert_eq!(person.tv.looks().usual.backlight, 71);
}

#[test]
fn several_settings_can_be_changed_without_the_page() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).open(&["Picture", "Brightness"]);
    assert!(person.page().alone);
    person.press(&[Key::Right, Key::Down, Key::Left, Key::Down, Key::Down]);
    person.press(&[Key::Down, Key::Right]).wait(20_000);
    assert!(
        person.page().alone,
        "somebody who asked for this has to end it"
    );
    let look = person.tv.looks().usual;
    assert_eq!(
        (look.brightness, look.contrast, look.sharpness),
        (51, 49, Look::STANDARD.sharpness + 1)
    );
    assert!(!person.press(&[Key::Ok]).page().alone);
    assert_eq!(person.row().title, "Sharpness");
}

#[test]
fn a_held_key_gets_faster_and_stops_at_the_end() {
    let mut person = Person::new(1);
    person
        .press(&[Key::Menu])
        .go_to("Backlight")
        .hold(Key::Left, 1100);
    let slow = 70 - person.tv.value(&BACKLIGHT);
    assert_eq!(slow, 1 + (1100 - 400) / 90 + 1);
    person.hold(Key::Left, 4000);
    assert_eq!(person.tv.looks().usual.backlight, 0);
    person.hold(Key::Right, 5000);
    assert_eq!(person.tv.looks().usual.backlight, 100);
}

#[test]
fn the_focus_goes_around_only_with_a_new_press() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu, Key::Up]);
    let last = Some(person.page().rows.len() - 1);
    assert_eq!(person.page().focus, last);
    person.press(&[Key::Down]).hold(Key::Down, 5000);
    assert_eq!(person.page().focus, last);
}

#[test]
fn the_backlight_can_change_together_with_its_automatic_control() {
    let mut person = Person::new(1);
    let light = |person: &Person| {
        let look = person.tv.looks().usual;
        (look.backlight, look.auto_brightness)
    };
    let level = Look::STANDARD.auto_brightness;
    assert_ne!(level, Level::Off);
    person.press(&[Key::Menu]).go_to("Backlight");
    assert!(person.row().works);
    person.press(&[Key::Left]);
    assert_eq!(light(&person), (69, level));
    person.press(&[Key::Back]);
    assert_eq!(light(&person), (70, level));
    assert!(!person.tv.settings().is_changed_mode(person.tv.input()));
}

#[test]
fn what_has_no_effect_says_why_and_does_nothing() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).go_to("Picture Mode");
    person.press(&[Key::Left, Key::Left]).wait(3000);
    assert_eq!(person.tv.looks().usual.mode, Mode::Game);
    let orders = person.orders.len();
    person.open(&["Picture", "Noise"]).go_to("Block Noise");
    assert!(!person.row().works);
    assert!(person.page().help.contains("Game Low Latency"));
    person.press(&[Key::Right, Key::Ok]);
    assert_eq!((person.orders.len(), person.page().depth), (orders, 2));
    // After a change of that other setting it works.
    person
        .press(&[Key::Back])
        .go_to("Game Low Latency")
        .press(&[Key::Left]);
    person
        .wait(3000)
        .open(&["Noise"])
        .go_to("Block Noise")
        .press(&[Key::Right]);
    assert_eq!(person.tv.looks().usual.block_noise, Level::Low);
}

#[test]
fn the_noise_filter_says_that_it_rests_for_a_movie() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).open(&["Picture", "Noise"]);
    person.go_to("Signal Noise");
    assert!(person.row().works);
    person.tv.noise_filter_rests(true);
    assert!(!person.row().works && person.page().help.contains("memory"));
    // The filter for blocks needs no earlier pictures.
    person.go_to("Block Noise");
    assert!(person.row().works);
    person.tv.noise_filter_rests(false);
    person.go_to("Signal Noise");
    assert!(person.row().works);
}

#[test]
fn a_page_says_when_it_is_about_the_hdr_picture() {
    let mut person = Person::new(1);
    person
        .press(&[Key::Menu])
        .open(&["Picture"])
        .go_to("Backlight");
    assert!(!person.page().about.contains("HDR"));
    let hdr = person.tv.signal().map(|signal| Signal {
        hdr: Some(Hdr::Hdr10),
        ..signal
    });
    person.tv.picture(hdr, person.now);
    assert!(person.page().about.ends_with("Standard for HDR"));
    // The light in the room has no part in it, so nothing is in the way of this change.
    assert!(person.page().help.contains("HDR"));
    person.press(&[Key::Right]).wait(3000);
    assert_eq!(person.tv.looks().hdr.backlight, 71);
    assert_eq!(person.tv.looks().usual, Look::STANDARD);
    assert!(person.page().about.ends_with("Standard* for HDR"));
    for (page, row) in [
        ("Light and Dark", "Auto Brightness Control"),
        ("Motion", "Motion Clarity"),
    ] {
        person.open(&[page]).go_to(row);
        assert!(!person.row().works, "{row}");
        assert_eq!(person.page().help, "An HDR picture needs all the light.");
        person.press(&[Key::Back]);
    }
}

#[test]
fn a_program_has_a_switch_only_if_it_is_there() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).open(&["System"]);
    let count = person.page().rows.len();
    person.tv.found(vec![&NETWORK, &PHONE_CONTROL]);
    // Each installed program has a page. Phone Control also exposes setup.
    assert_eq!(person.page().rows.len(), count + 3);
    person.open(&["Phone Control", "Phone Control"]);
    assert_eq!(person.tv.value(&PHONE_CONTROL), 0);
    person.press(&[Key::Ok, Key::Back]);
    person
        .open(&["Network", "Network"])
        .press(&[Key::Back])
        .open(&["Phone Control"]);
    assert_eq!(person.page().title, "System", "that page does not open");
    assert!(!person.row().works && person.page().help.contains("network"));
    // The switch keeps its place for the time when the network is back.
    assert_eq!(person.tv.value(&PHONE_CONTROL), 1);
}

#[test]
fn nobody_accepts_the_terms_of_google_by_mistake() {
    let mut person = Person::new(1);
    person.tv.found(vec![&NETWORK, &GOOGLE_TERMS]);
    person
        .press(&[Key::Menu])
        .open(&["System", "Google Chromecast"]);
    assert_eq!(person.page().focus, Some(1), "the first row accepts them");
    person.press(&[Key::Up]);
    let help = person.page().help;
    assert!(help.contains("accept") && help.contains("policies.google.com/terms"));
    person.press(&[Key::Ok]);
    assert_eq!(person.tv.value(&GOOGLE_TERMS), 1);
    person.press(&[Key::Ok]);
    assert_eq!(person.tv.value(&GOOGLE_TERMS), 0);
}

#[test]
fn nobody_deletes_the_data_of_apps_by_mistake() {
    let mut person = Person::new(1);
    person.tv.found(vec![&NETWORK, &GOOGLE_TERMS]);
    person.tv.change(&GOOGLE_TERMS, 1, person.now);
    person
        .press(&[Key::Menu])
        .open(&["System", "Google Chromecast"]);
    assert_ne!(person.row().title, REMEMBER_APP_DATA.title);
    person.press(&[Key::Ok]);
    assert_eq!(person.tv.value(&REMEMBER_APP_DATA), 1);
    person.open(&[REMEMBER_APP_DATA.title]);
    assert_eq!(person.tv.value(&REMEMBER_APP_DATA), 0);
}

#[test]
fn chromecast_asks_for_the_terms_before_it_comes() {
    let mut person = Person::new(5);
    let chromecast = |person: &mut Person| person.tv.change(&CURRENT_INPUT, 5, person.now);
    // Without its program there is no such input.
    assert_eq!(chromecast(&mut person), None);
    assert!(person.tv.menu().is_none() && !person.tv.inputs().contains(&Input::CAST));
    person.tv.found(vec![&NETWORK, &GOOGLE_TERMS]);
    assert!(person.tv.inputs().contains(&Input::CAST));
    let hdmi5 = Input::hdmi(5).unwrap();
    // Every way out but one keeps the picture, and so does an OK by mistake.
    for key in [Key::Ok, Key::Back, Key::Exit] {
        assert_eq!(chromecast(&mut person), None);
        assert_eq!(person.page().title, "Use Chromecast?");
        person.press(&[key]);
        assert!(person.tv.menu().is_none(), "{key:?}");
        assert_eq!(person.tv.input(), hdmi5);
        assert_eq!(person.tv.value(&GOOGLE_TERMS), 0);
    }
    chromecast(&mut person);
    // Somebody reads the terms on a phone meanwhile.
    let asks = |person: &Person| {
        person
            .tv
            .menu()
            .is_some_and(|menu| menu.asks_for_terms(&person.tv))
    };
    assert!(asks(&person));
    person.press(&[Key::Down]);
    person.now += Duration::from_secs(15 * 60);
    person.tv.pass(person.now);
    assert!(asks(&person));
    let help = person.page().help;
    assert!(help.contains("policies.google.com/terms") && help.contains("privacy"));
    person.press(&[Key::Ok]);
    assert_eq!(person.orders, [Order::Show(Input::CAST)]);
    assert!(person.tv.menu().is_none());
    assert_eq!(person.tv.value(&GOOGLE_TERMS), 1);
    // Who takes it back gets the picture from before.
    let back = person.tv.change(&GOOGLE_TERMS, 0, person.now);
    assert_eq!(back, Some(Order::Show(hdmi5)));
}

#[test]
fn a_tv_without_chromecast_does_not_begin_with_it() {
    let text = "current_input = Chromecast\n";
    let begin = |more: &str, parts: Vec<&'static Setting>| {
        let mut tv = Tv::new(Settings::read(&format!("{text}{more}")), Instant::now());
        tv.found(parts);
        tv.input()
    };
    let accepted = "google_terms = On\n";
    assert_eq!(begin(accepted, vec![&GOOGLE_TERMS]), Input::CAST);
    assert_eq!(begin(accepted, vec![]), Input::HDMI_1);
    assert_eq!(begin("", vec![&GOOGLE_TERMS]), Input::HDMI_1);
}

#[test]
fn a_new_tv_only_has_dim_rows_for_a_reason() {
    for input in 1..=5 {
        for page in [
            None,
            Some("Light and Dark"),
            Some("Colors"),
            Some("Motion"),
            Some("Noise"),
            Some("Size and Position"),
        ] {
            // The picture of HDMI-5 has one size.
            let has_size = input != 5;
            if !has_size && page == Some("Size and Position") {
                continue;
            }
            let mut person = Person::new(input);
            person
                .press(&[Key::Menu])
                .open(&["Picture"])
                .open(page.as_slice());
            let rows = person.page().rows.into_iter();
            let dim: Vec<_> = rows.filter(|row| !row.works).map(|row| row.title).collect();
            let expected: &[&str] = match (page, has_size) {
                (Some("Colors"), _) => &["Reset White and Colors"],
                // HDMI-5 begins with low latency, which leaves no time for these.
                (Some("Motion"), false) => &["Reduce Judder", "Reduce Motion Blur"],
                (Some("Noise"), false) => &["Signal Noise", "Block Noise"],
                (Some(_), _) => &[],
                (None, true) => &["Reset Picture Mode"],
                (None, false) => &["Size and Position", "Reset Picture Mode"],
            };
            assert_eq!(dim, expected, "HDMI-{input}: {page:?}");
        }
    }
}

#[test]
fn the_size_of_the_picture_stays_with_another_mode() {
    let mut person = Person::new(1);
    let page = ["Picture", "Size and Position"];
    person.press(&[Key::Menu]).open(&page).press(&[Key::Right]);
    person
        .go_to("Vertical Position")
        .press(&[Key::Left])
        .wait(3000);
    let fit = Fit {
        aspect: Aspect::Stretch,
        up: -1,
        ..Fit::USUAL
    };
    assert_eq!(person.tv.looks().usual.fit, fit);
    assert!(!person.tv.settings().is_changed_mode(person.tv.input()));
    person.press(&[Key::Back]).go_to("Picture Mode");
    person.press(&[Key::Right]).wait(3000);
    let look = person.tv.looks().usual;
    assert_eq!((look.mode, look.fit), (Mode::Calibrated, fit));
}

#[test]
fn a_changed_mode_can_be_reset() {
    let mut person = Person::new(2);
    person.press(&[Key::Menu, Key::Right]).wait(3000);
    person
        .open(&["Picture"])
        .go_to("Contrast")
        .press(&[Key::Left])
        .wait(3000);
    let look = person.tv.looks().usual;
    assert_eq!((look.mode, look.contrast), (Mode::Calibrated, 49));
    assert!(person.page().about.ends_with("Calibrated*"));
    person.open(&["Reset Picture Mode"]);
    assert_eq!(person.tv.looks().usual, Look::CALIBRATED);
    assert!(person.tv.notice().unwrap().starts_with("Calibrated "));
}

#[test]
fn a_mode_can_be_saved_with_a_name_from_the_keyboard() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).open(&["Picture"]);
    person.go_to("Contrast").press(&[Key::Left]).wait(3000);
    let look = person.tv.looks().usual;
    person.open(&["Save Picture Mode"]);
    let title = |person: &Person| person.tv.keyboard().map(|board| board.title().to_owned());
    assert_eq!(title(&person).unwrap(), "Name of the Picture Mode");
    person.type_text("vivid");
    let taken = "Another picture mode has this name.";
    assert_eq!(person.tv.notice(), Some(taken));
    // The text is still there and can become another one.
    person.press(&[Key::Digit(2)]).type_text("");
    assert_eq!(person.tv.notice(), Some("vivid2 is a picture mode now."));
    assert_eq!(title(&person), None);
    assert_eq!(person.row().title, "Save Picture Mode");
    assert_eq!(person.page().about, "HDMI-1 \u{b7} vivid2");
    assert_eq!(person.tv.looks().usual, look);
    assert_eq!(person.orders.last(), Some(&Order::Look));
    let names = person.tv.settings().choices(&PICTURE_MODE, Input::ALL[0]);
    assert_eq!((&*names[0], &*names[6]), ("Standard*", "vivid2"));
}

#[test]
fn an_input_can_be_named_and_hidden_from_any_other() {
    let mut person = Person::new(1);
    let hdmi4 = Input::ALL[3];
    person.press(&[Key::Menu]).open(&["Inputs", "HDMI-4"]);
    assert_eq!(person.page().about, "");
    person.open(&["Name"]).type_text("Console");
    assert_eq!(person.row().value, Value::Page("Console".into()));
    assert_eq!(person.page().about, "Console");
    person.go_to("Hide From Input List").press(&[Key::Right]);
    assert!(!person.tv.inputs().contains(&hdmi4));
    assert_eq!(person.tv.inputs().len(), 4);
    person.press(&[Key::Back]);
    assert_eq!(person.row().value, Value::Page("Console".into()));
    // Without any letter the name is gone.
    person.open(&["HDMI-4", "Name"]);
    let backspaces = "\\b".repeat("Console".len());
    person.type_text(&backspaces);
    assert_eq!(person.tv.settings().input_name(hdmi4), None);
    assert_eq!(person.row().value, Value::Page("HDMI-4".into()));
    assert!(person.orders.is_empty());
}

#[test]
fn the_tv_gets_another_name() {
    let mut person = Person::new(1);
    person
        .press(&[Key::Menu])
        .open(&["System", "Name of the TV"]);
    person.type_text(" 2").wait(5000);
    assert_eq!(person.tv.settings().tv_name(), "Lumo TV 2");
    // Whoever leaves changes nothing.
    person.press(&[Key::Ok, Key::Digit(3), Key::Exit]);
    assert_eq!(person.tv.settings().tv_name(), "Lumo TV 2");
    assert_eq!(person.row().title, "Name of the TV");
}

#[test]
fn the_keyboard_has_the_keys_until_the_text_is_done() {
    const INPUT: Key = Key::Button(Button::Input);
    let mut person = Person::new(1);
    let text = |person: &Person| -> Option<String> {
        let board = person.tv.keyboard()?;
        Some(board.text().iter().collect())
    };
    person
        .press(&[Key::Menu])
        .open(&["Inputs", "HDMI-1", "Name"]);
    // The buttons on the TV go through all keys and choose one.
    person.press(&[INPUT, DOWN, INPUT, UP, UP, INPUT]);
    assert_eq!(text(&person).unwrap(), "Hjg");
    assert_eq!(person.tv.volume(), 20);
    person.press(&[Key::Louder]);
    assert_eq!(person.tv.volume(), 21);
    person.wait(100_000);
    assert_eq!(text(&person).unwrap(), "Hjg");
    // A held Back takes everything away, and only another one leaves.
    person.hold(Key::Back, 3000);
    assert_eq!(text(&person).unwrap(), "");
    person.press(&[Key::Back]);
    assert_eq!((text(&person), person.row().title), (None, "Name".into()));
    // Nobody types any more.
    person.press(&[Key::Ok]).wait(400_000);
    assert!(person.tv.menu().is_none() && person.tv.keyboard().is_none());
}

#[test]
fn a_saved_mode_can_be_deleted_but_not_by_accident() {
    let mut settings = Settings::default();
    settings.set(&PICTURE_MODE, Input::ALL[0], 3);
    settings.save_mode(Input::ALL[0], "Party").unwrap();
    let mut person = Person::new(1);
    person.tv = Tv::new(settings, person.now);
    person
        .press(&[Key::Menu])
        .open(&["Picture", "Delete Picture Mode"]);
    assert_eq!(person.row().title, "Cancel");
    person.press(&[Key::Ok]);
    assert_eq!(person.page().about, "HDMI-1 \u{b7} Party");
    person.open(&["Delete Picture Mode", "Delete"]);
    assert_eq!(person.page().about, "HDMI-1 \u{b7} Vivid");
    assert_eq!(person.tv.notice(), Some("Party is deleted."));
    assert_eq!(person.orders, [Order::Look]);
}

#[test]
fn a_reset_of_everything_needs_a_second_word() {
    let mut person = Person::new(3);
    person.press(&[Key::Menu, Key::Right, Key::Louder]);
    person
        .wait(3000)
        .open(&["System", "Reset to Factory Settings"]);
    assert_eq!(person.row().title, "Cancel");
    person.press(&[Key::Ok]);
    assert_eq!(person.tv.looks().usual.mode, Mode::Calibrated);
    assert!(!person.orders.contains(&Order::Reset));
    person.open(&["Reset to Factory Settings", "Reset"]);
    assert_eq!(person.orders.last(), Some(&Order::Reset));
}

#[test]
fn a_restart_needs_no_second_word() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).open(&["System", "Restart"]);
    assert_eq!(person.orders, [Order::Restart]);
}

#[test]
fn the_original_system_starts_once_or_for_good() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).open(&["System"]);
    let is_there = |person: &Person| {
        let rows = person.page().rows;
        rows.iter().any(|row| row.title == "Original System")
    };
    assert!(!is_there(&person));
    person.tv.found_original();
    // Also after standby, which forgets most things.
    person.press(&[Key::Power, Key::Power, Key::Menu]);
    person.orders.clear();
    person.open(&["System"]);
    assert!(is_there(&person));
    person.open(&["Original System"]);
    assert_eq!(person.row().title, "Cancel");
    person.press(&[Key::Ok]);
    assert_eq!(person.orders, []);
    person.open(&["Original System", "Start Once"]);
    assert_eq!(person.orders, [Order::Original { once: true }]);
    person.open(&["Start From Now On"]);
    assert_eq!(person.orders[1..], [Order::Original { once: false }]);
}

#[test]
fn screen_off_closes_the_menu() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu]).open(&["Screen Off"]);
    assert_eq!(person.orders, [Order::Screen(false)]);
    assert!(person.press(&[Key::Ok]).tv.menu().is_none());
    assert_eq!(person.orders[1..], [Order::Screen(true)]);
}

#[test]
fn the_key_for_the_picture_mode_needs_no_page() {
    let mut person = Person::new(1);
    person.press(&[Key::PictureMode]);
    assert!(person.page().alone && person.orders.is_empty());
    person.press(&[Key::PictureMode, Key::PictureMode]);
    assert_eq!(person.tv.looks().usual.mode, Mode::CalibratedDark);
    assert!(person.wait(3000).tv.menu().is_none());
    // Back undoes everything since it appeared.
    person.press(&[Key::PictureMode, Key::PictureMode, Key::Back]);
    assert_eq!(person.tv.looks().usual.mode, Mode::CalibratedDark);
    assert!(person.tv.menu().is_none());
}

#[test]
fn the_size_of_the_picture_has_such_a_key_too() {
    let mut person = Person::new(1);
    person.press(&[Key::Size]);
    assert!(person.page().alone && person.orders.is_empty());
    assert_eq!(person.row().title, "Aspect Ratio");
    person.press(&[Key::Size, Key::Size]);
    assert_eq!(person.tv.looks().usual.fit.aspect, Aspect::Wide);
    // Another key of this kind takes the place. What is changed already stays.
    person.press(&[Key::PictureMode]);
    assert_eq!(person.row().title, "Picture Mode");
    person.press(&[Key::Menu]);
    assert!(!person.page().alone);
    assert_eq!(person.tv.looks().usual.fit.aspect, Aspect::Wide);
    // In the menu itself, both do nothing.
    person.press(&[Key::Size, Key::PictureMode]);
    assert_eq!((person.page().depth, person.orders.len()), (0, 2));
    // The picture of HDMI-5 has one size, and the TV says so instead.
    let mut person = Person::new(5);
    person.press(&[Key::Size]);
    assert!(person.tv.menu().is_none());
    assert!(person.tv.notice().unwrap().contains("fills the screen"));
}

#[test]
fn the_three_buttons_on_the_tv_reach_everything() {
    const INPUT: Key = Key::Button(Button::Input);
    let mut person = Person::new(1);
    person.press(&[INPUT, UP, INPUT]);
    assert_eq!((person.page().depth, person.page().focus), (0, Some(0)));
    person.press(&[DOWN, INPUT]);
    assert!(person.page().alone);
    person.press(&[DOWN, DOWN, UP, INPUT]);
    assert_eq!(person.tv.looks().usual.backlight, 69);
    person.press(&[DOWN, INPUT]);
    assert_eq!(person.page().title, "Picture");
    // The title is between the first and the last row, and the way back.
    person.press(&[UP]);
    assert_eq!(person.page().focus, None);
    assert_eq!(person.page().help, "Back to the page before.");
    person.press(&[UP]);
    assert_eq!(person.row().title, "Reset Picture Mode");
    person.press(&[DOWN, INPUT]);
    assert_eq!(person.page().title, "Menu");
    person.press(&[UP, UP, UP, INPUT]);
    assert!(person.tv.menu().is_none());
    assert_eq!(person.tv.volume(), 20);
}

/// The one that comes with the TV has no arrows, no OK, no Back and no Menu.
#[test]
fn the_small_remote_control_reaches_everything() {
    const UP: Key = Key::ChannelUp;
    const DOWN: Key = Key::ChannelDown;
    const OK: Key = Key::PlayPause;
    const BACK: Key = Key::Last;
    let mut person = Person::new(1);
    // The menu is behind the last input, which is before the first one.
    person.press(&[Key::Input, DOWN, OK]);
    assert_eq!((person.page().depth, person.page().focus), (0, Some(0)));
    // A level.
    person.press(&[DOWN, OK, UP, UP, DOWN, OK]);
    assert!(!person.page().alone);
    assert_eq!(person.tv.looks().usual.backlight, 71);
    person.press(&[OK, UP, UP, BACK]);
    assert_eq!(person.tv.looks().usual.backlight, 71, "Back takes it back");
    // A choice, a switch and the way back.
    person.press(&[UP, OK, DOWN, OK, BACK]);
    assert_eq!(person.tv.looks().usual.mode, Mode::Calibrated);
    person.press(&[DOWN, DOWN, OK]);
    assert_eq!(person.page().title, "Picture");
    person.go_to("Game Low Latency").press(&[OK]);
    assert!(person.tv.looks().usual.low_latency);
    person.press(&[BACK, BACK]);
    assert!(person.tv.menu().is_none());
    assert_eq!(person.tv.volume(), 20);
    // A name.
    person.press(&[Key::Input, DOWN, OK]);
    person.go_to("System").press(&[OK]);
    person.go_to("Name of the TV").press(&[OK]);
    let text = |person: &Person| -> Option<String> {
        let board = person.tv.keyboard()?;
        Some(board.text().iter().collect())
    };
    let before = text(&person).unwrap();
    person.press(&[OK, DOWN, OK, BACK]);
    let typed = text(&person).unwrap();
    assert_eq!(typed.len(), before.len() + 1);
    // Held, it takes everything away, and once more it leaves.
    person.hold(BACK, 3000);
    assert_eq!(text(&person).unwrap(), "");
    person.press(&[BACK]);
    assert_eq!(
        (text(&person), person.row().title),
        (None, "Name of the TV".into())
    );
}

#[test]
fn rear_buttons_reach_setup_and_the_two_local_services() {
    use lumo_line::page::{Order as AskFor, Page as Sheet, Row as Item, Value as Kind};
    const SELECT: Key = Key::Button(Button::Input);
    let mut owner = Person::new(1);
    owner.tv.found(vec![&NETWORK, &PHONE_CONTROL]);
    owner.programs = Box::new(|ask| {
        let AskFor::Page(id) = &ask.order else {
            panic!("navigation never changes a setting")
        };
        let title = match (ask.part.path, id.as_str()) {
            ("lumo/network", "wifi") => "Wi-Fi",
            ("lumo/phone_control", "devices") => "Paired Devices",
            (_, "") => ask.part.title,
            _ => return None,
        };
        let first = Item::new("first", "Ready", Kind::Fact("".into()));
        Some(
            Sheet {
                title: title.into(),
                rows: vec![first],
                ..Sheet::default()
            }
            .lines(id),
        )
    });
    let before = owner.tv.settings().text();
    let choose = |owner: &mut Person, name: &str| {
        for _ in 0..=owner.page().rows.len() {
            if owner.page().row().is_some_and(|r| r.title == name) {
                owner.press(&[SELECT]);
                return;
            }
            owner.press(&[DOWN]);
        }
        panic!("missing {name}");
    };
    owner.press(&[SELECT, UP, SELECT]);
    choose(&mut owner, "System");
    choose(&mut owner, "Set Up a Phone");
    assert_eq!(owner.page().title, "Set Up a Phone");
    assert_eq!(owner.row().title, "Wi-Fi");
    owner.wait(45_000);
    owner.press(&[SELECT]);
    assert_eq!(owner.page().title, "Wi-Fi");
    owner.press(&[UP, SELECT, DOWN, SELECT]);
    assert_eq!(owner.row().title, "Bluetooth");
    assert!(!owner.row().works);
    // A release says that this is not for a real TV. Here only the radio is missing.
    let why = if cfg!(feature = "bluetooth-setup") {
        "Bluetooth isn’t installed on this TV."
    } else {
        "available only in the virtual setup"
    };
    assert!(owner.page().help.contains(why));
    owner.press(&[DOWN, SELECT]);
    assert_eq!(owner.page().title, "Phone Control");
    owner.press(&[UP, UP, SELECT, DOWN, SELECT]);
    assert_eq!(owner.page().title, "Paired Devices");
    owner.press(&[UP, SELECT, DOWN, SELECT]);
    assert!(owner.tv.menu().is_none());
    assert_eq!(owner.tv.settings().text(), before);
    assert_eq!(owner.tv.input(), Input::hdmi(1).unwrap());
    assert_eq!(owner.tv.volume(), 20);
    assert!(owner.orders.is_empty());
}

#[test]
fn phone_setup_respects_missing_or_disabled_extras_and_remote_exit() {
    let mut owner = Person::new(5);
    owner.press(&[Key::Menu]).open(&["System"]);
    assert!(
        !owner
            .page()
            .rows
            .iter()
            .any(|r| r.title == "Set Up a Phone")
    );
    owner.tv.found(vec![&PHONE_CONTROL]);
    owner.open(&["Set Up a Phone"]);
    assert!(owner.page().rows.iter().take(4).all(|row| !row.works));
    owner.press(&[Key::Exit]);
    owner.tv.found(vec![&NETWORK, &PHONE_CONTROL]);
    owner.tv.change(&NETWORK, 0, owner.now);
    let before = owner.tv.settings().text();
    owner
        .press(&[Key::Menu])
        .open(&["System", "Set Up a Phone"]);
    assert!(owner.row().works);
    assert!(owner.page().rows[1..4].iter().all(|row| !row.works));
    owner.press(&[Key::Ok]);
    assert_eq!(owner.page().title, "Network");
    owner.press(&[Key::Back, Key::Back]);
    assert_eq!(owner.row().title, "Set Up a Phone");
    owner.press(&[Key::Exit]);
    assert!(owner.tv.menu().is_none());
    assert_eq!(owner.tv.settings().text(), before);
    assert!(
        !index::list(&owner.tv)
            .iter()
            .any(|entry| entry.pages.iter().any(|page| page == "Set Up a Phone"))
    );
}

#[test]
fn the_link_key_shows_how_to_pair_a_phone() {
    let mut person = Person::new(1);
    person.press(&[Key::Link]);
    assert!(person.tv.menu().is_none());
    let why = "Phone Control is not on this TV.";
    assert_eq!(person.tv.notice(), Some(why));
    person.tv.found(vec![&NETWORK, &PHONE_CONTROL]);
    // Nobody sees another page while the program takes its time.
    person.tv.press(Key::Link, person.now);
    assert!(person.tv.menu().unwrap().is_hidden());
    for open in [None, Some(Key::Input), Some(Key::Menu), Some(Key::Size)] {
        person.press(open.as_slice()).press(&[Key::Link]).wait(400);
        assert!(!person.tv.menu().unwrap().is_hidden());
        let titles = person.tv.menu().unwrap().titles(&person.tv);
        assert_eq!(titles, ["Menu", "System", "Phone Control"]);
        assert_eq!(
            person.page().focus,
            Some(1),
            "the first row switches it off"
        );
        person.press(&[Key::Back]);
        assert_eq!(person.row().title, "Phone Control");
        person.press(&[Key::Back]);
        assert_eq!(person.row().title, "System");
        person.press(&[Key::Back]);
        assert!(person.tv.menu().is_none());
    }
    // On the keyboard it does nothing.
    person
        .press(&[Key::Menu])
        .open(&["System", "Name of the TV"]);
    person.press(&[Key::Link]);
    assert!(person.tv.keyboard().is_some());
}

#[test]
fn the_title_is_only_a_place_for_the_buttons_on_the_tv() {
    let mut person = Person::new(1);
    person.press(&[Key::Menu, Key::Up]);
    assert_eq!(person.row().title, "System");
    // Who changes to a remote control there finds the way out of it.
    person.press(&[DOWN]);
    for (key, title) in [(Key::Up, "System"), (Key::Down, "Picture Mode")] {
        let mut person = person.copy();
        assert_eq!(person.page().focus, None);
        person.press(&[Key::Left, Key::Right, key]);
        assert_eq!(person.row().title, title);
    }
    // A held button stops at the first row.
    person.press(&[UP]).hold(UP, 5000);
    assert_eq!(person.page().focus, Some(0));
}

/// Collect the names of all rows on this page and on the pages below it.
fn collect(person: &mut Person, titles: &mut Vec<String>) {
    for row in person.page().rows {
        if row.works && matches!(row.value, Value::Page(_)) {
            person.open(&[&row.title]);
            if person.tv.keyboard().is_some() {
                person.press(&[Key::Exit]);
            } else {
                collect(person, titles);
                person.press(&[Key::Back]);
            }
        }
        titles.push(row.title);
    }
}

#[test]
fn every_setting_is_on_a_page() {
    let (mut person, mut titles) = (Person::new(1), Vec::new());
    person.tv.found(vec![
        &NETWORK,
        &PHONE_CONTROL,
        &crate::settings::general::HUB,
        &crate::settings::general::PLAYER,
        &crate::settings::general::BLUETOOTH,
        &crate::settings::cast::GOOGLE_TERMS,
    ]);
    person.tv.desktop_found(lumo_line::desktop::Found::ALL);
    collect(person.press(&[Key::Menu]), &mut titles);
    // These have keys of their own.
    let elsewhere = [&CURRENT_INPUT, &VOLUME, &MUTE];
    for setting in all().filter(|setting| !elsewhere.contains(setting)) {
        let known = titles.iter().any(|title| title == setting.title);
        assert!(known, "{setting:?} is on no page");
    }
}

#[test]
fn the_sound_has_a_page_for_the_whole_tv() {
    let mut person = Person::new(5);
    person.press(&[Key::Menu]).open(&["Sound"]);
    assert_eq!(
        (person.page().about.as_str(), person.orders.len()),
        ("Lumo TV", 0)
    );
    let mode = |person: &Person| match person.page().rows.swap_remove(0).value {
        Value::Choice { name, .. } => name,
        value => panic!("{value:?}"),
    };
    assert_eq!(mode(&person), "Flat");
    // The first change of a band makes a mode of one's own.
    person
        .open(&["Equalizer"])
        .go_to("3 kHz")
        .press(&[Key::Right, Key::Right]);
    person.wait(3000).press(&[Key::Back]);
    assert_eq!(mode(&person), "Custom");
    assert_eq!(person.tv.tone().bands, [0, 0, 0, 2, 0]);
    assert_eq!(person.orders, [Order::Tone; 2]);
    // Without the speakers, all of this is out of use, and the page says why.
    person.go_to("Speakers").press(&[Key::Left]);
    assert_eq!(person.tv.tone().speakers, Speakers::Off);
    let works = |person: &Person, title: &str| {
        let page = person.page();
        page.rows
            .iter()
            .find(|row| row.title == title)
            .unwrap()
            .works
    };
    assert!(!works(&person, "Equalizer") && !works(&person, "Audio Mode"));
    assert!(works(&person, "Lip Sync") && works(&person, "Speakers"));
}

#[test]
fn no_key_leads_into_a_dead_end() {
    let keys = [
        Key::Up,
        Key::Down,
        Key::Down,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::Ok,
        Key::Ok,
        Key::Back,
        Key::PictureMode,
        Key::Size,
        Key::Link,
        Key::ChannelUp,
        Key::ChannelDown,
        Key::PlayPause,
        Key::Last,
        Key::Digit(3),
        Key::Home,
        UP,
        Key::Button(Button::Input),
    ];
    let mut seed = 7_u32;
    let mut random = |count: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) as usize % count
    };
    for round in 0..400 {
        let mut person = Person::new((1 + round % 5) as u8);
        person.press(&[Key::Menu]);
        for _ in 0..60 {
            let key = keys[random(keys.len())];
            person.press(&[key]);
            if random(9) == 0 {
                person.wait(3000);
            }
            if person.orders.last() == Some(&Order::Screen(false)) {
                // The first key only turns the screen on.
                person.press(&[Key::Menu]);
            }
            if person.tv.menu().is_none() {
                person.press(&[Key::Menu]);
            }
            let page = person.page();
            assert!(page.focus.is_none() || page.row().is_some());
        }
        // The way out is never longer than the number of pages, plus one for a single row
        // and one for the keyboard.
        if person.tv.keyboard().is_some() {
            person.press(&[Key::Exit]);
            assert!(person.tv.keyboard().is_none() && person.tv.menu().is_some());
        }
        for _ in 0..6 {
            if person.tv.menu().is_some() {
                person.press(&[Key::Back]);
            }
        }
        assert!(person.tv.menu().is_none());
        assert!(!person.orders.contains(&Order::Off));
    }
}
