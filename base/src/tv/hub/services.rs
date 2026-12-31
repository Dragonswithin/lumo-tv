// SPDX-License-Identifier: GPL-2.0-or-later
//! The page with all streaming apps from A to Z, and the one where a person chooses which of them
//! stand on Hub's first page.
//!
//! Every other page of the Hub comes from its own program, which knows nothing of these apps. Base
//! fills both of these from `Tv::streaming`, so a refresh and Back never ask that program for them.
//! `settings::cards` keeps the choice, `cards` shows the chosen ones, and `web` has the visit to an
//! app. `view::hub::browse` draws both pages as tiles and says where the arrows lead.
use super::{Key, Place, Row, Tv, Value, Visit};
use crate::language;
use crate::view::PlayerLayout;
use lumo_line::hub::STREAMING;
use lumo_line::streaming::App;

/// All of them. OK opens one.
pub(crate) const ALL: &str = "streaming";
/// The same ones. OK puts one on the first page or takes it away.
pub(crate) const CHOICE: &str = "streaming.choice";
/// The card on the first page that opens `ALL`, and the button there that opens `CHOICE`.
pub(super) const LINK: &str = "tv.streaming";
pub(crate) const CHOOSE: &str = "tv.streaming-choice";
pub(super) const SWITCH: &str = "tv.streaming-switch";

const TITLE: &str = "Streaming Apps";
/// The title has no room on the card.
pub(crate) const CARD: &str = "Streaming";
const CHOICE_TITLE: &str = "Apps on Lumo Hub";
const FULL: &str = "Lumo Hub has no room for another streaming app. Take one away first.";

fn link(id: &str, title: &str, target: &str, summary: &str) -> Row {
    let value = Value::Page {
        id: target.into(),
        summary: summary.into(),
    };
    Row::new(id, title, value)
}

pub(super) fn card() -> Row {
    link(ALL, CARD, LINK, "").with_help("All of them, from A to Z")
}

impl Visit {
    pub(super) fn on_services(&self) -> bool {
        matches!(self.name.as_str(), ALL | CHOICE)
    }

    fn fill_services(&mut self, apps: &[App], is_on_hub: impl Fn(&str) -> bool) {
        let keep = self.row().map(|row| row.id.clone());
        let is_choice = self.name == CHOICE;
        let mut apps: Vec<_> = apps.iter().collect();
        apps.sort_by_cached_key(|app| (app.name.to_lowercase(), app.id.clone()));
        let tile = |app: &App| {
            let id = format!("web.{}", app.id);
            match is_choice {
                true if is_on_hub(&app.id) => link(&id, &app.name, SWITCH, "On Lumo Hub"),
                true => link(&id, &app.name, SWITCH, ""),
                false => link(&id, &app.name, super::web::LINK, ""),
            }
        };
        let page = &mut self.page;
        page.title = if is_choice { CHOICE_TITLE } else { TITLE }.into();
        page.rows = apps.into_iter().map(tile).collect();
        self.web_offers = page.rows.iter().map(|row| row.id.clone()).collect();
        if !is_choice && !page.rows.is_empty() {
            page.rows.push(link(CHOOSE, "Choose for Hub", CHOOSE, ""));
        }
        let at = keep.and_then(|id| page.rows.iter().position(|row| row.id == id));
        self.focus = (!page.rows.is_empty()).then_some(at.unwrap_or(0));
        self.read_web = false;
        self.presented = false;
    }

    /// Where an arrow leads among the tiles.
    pub(super) fn service_focus(&self, key: Key, at: usize) -> usize {
        PlayerLayout::services(&self.page.rows).map_or(at, |layout| layout.moved(at, key))
    }
}

impl Tv {
    /// Fill the page of this visit again. The new ticket makes sure that it is drawn before OK works.
    pub(super) fn refresh_services(&mut self) {
        let settings = &self.settings;
        if let Some(visit) = &mut self.hub {
            visit.fill_services(&self.streaming, |id| settings.is_on_hub(id));
            self.hub_ticket = self.hub_ticket.wrapping_add(1);
        }
    }

