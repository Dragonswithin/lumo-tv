// SPDX-License-Identifier: GPL-2.0-or-later
//! The pages of this program in the menu of the TV: who is paired, and what an assistant
//! may do.
//!
//! The base asks for them and says what somebody has chosen, in the way that
//! `lumo_line::page` describes. It lets nobody but a person in front of the TV choose
//! anything here, so an assistant cannot give itself more rights.
use crate::phones::{Access, Phone, Phones, Rights};
use lumo_line::page::{Choice, Order, Page, Row, Value, go};

const DEVICES: &str = "devices";
const TEMPORARY: &str = "temporary";
const UNAVAILABLE: &str = "List unavailable";
const RETRY_LIST: &str =
    "The TV cannot read your saved devices. Wait five seconds and open this page again.";
const TEMP_HELP: &str = "Your saved list stays on the TV. If you pair now, only temporary phones will work until the TV restarts.";
/// The page of a device, and the one that asks before the device is removed. The `id` of
/// the device comes behind the word.
const DEVICE: &str = "device ";
const REMOVE: &str = "remove ";

const HOW_TO_PAIR: &str = "Open Lumo Remote on a phone in the same network and choose this TV. The \
                           phone asks for a number, which this screen shows.";
const GONE: &str = "This device is not paired any more.";
const UNSAVED: &str = "The TV cannot save that.";

/// Answer a line of the base.
pub fn answer(phones: &mut Phones, line: &str) -> Vec<String> {
    let Some(order) = Order::read(line) else {
        return vec!["{\"failed\":\"\",\"why\":\"no such order\"}".into()];
    };
    let outcome = match &order {
        Order::Page(id) => page(phones, id).map(|page| page.lines(id)).ok_or(GONE),
        Order::Choose { page, row, choice } => choose(phones, page, row, choice),
    };
    order.answer(outcome)
}

fn page(phones: &Phones, id: &str) -> Option<Page> {
    if id == "library" {
        if phones.waiting() || phones.temporary() {
            return None;
        }
        let rows = phones
            .devices()
            .filter(|p| p.rights == Rights::Control)
            .map(|p| {
                let alias = p.alias();
                let allowed = phones.library_access(&alias) == Access::Allowed;
                Row::new(&alias, &p.display_name(), Value::Switch(allowed))
            })
            .collect();
        return Some(Page {
            title: "Library Access".into(),
            rows,
            ..Page::default()
        });
    }
    if phones.waiting() && matches!(id, "" | DEVICES) {
        let mut rows = vec![
            Row::new("waiting", UNAVAILABLE, Value::Fact(String::new())).with_help(RETRY_LIST),
        ];
        if id.is_empty() {
            rows.push(
                Row::new(
                    TEMPORARY,
                    "Temporary Pairing",
                    Value::Switch(phones.may_pair(false)),
                )
                .with_help(TEMP_HELP),
            );
        }
        return Some(Page {
            title: if id.is_empty() {
                "Phone Control"
            } else {
                "Paired Devices"
            }
            .into(),
            summary: UNAVAILABLE.into(),
            rows,
            ..Page::default()
        });
    }
    let find = |id: &str| phones.list().iter().find(|phone| phone.id == id);
    if let Some(id) = id.strip_prefix(DEVICE) {
        return find(id).map(|phone| device(phone, phones.takes_assistants()));
    }
    if let Some(id) = id.strip_prefix(REMOVE) {
        return find(id).map(remove);
    }
    match id {
        "" => Some(first(phones)),
        DEVICES => Some(devices(phones)),
        _ => None,
    }
}

