// SPDX-License-Identifier: GPL-2.0-or-later
//! The streaming apps as the Hub sees them. `lumo_line::streaming` describes the extra that brings
//! them.
//!
//! To a person they are web apps, so `web` has their visit too: the card, the lock, the start from
//! a phone, the keys and the time to open. This file has what is different. Back belongs to the app
//! from its first picture on, because its pages lead back by themselves. Home always leaves it.
//!
//! An app in the TV's own browser draws on the layer below the menu, like the Cast receiver, so Base
//! only keeps its own layer clear. The receiver uses the same layer and the same frames, so it rests
//! as long as `streaming_open` says so, see `parts`. An app in the Web Engine sends its pictures like
//! any web app, and the receiver stays. It may play films from its opening on, see `web_may_play`.
use super::{Row, Tv, Value};
use lumo_line::streaming::{App, Browser};

pub(super) const KIND: &str = "Streaming app";
const HELP: &str =
    "Runs in software that came with this TV. Back works inside the app. Exit opens Lumo Hub.";
const HELP_LUMO: &str = "Runs in Lumo Web Engine. Back works inside the app. Exit opens Lumo Hub.";
const HELP_KEPT: &str =
    "What this app keeps on the TV, such as who is signed in. You can remove it here.";
pub(super) const REMOVE: (&str, &str) = (
    "Remove sign-in",
    "Remove everything that this app keeps on the TV. You’ll need to sign in again here. Other devices keep their sign-ins.",
);
/// Also for an app that did not open in time.
pub(super) const CLOSED: &str = "The app closed. Try opening it again.";

impl super::Visit {
    /// The rows on the page of all apps, from A to Z. Under an app in `kept` is one for its sign-in.
    pub(super) fn offer_streaming(&mut self, apps: &[App], kept: &[String]) {
        let mut apps: Vec<_> = apps.iter().collect();
        apps.sort_by_cached_key(|app| (app.name.to_lowercase(), app.id.clone()));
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
            let help = match app.browser {
                Browser::Original | Browser::Cobalt | Browser::Netflix => HELP,
                Browser::Lumo => HELP_LUMO,
            };
            self.page
                .rows
                .push(Row::new(&id, &app.name, value).with_help(help));
            if kept.contains(&app.id) {
                let id = format!("account.{}", app.id);
                self.web_offers.push(id.clone());
                let title = format!("{} sign-in", app.name);
                let value = Value::Page {
                    id: "tv.account".into(),
                    summary: "Saved".into(),
                };
                self.page
                    .rows
                    .push(Row::new(&id, &title, value).with_help(HELP_KEPT));
            }
        }
    }
}

impl super::Visit {
    /// There can be a hundred of them. What else is on the page, such as the locks, comes before them.
    pub(super) fn put_streaming_last(&mut self, apps: &[App]) {
        self.page.rows.sort_by_key(|row| {
            let id = row.id.strip_prefix("web.");
            let id = id.or_else(|| row.id.strip_prefix("account."));
            id.is_some_and(|id| apps.iter().any(|app| app.id == id))
        });
    }
}

impl Tv {
    /// The local inventory. It comes before that of the web apps, which fills the page.
    pub fn streaming_found(&mut self, apps: Vec<App>) {
        self.streaming = apps;
    }

    /// The ids of those that keep something on the TV, from the same look.
    pub fn streaming_kept(&mut self, ids: Vec<String>) {
        self.streaming_kept = ids;
    }

    /// The app of the list that is open, also while a menu is over it. It may still be starting.
    pub(super) fn service_open(&self) -> Option<&App> {
        let web = self.hub.as_ref()?.web.as_ref()?;
        self.streaming.iter().find(|app| app.id == web.id())
    }

    /// Whether a program of the original is open, the TV's own browser, Cobalt or Netflix's, and needs
    /// the layer below. `lumo-streaming` runs both.
    pub fn streaming_open(&self) -> bool {
        let app = self.service_open();
        !self.asleep && app.is_some_and(|app| app.browser != Browser::Lumo)
    }