    /// Open `ALL` from the first page, or `CHOICE` from there.
    pub(super) fn open_services(&mut self, name: &str) {
        if let Some(visit) = &mut self.hub {
            let from: Place = visit.place();
            visit.history.push(from);
            visit.name = name.into();
            visit.focus = None;
            self.refresh_services();
        }
    }

    /// Whether Back went from `CHOICE` to `ALL`. From there it leads to a page of the Hub's program.
    pub(super) fn leave_choice(&mut self) -> bool {
        let Some(visit) = self.hub.as_mut().filter(|visit| visit.name == CHOICE) else {
            return false;
        };
        let Some(before) = visit.history.pop_if(|place| place.name == ALL) else {
            return false;
        };
        visit.name = before.name;
        self.refresh_services();
        if let Some(visit) = &mut self.hub {
            let rows = &visit.page.rows;
            let at = rows
                .iter()
                .position(|row| Some(&row.id) == before.row.as_ref());
            visit.focus = at.or(visit.focus);
        }
        true
    }

    /// OK on a tile of `CHOICE`.
    pub(super) fn switch_service(&mut self, row: &str, now: std::time::Instant) {
        let Some(id) = row.strip_prefix("web.") else {
            return;
        };
        let shown = !self.settings.is_on_hub(id);
        let on_hub = |app: &&App| self.settings.is_on_hub(&app.id);
        if shown && self.streaming.iter().filter(on_hub).count() >= STREAMING {
            self.say(FULL, now);
            return;
        }
        self.settings.put_on_hub(id, shown);
        self.refresh_services();
    }

    /// The names of the apps stay as they are in every language.
    pub(super) fn describe_services(&self, visit: &Visit, page: &mut super::Page) {
        if !visit.on_services() || visit.has_app() {
            return;
        }
        page.title = language::tell(&page.title);
        for row in &mut page.rows {
            let is_locked = visit.needs_pin(self, row);
            if let Value::Page { summary, .. } = &mut row.value {
                *summary = match is_locked {
                    true => language::say("PIN required").into(),
                    false => language::tell(summary),
                };
            }
        }
    }