fn first(phones: &Phones) -> Page {
    let count = phones.devices().count();
    let devices = Value::Page {
        id: DEVICES.into(),
        summary: count.to_string(),
    };
    let mut page = Page {
        title: "Phone Control".into(),
        summary: match count {
            0 => "No devices".into(),
            1 => "1 device".into(),
            _ => format!("{count} devices"),
        },
        rows: vec![
            // The key Link leads here.
            Row::new("pair", "Pair a Phone", Value::Fact("Lumo Remote".into()))
                .with_help(HOW_TO_PAIR),
            Row::new(DEVICES, "Paired Devices", devices)
                .with_help("Phones, other remotes and AI assistants with a key for this TV."),
            Row::new(
                "assistants",
                "AI Assistants",
                Value::Switch(phones.takes_assistants()),
            )
            .with_help(
                "Lets AI assistants look at this TV once they are paired. They only change \
                 something if you allow it for each one.",
            ),
        ],
        ..Page::default()
    };
    if phones.temporary() {
        page.summary = "Until restart".into();
        page.rows[0] =
            Row::new("pair", "Temporary Pairing", Value::Fact(String::new())).with_help(TEMP_HELP);
    }
    page
}

/// What a phone does not do that has never used its new key.
#[cfg(feature = "bluetooth-setup")]
const UNFINISHED: (&str, &str) = (
    "Not finished",
    "This phone hasn’t finished its setup. If it doesn’t within a day, the new pairing is removed.",
);

fn devices(phones: &Phones) -> Page {
    let row = |phone: &Phone| {
        let (summary, help) = match phone.rights {
            #[cfg(feature = "bluetooth-setup")]
            _ if phones.is_unfinished(&phone.id) => UNFINISHED,
            Rights::Control => ("", "It can do everything that a remote control can."),
            Rights::Assist { may_change: false } => ("Can look", "An AI assistant."),
            Rights::Assist { may_change: true } => ("Can change", "An AI assistant."),
        };
        let page = Value::Page {
            id: format!("{DEVICE}{}", phone.id),
            summary: summary.into(),
        };
        Row::new(&phone.id, &phone.name, page).with_help(help)
    };
    let mut rows: Vec<_> = phones.devices().map(row).collect();
    if rows.is_empty() {
        let none = Row::new("none", "No Devices", Value::Fact(String::new()));
        rows.push(none.with_help(HOW_TO_PAIR));
    }
    Page {
        title: "Paired Devices".into(),
        rows,
        ..Page::default()
    }
}

fn device(phone: &Phone, takes_assistants: bool) -> Page {
    let mut rows = Vec::new();
    if let Rights::Assist { may_change } = phone.rights {
        rows.push(Row {
            obstacle: match takes_assistants {
                true => String::new(),
                false => "AI assistants are switched off.".into(),
            },
            help: "Lets this assistant change settings, the input and the volume, and press \
                   keys. Without it, the assistant only looks."
                .into(),
            ..Row::new("change", "Can Change Things", Value::Switch(may_change))
        });
    }
    let page = Value::Page {
        id: format!("{REMOVE}{}", phone.id),
        summary: String::new(),
    };
    rows.push(Row::new("remove", "Remove", page).with_help("Takes the key of this device away."));
    Page {
        title: phone.name.clone(),
        about: match phone.rights {
            Rights::Control => "Phone or remote".into(),
            Rights::Assist { .. } => "AI assistant".into(),
        },
        rows,
        ..Page::default()
    }
}

fn remove(phone: &Phone) -> Page {
    Page {
        title: "Remove This Device?".into(),
        about: phone.name.clone(),
        rows: vec![
            Row::new("back", "Cancel", Value::Leave),
            Row::new("remove", "Remove", Value::Action)
                .with_help("It has to be paired again before it reaches this TV."),
        ],
        ..Page::default()
    }
}

