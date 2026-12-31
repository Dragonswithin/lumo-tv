// SPDX-License-Identifier: GPL-2.0-or-later
//! The streaming apps as the Hub sees them. `lumo_line::streaming` describes the extra that brings
//! them.
//!
//! To a person they are web apps, so `web` has their visit too: the card, the lock, the start from
//! a phone, the keys and the time to open. This file has what is different. Such an app draws on
//! the layer below the menu, like the Cast receiver, so Base only keeps its own layer clear. Back
//! belongs to the app from its first picture on, because its pages lead back by themselves. Home
//! always leaves it. The receiver uses the same layer and the same frames, so it rests as long as
//! `streaming_open` says so, see `parts`.
use super::{Row, Tv, Value};
use lumo_line::web::App;

pub(super) const KIND: &str = "Streaming app";
const HELP: &str =
    "Runs in the browser that came with this TV. Back works inside the app. Exit opens Lumo Hub.";
/// Also for an app that did not open in time.
pub(super) const CLOSED: &str = "The app closed. Try opening it again.";

impl super::Visit {
    /// The rows on the page of all apps.
    pub(super) fn offer_streaming(&mut self, apps: &[App]) {
        for app in apps {
            let id = format!("web.{}", app.id);
            if self.page.rows.iter().any(|row| row.id == id) {
                continue;
            }
            self.web_offers.push(id.clone());
            let value = Value::Page {
                id: super::web::LINK.into(),
                summary: "Online".into(),
            };
            self.page
                .rows
                .push(Row::new(&id, &app.name, value).with_help(HELP));
        }
    }
}

impl Tv {
    /// The local inventory. It comes before that of the web apps, which fills the page.
    pub fn streaming_found(&mut self, apps: Vec<App>) {
        self.streaming = apps;
    }

    pub(super) fn is_streaming(&self, id: &str) -> bool {
        self.streaming.iter().any(|app| app.id == id)
    }

    /// Whether such an app is open, also while a menu is over it. It may still be starting.
    pub fn streaming_open(&self) -> bool {
        let web = self.hub.as_ref().and_then(|visit| visit.web.as_ref());
        !self.asleep && web.is_some_and(|web| self.is_streaming(web.id()))
    }