    /// Whether an app of the list is open. It may close itself.
    pub fn may_close_itself(&self) -> bool {
        self.service_open().is_some()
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
pub(super) mod tests {
    use super::*;
    use crate::input::Input;
    use crate::keys::Key;
    use crate::screen::scene;
    use crate::settings::Settings;
    use crate::settings::cast::GOOGLE_TERMS;
    use crate::settings::general::{HUB, NETWORK};
    use crate::view::WebView;
    use lumo_line::web::{App as WebApp, Input as Command};
    use std::time::Instant;

    pub(in crate::tv::hub) fn app(id: &str, name: &str) -> App {
        App {
            id: id.into(),
            name: name.into(),
            start: String::new(),
            hosts: Vec::new(),
            browser: Browser::Original,
            size: Default::default(),
            webgl: false,
            device: false,
        }
    }

    fn row(tv: &Tv, id: &str) -> Option<usize> {
        let rows = &tv.hub.as_ref().unwrap().page.rows;
        rows.iter().position(|row| row.id == id)
    }

    /// A TV with a page of the Hub and what is installed.
    fn tv(name: &str, web: Option<&[WebApp]>, streaming: &[App], now: Instant) -> Tv {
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
        let mut tv = tv("apps", None, &[app("films", "Films")], now);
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
        let photos = WebApp {
            id: "photos".into(),
            name: "Photos".into(),
            enabled: true,
            online: true,
            saved_login: false,
        };
        for name in ["apps", "watch"] {
            for web in [None, Some(&[photos.clone()][..])] {
                assert_eq!(row(&tv(name, web, &[], now), "web.films"), None);
                let with = tv(name, web, &[app("films", "Films")], now);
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
    fn an_app_in_the_web_engine_leaves_the_layer_below_to_the_receiver() {
        let now = Instant::now();
        let (mut tv, ticket) = open(now);
        for original in [Browser::Original, Browser::Cobalt, Browser::Netflix] {
            tv.streaming[0].browser = original;
            assert!(tv.streaming_open());
        }
        tv.streaming[0].browser = Browser::Lumo;
        assert!(!tv.streaming_open() && tv.may_close_itself());
        // It closes itself without a word, and a failure has the same sentence as in the other browser.
        let mut failed = open(now).0;
        failed.streaming[0].browser = Browser::Lumo;
        tv.web_left(ticket);
        assert!(tv.web_visit().is_none() && scene(&tv, false).notice.is_none());
        failed.web_stopped(failed.web_visit().unwrap(), now);
        assert_eq!(scene(&failed, false).notice.as_deref(), Some(CLOSED));
        assert!(!failed.may_close_itself());
    }

    #[test]
    fn a_service_may_play_before_any_key_and_the_same_page_elsewhere_may_not() {
        let (mut tv, ticket) = open(Instant::now());
        tv.streaming[0].browser = Browser::Lumo;
        assert!(tv.web_may_play(ticket) && !tv.web_may_play(ticket + 1));
        // The list decides, not the name or the page.
        tv.streaming.clear();
        assert!(!tv.web_may_play(ticket));
    }

    #[test]
    fn a_hundred_apps_come_after_everything_else_on_the_page_of_all_apps() {
        let now = Instant::now();
        let mut apps: Vec<_> = (0..98)
            .map(|n| app(&format!("a{n}"), &format!("Service {n:02}")))
            .collect();
        apps.reverse();
        let mut tv = tv("apps", None, &apps, now);
        tv.set_pin(Some("1919")).unwrap();
        for installed in [None, Some([].as_slice())] {
            tv.hub.as_mut().unwrap().read_web = true;
            tv.streaming_kept(vec!["a7".into()]);
            tv.web_offers(installed);
            let first = row(&tv, "web.a0").unwrap();
            assert!(row(&tv, super::super::locks::LINK).unwrap() < first);
            // From A to Z, and what an app keeps stays under it.
            assert_eq!(row(&tv, "web.a7"), Some(first + 7));
            assert_eq!(row(&tv, "account.a7"), Some(first + 8));
            assert_eq!(row(&tv, "web.a97"), Some(first + 98));
            let rows = &tv.hub.as_ref().unwrap().page.rows;
            assert_eq!(rows.len(), first + 99);
        }
    }

    #[test]
    fn what_an_app_keeps_goes_only_after_two_visible_choices() {
        let now = Instant::now();
        let apps = [app("films", "Films"), app("plex", "Plex")];
        let mut tv = tv("apps", None, &apps, now);
        assert!(row(&tv, "account.plex").is_none());
        let refresh = |tv: &mut Tv, kept: &[&str]| {
            tv.hub.as_mut().unwrap().read_web = true;
            tv.streaming_kept(kept.iter().map(|id| id.to_string()).collect());
            tv.web_offers(None);
        };
        refresh(&mut tv, &["plex"]);
        // It is right under its app, and only there.
        let at = row(&tv, "account.plex").unwrap();
        assert_eq!(row(&tv, "web.plex"), Some(at - 1));
        assert!(row(&tv, "account.films").is_none());
        tv.hub.as_mut().unwrap().focus = Some(at);
        let press = |tv: &mut Tv, key| {
            tv.hub.as_mut().unwrap().presented = true;
            tv.act_in_hub(key, false, now);
        };
        press(&mut tv, Key::Ok);
        let rows = &tv.hub.as_ref().unwrap().page.rows;
        assert_eq!([&*rows[0].id, &*rows[1].title], ["keep", REMOVE.0]);
        press(&mut tv, Key::Ok);
        assert!(tv.forget_command().is_none());
        for key in [Key::Ok, Key::Down, Key::Ok] {
            press(&mut tv, key);
        }
        let (ticket, id) = tv.forget_command().unwrap();
        assert_eq!(id, "plex");
        tv.forget_result(ticket, true, now);
        refresh(&mut tv, &[]);
        assert!(row(&tv, "account.plex").is_none() && row(&tv, "web.plex").is_some());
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