fn choose(
    phones: &mut Phones,
    page: &str,
    row: &str,
    choice: &Choice,
) -> Result<Vec<String>, &'static str> {
    let device = |page: &str, word| page.strip_prefix(word).map(ToOwned::to_owned);
    let known = match (row, choice) {
        (_, Choice::Switch(on)) if page == "library" => phones.set_library(row, Some(*on)),
        (_, Choice::Action) if page == "library-refuse" => phones.set_library(row, None),
        (TEMPORARY, Choice::Switch(on)) if page.is_empty() => Ok(phones.allow_temporary(*on)),
        ("assistants", Choice::Switch(on)) => phones.switch_assistants(*on).map(|()| true),
        ("change", Choice::Switch(on)) => {
            let id = device(page, DEVICE).ok_or(GONE)?;
            phones.allow(&id, *on)
        }
        ("remove", Choice::Action) => {
            let id = device(page, REMOVE).ok_or(GONE)?;
            // If it is gone already, that is what the person wants.
            phones.remove(&id).map_err(|_| UNSAVED)?;
            return Ok(vec![go(DEVICES)]);
        }
        _ => return Err("There is no such row any more."),
    };
    match known {
        Ok(true) => Ok(Vec::new()),
        Ok(false) => Err(GONE),
        Err(_) => Err(UNSAVED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phones::MOST;
    use crate::phones::tests::phones;
    use crate::store::tests::Scratch;
    use lumo_line::language::faults;
    use lumo_line::page::Answer;

    /// The menu of the TV with this program behind it.
    struct Menu(Phones, Scratch);

    impl Menu {
        fn new(name: &str) -> Self {
            let scratch = Scratch::new(name);
            Self(phones(&scratch), scratch)
        }

        fn page(&mut self, id: &str) -> Option<Page> {
            let lines = answer(&mut self.0, &Order::Page(id.into()).line());
            let page = Page::read(&lines, id)?;
            let names = self.0.list().iter().map(|phone| phone.name.clone());
            let faults = faults(&page, &names.collect::<Vec<_>>());
            assert!(faults.is_empty(), "{}", faults.join("\n"));
            Some(page)
        }

        fn choose(&mut self, page: &str, row: &str, choice: Choice) -> Answer {
            let order = Order::Choose {
                page: page.into(),
                row: row.into(),
                choice,
            };
            Answer::read(&answer(&mut self.0, &order.line()))
        }

        /// The rows of a page, each with its value.
        fn rows(&mut self, id: &str) -> Vec<(String, Value)> {
            let rows = self.page(id).unwrap().rows.into_iter();
            rows.map(|row| (row.title, row.value)).collect()
        }
    }

    #[test]
    fn each_device_of_a_full_list_can_be_removed() {
        let mut menu = Menu::new("pages-full");
        let ids: Vec<_> = (0..MOST).map(|number| format!("app-{number}")).collect();
        for id in &ids {
            menu.0.add(id, "Phone").unwrap();
        }
        let rows = menu.page(DEVICES).unwrap().rows;
        assert!(rows.iter().map(|row| &row.id).eq(&ids));
    }

    const DONE: Answer = Answer {
        go: None,
        why: None,
    };

    #[test]
    fn an_unreadable_list_does_not_invite_pairing_or_claim_no_devices() {
        let mut menu = Menu::new("pages-unread");
        let file = menu.1.path().join("phones.json");
        std::fs::create_dir(&file).unwrap();
        menu.0 = Phones::open(menu.1.folder(), |_| ());
        for id in ["", DEVICES] {
            let page = menu.page(id).unwrap();
            assert_eq!(page.summary, UNAVAILABLE);
            assert_eq!(page.rows[0].help, RETRY_LIST);
            assert!(!page.rows.iter().any(|r| r.help == HOW_TO_PAIR));
        }
        assert!(!menu.0.may_pair(false));
        assert_eq!(menu.choose("", TEMPORARY, Choice::Switch(true)), DONE);
        assert!(menu.0.may_pair(false));
        menu.0.add("local", "Phone").unwrap();
        assert_eq!(menu.page("").unwrap().summary, "Until restart");
        assert!(file.is_dir());
    }

    #[test]
    fn the_first_page_counts_the_devices() {
        let mut menu = Menu::new("pages-first");
        assert_eq!(menu.page("").unwrap().summary, "No devices");
        let none = &menu.page(DEVICES).unwrap().rows[0];
        assert!(none.help.contains("Lumo Remote"), "{none:?}");
        for (count, summary) in [(1, "1 device"), (2, "2 devices")] {
            menu.0.add(&format!("app-{count}"), "Phone").unwrap();
            assert_eq!(menu.page("").unwrap().summary, summary);
            assert_eq!(menu.rows(DEVICES).len(), count);
        }
    }

    #[test]
    fn the_owner_allows_an_assistant_to_change_things() {
        let mut menu = Menu::new("pages-allow");
        let key = menu.0.add_assistant("ai 1", "Helper").unwrap();
        menu.0.add("ai 2", "Phone").unwrap();
        let rows = menu.rows(DEVICES);
        let expected = Value::Page {
            id: "device ai 1".into(),
            summary: "Can look".into(),
        };
        assert_eq!(rows[0], ("Helper".into(), expected));
        assert_eq!(menu.rows("device ai 1")[0].1, Value::Switch(false));
        assert_eq!(
            menu.rows("device ai 2").len(),
            1,
            "a phone has no such switch"
        );
        let allow = |menu: &mut Menu, page| menu.choose(page, "change", Choice::Switch(true));
        assert_eq!(allow(&mut menu, "device ai 1"), DONE);
        let rights = menu.0.find(&key).unwrap().rights;
        assert_eq!(rights, Rights::Assist { may_change: true });
        assert_eq!(menu.rows("device ai 1")[0].1, Value::Switch(true));
        for page in ["device ai 2", "device ai 3", "device", ""] {
            assert!(allow(&mut menu, page).why.is_some(), "{page}");
        }
    }

    #[test]
    fn the_owner_switches_all_assistants_off() {
        let mut menu = Menu::new("pages-off");
        menu.0.add_assistant("ai-1", "Helper").unwrap();
        assert_eq!(menu.rows("")[2].1, Value::Switch(true));
        let off = Choice::Switch(false);
        assert_eq!(menu.choose("", "assistants", off), DONE);
        assert_eq!(menu.rows("")[2].1, Value::Switch(false));
        assert!(!phones(&menu.1).takes_assistants(), "it is remembered");
        let row = &menu.page("device ai-1").unwrap().rows[0];
        assert_ne!(row.obstacle, "");
    }

    #[test]
    fn a_device_is_removed_only_after_a_question() {
        let mut menu = Menu::new("pages-remove");
        let key = menu.0.add("app-1", "Phone").unwrap();
        let page = "device app-1";
        let removed = menu.choose(page, "remove", Choice::Action);
        assert!(removed.why.is_some(), "that row only opens the question");
        let rows = menu.rows("remove app-1");
        assert_eq!(rows[0], ("Cancel".into(), Value::Leave));
        let answer = menu.choose("remove app-1", "remove", Choice::Action);
        assert_eq!(answer.go.as_deref(), Some(DEVICES));
        assert_eq!(menu.0.find(&key), None);
        for page in [page, "remove app-1", "other"] {
            assert_eq!(menu.page(page), None, "{page}");
        }
    }

    #[test]
    fn a_person_hears_what_cannot_be_saved() {
        let mut menu = Menu::new("pages-unsaved");
        menu.0.add_assistant("ai-1", "Helper").unwrap();
        std::fs::remove_dir_all(menu.1.path()).unwrap();
        for (page, row, choice) in [
            ("", "assistants", Choice::Switch(false)),
            ("device ai-1", "change", Choice::Switch(true)),
            ("remove ai-1", "remove", Choice::Action),
        ] {
            assert_eq!(menu.choose(page, row, choice).why.as_deref(), Some(UNSAVED));
        }
        assert!(answer(&mut menu.0, "{\"order\":\"state\"}")[0].starts_with("{\"failed\":"));
    }
}