    /// Its first picture is on the layer below.
    pub fn web_below(&mut self, ticket: u64) {
        if let Some(visit) = &mut self.hub
            && let Some(web) = &mut visit.web
            && web.ticket == ticket
            && web.show_below()
        {
            visit.presented = false;
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
    }

    /// The app has closed itself, as many do after Back on their first page. The Hub comes back
    /// without a word.
    pub fn web_left(&mut self, ticket: u64) {
        self.close_web(ticket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Input;
    use crate::keys::Key;
    use crate::screen::scene;
    use crate::settings::Settings;
    use crate::settings::cast::GOOGLE_TERMS;
    use crate::settings::general::{HUB, NETWORK};
    use crate::view::WebView;
    use lumo_line::web::Input as Command;
    use std::time::Instant;

    fn app(id: &str) -> App {
        App {
            id: id.into(),
            name: "Films".into(),
            enabled: true,
            online: true,
            saved_login: false,
        }
    }

    fn row(tv: &Tv, id: &str) -> Option<usize> {
        let rows = &tv.hub.as_ref().unwrap().page.rows;
        rows.iter().position(|row| row.id == id)
    }

    /// A TV with a page of the Hub and what is installed.
    fn tv(name: &str, web: Option<&[App]>, streaming: &[App], now: Instant) -> Tv {
        let mut tv = Tv::new(Settings::default(), now);
        tv.found(vec![&HUB, &NETWORK, &GOOGLE_TERMS]);
        tv.select_hub(now);
        tv.hub = Some(Box::new(super::super::Visit {
            name: name.into(),
            read_web: true,
            presented: true,
            visible: true,
            ..Default::default()
        }));
        for app in streaming {
            tv.settings.put_on_hub(&app.id, true);
        }
        tv.streaming_found(streaming.to_vec());
        tv.web_offers(web);
        tv
    }

    /// Somebody has opened the app on the page of all apps.
    fn open(now: Instant) -> (Tv, u64) {
        let mut tv = tv("apps", None, &[app("films")], now);
        let at = row(&tv, "web.films");
        tv.hub.as_mut().unwrap().focus = at;
        tv.presented(&scene(&tv, false));
        tv.act_in_hub(Key::Ok, false, now);
        let ticket = tv.web_visit().unwrap();
        (tv, ticket)
    }

    fn is_below(tv: &Tv) -> bool {
        tv.hub_frame().unwrap().web == Some(WebView::Below)
    }

    fn command(tv: &mut Tv) -> Option<Command> {
        tv.web_command().unwrap().2
    }

    #[test]
    fn a_card_and_a_row_are_there_only_with_the_extra() {
        let now = Instant::now();
        for name in ["apps", "watch"] {
            for web in [None, Some(&[app("photos")][..])] {
                assert_eq!(row(&tv(name, web, &[], now), "web.films"), None);
                let with = tv(name, web, &[app("films")], now);
                assert!(row(&with, "web.films").is_some(), "{name}");
                assert_eq!(row(&with, "web.photos").is_some(), web.is_some());
            }
        }
    }

    #[test]
    fn the_menu_clears_its_layer_only_for_the_first_picture_of_this_visit() {
        let now = Instant::now();
        let (mut tv, ticket) = open(now);
        assert!(tv.streaming_open() && !is_below(&tv));
        tv.presented(&scene(&tv, false));
        assert_eq!(tv.foreground(), None);
        tv.web_below(ticket.wrapping_add(1));
        assert!(!is_below(&tv) && tv.hub_deadline().is_some());
        let before = scene(&tv, false);
        tv.web_below(ticket);
        assert!(is_below(&tv) && tv.hub_deadline().is_none());
        tv.presented(&before);
        assert_eq!(tv.foreground(), None);
        tv.presented(&scene(&tv, false));
        assert_eq!(tv.foreground().as_deref(), Some("web.films"));
        // It says so once, but nothing breaks if it says it again.
        tv.web_below(ticket);
        assert_eq!(tv.foreground().as_deref(), Some("web.films"));
    }

    #[test]
    fn back_leaves_only_an_app_that_still_opens_and_home_always_leaves() {
        let now = Instant::now();
        let (mut tv, _) = open(now);
        tv.presented(&scene(&tv, false));
        tv.act_in_hub(Key::Back, false, now);
        assert!(tv.web_visit().is_none() && !tv.streaming_open());
        let (mut tv, ticket) = open(now);
        tv.web_below(ticket);
        tv.presented(&scene(&tv, false));
        for (key, letter) in [(Key::Back, b'B'), (Key::Back, b'B'), (Key::Down, b'D')] {
            tv.act_in_hub(key, false, now);
            assert_eq!(command(&mut tv), Some(Command::Key(letter)));
        }
        tv.act_in_hub(Key::Exit, false, now);
        assert!(tv.web_visit().is_none() && tv.hub_selected());
    }

    #[test]
    fn a_crash_has_a_sentence_and_an_app_that_closes_itself_has_none() {
        let now = Instant::now();
        for (is_crash, words) in [(true, Some(CLOSED)), (false, None)] {
            let (mut tv, ticket) = open(now);
            tv.web_below(ticket);
            for ticket in [ticket.wrapping_add(1), ticket] {
                assert!(tv.web_visit().is_some());
                match is_crash {
                    true => tv.web_stopped(ticket, now),
                    false => tv.web_left(ticket),
                }
            }
            assert!(tv.web_visit().is_none() && tv.needs_web_offers());
            let notice = scene(&tv, false).notice;
            assert_eq!(notice.as_deref(), words);
        }
        // One that never opens is like a crash.
        let (mut tv, _) = open(now);
        tv.check_hub_time(tv.hub_deadline().unwrap());
        assert!(tv.web_visit().is_none());
        assert_eq!(scene(&tv, false).notice.as_deref(), Some(CLOSED));
    }

    #[test]
    fn another_input_and_standby_close_it() {
        let now = Instant::now();
        let (mut tv, ticket) = open(now);
        tv.web_below(ticket);
        tv.act_in_hub(Key::Exit, false, now);
        assert!(!tv.streaming_open());
        let (mut tv, ticket) = open(now);
        tv.web_below(ticket);
        tv.show_open(Input::HDMI_1, now);
        assert!(!tv.streaming_open() && tv.web_command().is_none());
    }
}