    /// The streaming apps for the first page. `wanted` is one that a phone starts right now, which
    /// has to be there for that.
    pub(super) fn cards_of_services(&self, wanted: Option<&str>) -> Vec<App> {
        let is_wanted = |app: &App| wanted.and_then(|id| id.strip_prefix("web.")) == Some(&app.id);
        let is_shown = |app: &&App| self.settings.is_on_hub(&app.id) || is_wanted(app);
        self.streaming.iter().filter(is_shown).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::ROOT;
    use super::super::streaming::tests::app;
    use super::*;
    use crate::screen::scene;
    use crate::settings::Settings;
    use crate::settings::general::HUB;
    use lumo_line::hub::Sockets;
    use lumo_line::page::{Order, Page};
    use std::time::Instant;

    /// The first page of a Hub with these apps, as after its program has answered.
    fn tv(apps: Vec<App>, now: Instant) -> Tv {
        let mut tv = Tv::new(Settings::default(), now);
        tv.found(vec![&HUB]);
        tv.streaming_found(apps);
        tv.open_hub(now);
        first_page(&mut tv, now);
        tv
    }

    fn first_page(tv: &mut Tv, now: Instant) {
        let ask = tv.ask_hub().unwrap();
        let Order::Page(address) = &ask.order else {
            panic!("no page")
        };
        assert_eq!(Sockets::read(address).unwrap().1, ROOT);
        let page = Page {
            title: "Apps and inputs".into(),
            rows: vec![
                link("store", "App Store", "store", ""),
                link("inputs", "Inputs", "devices", ""),
                link("settings", "Settings", "tools", ""),
            ],
            ..Page::default()
        };
        let lines = Some(ask.order.answer(Ok(page.lines(address))));
        tv.hear_hub(&crate::guest::Reply { ask, lines }, now);
        assert!(tv.needs_web_offers());
        tv.web_offers(Some(&[]));
    }

    fn rows(tv: &Tv) -> Vec<String> {
        let page = tv.hub_frame().unwrap().page;
        page.rows.into_iter().map(|row| row.id).collect()
    }

    fn focus(tv: &Tv) -> String {
        tv.hub.as_ref().unwrap().row().unwrap().id.clone()
    }

    fn press(tv: &mut Tv, keys: &[Key], now: Instant) {
        for key in keys {
            tv.presented(&scene(tv, false));
            tv.act_in_hub(*key, false, now);
        }
    }

    fn some() -> Vec<App> {
        vec![
            app("tubi", "Tubi"),
            app("arte", "arte"),
            app("prime-video", "Prime Video"),
            app("bbc", "BBC"),
        ]
    }

    #[test]
    fn the_first_page_has_the_usual_apps_and_the_way_to_all_of_them() {
        let now = Instant::now();
        let first = [
            "web.tubi",
            "web.prime-video",
            ALL,
            "store",
            "inputs",
            "settings",
        ];
        let mut tv = tv(some(), now);
        assert_eq!(rows(&tv), first);
        press(&mut tv, &[Key::Right, Key::Right, Key::Ok], now);
        assert_eq!(
            rows(&tv),
            ["web.arte", "web.bbc", "web.prime-video", "web.tubi", CHOOSE]
        );
        assert_eq!(focus(&tv), "web.arte");
        // Nothing here comes from the Hub's program, also when a value of the TV changes.
        tv.refresh_hub(now);
        assert!(tv.ask_hub().is_none());
        press(&mut tv, &[Key::Back], now);
        first_page(&mut tv, now);
        assert_eq!(
            (rows(&tv), focus(&tv)),
            (first.map(String::from).into(), ALL.into())
        );
        assert_eq!(
            rows(&super::tests::tv(vec![], now)),
            ["store", "inputs", "settings"]
        );
    }

    #[test]
    fn a_person_chooses_what_stands_on_the_first_page() {
        let now = Instant::now();
        let mut tv = tv(some(), now);
        press(&mut tv, &[Key::Right, Key::Right, Key::Ok, Key::Up], now);
        assert_eq!(focus(&tv), CHOOSE);
        press(&mut tv, &[Key::Ok], now);
        assert_eq!(
            rows(&tv),
            ["web.arte", "web.bbc", "web.prime-video", "web.tubi"]
        );
        press(&mut tv, &[Key::Ok, Key::Right, Key::Right, Key::Ok], now);
        assert_eq!(focus(&tv), "web.prime-video");
        assert!(tv.settings.is_on_hub("arte") && !tv.settings.is_on_hub("prime-video"));
        press(&mut tv, &[Key::Back], now);
        assert_eq!((rows(&tv).len(), focus(&tv)), (5, CHOOSE.into()));
        press(&mut tv, &[Key::Back], now);
        first_page(&mut tv, now);
        assert_eq!(rows(&tv)[..3], ["web.tubi", "web.arte", ALL]);
    }

    #[test]
    fn the_first_page_does_not_fill_up_without_end() {
        let now = Instant::now();
        let apps = (0..100).map(|n| app(&format!("a{n}"), &format!("App {n}")));
        let mut tv = tv(apps.collect(), now);
        for n in 0..STREAMING {
            tv.settings.put_on_hub(&format!("a{n}"), true);
        }
        // The first line has App 0, 1, 10 and 11, and the next one begins with App 12.
        press(
            &mut tv,
            &[Key::Ok, Key::Up, Key::Ok, Key::Down, Key::Ok],
            now,
        );
        assert_eq!(focus(&tv), "web.a12");
        assert_eq!(tv.cards_of_services(None).len(), STREAMING);
        assert_eq!(scene(&tv, false).notice.as_deref(), Some(FULL));
        // A phone can start one that is not there.
        assert_eq!(tv.cards_of_services(Some("web.a99")).len(), STREAMING + 1);
    }

    #[test]
    fn a_locked_app_asks_for_the_pin_here_too() {
        let now = Instant::now();
        let mut tv = tv(some(), now);
        tv.set_pin(Some("4711")).unwrap();
        tv.settings.lock_app("web.arte", true);
        press(&mut tv, &[Key::Right, Key::Right, Key::Ok], now);
        let page = tv.hub_frame().unwrap().page;
        let Value::Page { summary, .. } = &page.rows[0].value else {
            panic!("no tile")
        };
        assert_eq!(
            (summary.as_str(), focus(&tv)),
            ("PIN required", "web.arte".into())
        );
        press(&mut tv, &[Key::Ok], now);
        assert!(tv.web_visit().is_none() && tv.keyboard().is_some_and(|k| k.is_pin()));
    }

    #[test]
    fn a_phone_starts_an_app_that_is_not_on_the_first_page() {
        let now = Instant::now();
        for from_page in [false, true] {
            let mut tv = tv(some(), now);
            if from_page {
                press(&mut tv, &[Key::Right, Key::Right, Key::Ok], now);
            } else {
                tv.press(Key::Socket(crate::input::Input::HDMI_1), now);
            }
            tv.presented(&scene(&tv, false));
            assert!(tv.prepare_shortcut("web.arte", now), "{from_page}");
            let ticket = tv.shortcut().unwrap().0.to_string();
            first_page(&mut tv, now);
            assert_eq!(focus(&tv), "web.arte");
            tv.presented(&scene(&tv, false));
            assert!(tv.take_shortcut("web.arte", &ticket, now));
            assert_eq!(tv.web_command().unwrap().1, "arte");
            assert!(tv.streaming_open());
            // Its card was there for the start only.
            tv.web_left(tv.web_visit().unwrap());
            tv.web_offers(Some(&[]));
            assert!(!rows(&tv).contains(&"web.arte".to_owned()));
        }
    }

    #[test]
    fn a_phone_goes_from_one_streaming_app_to_another() {
        let now = Instant::now();
        let mut tv = tv(some(), now);
        press(&mut tv, &[Key::Ok], now);
        let first = tv.web_visit().unwrap();
        assert_eq!(tv.web_command().unwrap().1, "tubi");
        tv.web_below(first);
        tv.presented(&scene(&tv, false));
        assert_eq!(tv.foreground().as_deref(), Some("web.tubi"));
        // An app behind a lock changes nothing.
        tv.set_pin(Some("4711")).unwrap();
        tv.settings.lock_app("web.bbc", true);
        assert!(!tv.prepare_shortcut("web.bbc", now) && tv.streaming_open());
        assert!(tv.prepare_shortcut("web.arte", now));
        assert!(!tv.streaming_open() && tv.web_command().is_none());
        let ticket = tv.shortcut().unwrap().0.to_string();
        first_page(&mut tv, now);
        tv.presented(&scene(&tv, false));
        assert!(tv.take_shortcut("web.arte", &ticket, now));
        // The first one says only now that it has ended.
        tv.web_left(first);
        assert_eq!(tv.web_command().unwrap().1, "arte");
        assert!(tv.streaming_open());
        // One that is not there any more leads to the first page, and nothing comes back.
        tv.web_below(tv.web_visit().unwrap());
        tv.presented(&scene(&tv, false));
        assert!(tv.prepare_shortcut("web.gone", now));
        first_page(&mut tv, now);
        assert!(tv.shortcut().is_none() && !tv.streaming_open());
        assert!(tv.hub_selected());
    }

    #[test]
    fn an_app_opens_from_the_page_and_leads_back_to_its_tile() {
        let now = Instant::now();
        let mut tv = tv(some(), now);
        press(
            &mut tv,
            &[Key::Right, Key::Right, Key::Ok, Key::Right, Key::Ok],
            now,
        );
        let ticket = tv.web_visit().unwrap();
        assert_eq!(tv.web_command().unwrap().1, "bbc");
        assert!(tv.streaming_open());
        tv.web_below(ticket);
        tv.web_left(ticket);
        assert!(tv.needs_web_offers());
        tv.presented(&scene(&tv, false));
        assert!(!tv.hub_ready());
        tv.web_offers(Some(&[]));
        tv.presented(&scene(&tv, false));
        assert!(tv.hub_ready());
        assert_eq!((rows(&tv).len(), focus(&tv)), (5, "web.bbc".into()));
    }
}
