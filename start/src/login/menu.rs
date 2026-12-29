// SPDX-License-Identifier: GPL-2.0-or-later
//! The page about root access in the menu of the TV: whether Lumo's own login is on, and which
//! computers have a key for it.
//!
//! `lumo-base` asks for the pages and says what somebody has chosen, see `lumo_line::page`. It
//! lets nobody but a person in front of the TV change anything here. This module only knows
//! what the pages say and which `Step` follows from a choice. `super::Login` takes the step.
use super::keys::Key;
use lumo_line::page::{Choice, Page, Row, Value};

const SWITCH: &str = "on";
/// Asks before the last way in goes.
const LAST: &str = "off";
/// The page of a key, and the one that asks before the key goes. The `id` of the key comes
/// behind the word.
const KEY: &str = "key ";
const REMOVE: &str = "remove ";

pub const GONE: &str = "This key is not there any more.";

/// What the pages depend on.
pub struct State {
    pub is_on: bool,
    /// Where the login answers while it is on.
    pub port: u16,
    pub keys: Vec<Key>,
    /// Whether another login answers, most likely the owner's own.
    pub has_other: bool,
    /// Whether the running release has keys that the next start brings back if none is left.
    /// Only the switch keeps everybody out then.
    pub brings_keys: bool,
}

/// What comes of a choice.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Only another page.
    Show(&'static str),
    Switch(bool),
    /// Forget the key with this `id`.
    Remove(String),
}

pub fn page(state: &State, id: &str) -> Option<Page> {
    let find = |id: &str| state.keys.iter().find(|key| key.id() == id);
    if let Some(id) = id.strip_prefix(KEY) {
        return find(id).map(about);
    }
    if let Some(id) = id.strip_prefix(REMOVE) {
        return find(id).map(|key| remove(key, state));
    }
    match id {
        "" => Some(first(state)),
        LAST => Some(last()),
        _ => None,
    }
}

fn first(state: &State) -> Page {
    let help = format!(
        "While this is on, computers with a key on this page can log in as root over the network, \
         on port {}. There is no password.",
        state.port
    );
    let switch = Row::new(SWITCH, "Login", Value::Switch(state.is_on)).with_help(&help);
    let key = |key: &Key| {
        let page = Value::Page {
            id: format!("{KEY}{}", key.id()),
            summary: key.kind().into(),
        };
        Row::new(key.id(), key.name(), page).with_help(match state.is_on {
            true => "Whoever has this key can log in.",
            false => "Whoever has this key can log in once the login is on.",
        })
    };
    let mut rows = vec![switch];
    rows.extend(state.keys.iter().map(key));
    if state.keys.is_empty() {
        let none = Row::new("none", "No Keys", Value::Fact(String::new()));
        rows.push(
            none.with_help(
                "Nobody can log in here. A computer brings its key when it installs Lumo.",
            ),
        );
    }
    Page {
        title: "Root Access".into(),
        summary: match state.keys.len() {
            _ if !state.is_on => "Off".into(),
            0 => "No keys".into(),
            1 => "1 key".into(),
            count => format!("{count} keys"),
        },
        rows,
        ..Page::default()
    }
}

fn last() -> Page {
    Page {
        title: "Turn Off the Last Login?".into(),
        rows: vec![
            Row::new("back", "Cancel", Value::Leave)
                .with_help("The login stays on. No other one answers on port 22 of this TV."),
            Row::new(LAST, "Turn Off", Value::Action).with_help(
                "After this, no computer can log in before somebody turns it on again here, with \
                 the remote. The keys stay.",
            ),
        ],
        ..Page::default()
    }
}

fn about(key: &Key) -> Page {
    let page = Value::Page {
        id: format!("{REMOVE}{}", key.id()),
        summary: String::new(),
    };
    Page {
        title: key.name().into(),
        rows: vec![
            Row::new("kind", "Kind", Value::Fact(key.kind().into())),
            Row::new("end", "Ends With", Value::Fact(key.end().into()))
                .with_help("The last letters of the key in its file, before the name."),
            Row::new("remove", "Remove", page).with_help("Takes this key away from the TV."),
        ],
        ..Page::default()
    }
}

fn remove(key: &Key, state: &State) -> Page {
    let is_last = state.keys.len() == 1;
    let help = match is_last {
        true if state.brings_keys => {
            "It is the last key, but the one from the installer comes back at the next start. \
             Turn off Login to keep everybody out."
        }
        true => {
            "It is the last key, so nobody can use Lumo's login after this. Only the installer \
             on a computer brings a new one."
        }
        false => "It cannot be used here any more. Everybody else has to log in again.",
    };
    Page {
        title: "Remove This Key?".into(),
        about: key.name().into(),
        rows: vec![
            Row::new("back", "Cancel", Value::Leave).with_help("The key stays."),
            Row::new("remove", "Remove", Value::Action).with_help(help),
        ],
        ..Page::default()
    }
}

pub fn choose(state: &State, page: &str, row: &str, choice: &Choice) -> Result<Step, &'static str> {
    match (page, row, choice) {
        // Without a key it is no way in, so nothing goes with it.
        ("", SWITCH, Choice::Switch(false))
            if state.is_on && !state.keys.is_empty() && !state.has_other =>
        {
            Ok(Step::Show(LAST))
        }
        ("", SWITCH, Choice::Switch(on)) => Ok(Step::Switch(*on)),
        (LAST, LAST, Choice::Action) => Ok(Step::Switch(false)),
        (page, "remove", Choice::Action) => match page.strip_prefix(REMOVE) {
            // If it is gone already, that is what the person wants.
            Some(id) => Ok(Step::Remove(id.into())),
            None => Err(GONE),
        },
        _ => Err("There is no such row any more."),
    }
}

#[cfg(test)]
mod tests {
    use super::super::keys;
    use super::*;
    use lumo_line::language::faults;

    fn state(text: &str) -> State {
        State {
            port: 2222,
            is_on: true,
            keys: keys::list(text),
            has_other: true,
            brings_keys: false,
        }
    }

    const TWO: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB owner@desk\nssh-rsa AAAAB3Nz\n";

    /// The titles of the rows, as the menu gets them.
    fn titles(state: &State, id: &str) -> Vec<String> {
        let page = Page::read(&page(state, id).unwrap().lines(id), id).unwrap();
        let keys = state.keys.iter();
        let own = keys.flat_map(|key| [key.name(), key.kind(), key.end()].map(String::from));
        let faults = faults(&page, &own.collect::<Vec<_>>());
        assert!(faults.is_empty(), "{}", faults.join("\n"));
        page.rows.into_iter().map(|row| row.title).collect()
    }

    #[test]
    fn the_page_names_each_key_and_can_remove_it() {
        let state = state(TWO);
        assert_eq!(
            titles(&state, ""),
            ["Login", "owner@desk", "Key Without a Name"]
        );
        let first = page(&state, "").unwrap();
        assert_eq!(first.summary, "2 keys");
        let Value::Page { id, .. } = &first.rows[1].value else {
            panic!("no page for the key");
        };
        assert_eq!(titles(&state, id), ["Kind", "Ends With", "Remove"]);
        let about = page(&state, id).unwrap();
        let Value::Page { id, .. } = &about.rows[2].value else {
            panic!("no question before it goes");
        };
        assert_eq!(titles(&state, id), ["Cancel", "Remove"]);
        let step = choose(&state, id, "remove", &Choice::Action);
        assert_eq!(step, Ok(Step::Remove(state.keys[0].id().into())));
        assert!(page(&state, "key other").is_none());
    }

    #[test]
    fn the_last_way_in_goes_only_after_a_question() {
        let off = |state: &State| choose(state, "", "on", &Choice::Switch(false));
        let mut state = state(TWO);
        assert_eq!(off(&state), Ok(Step::Switch(false)));
        state.has_other = false;
        assert_eq!(off(&state), Ok(Step::Show("off")));
        assert_eq!(titles(&state, "off"), ["Cancel", "Turn Off"]);
        let sure = choose(&state, "off", "off", &Choice::Action);
        assert_eq!(sure, Ok(Step::Switch(false)));
        state.keys.clear();
        assert_eq!(off(&state), Ok(Step::Switch(false)));
    }

    #[test]
    fn a_last_key_that_comes_back_is_not_said_to_be_gone() {
        let help = |state: &State| {
            let id = format!("{REMOVE}{}", state.keys[0].id());
            assert_eq!(titles(state, &id), ["Cancel", "Remove"]);
            page(state, &id).unwrap().rows.remove(1).help
        };
        let mut one = state("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB owner@desk\n");
        assert!(help(&one).contains("nobody can use Lumo's login"));
        one.brings_keys = true;
        assert!(help(&one).contains("comes back at the next start"));
        let mut two = state(TWO);
        two.brings_keys = true;
        assert!(help(&two).starts_with("It cannot be used here any more."));
    }

    #[test]
    fn it_comes_back_with_the_same_switch() {
        let mut state = state(TWO);
        (state.is_on, state.has_other) = (false, false);
        assert_eq!(page(&state, "").unwrap().summary, "Off");
        assert_eq!(titles(&state, "").len(), 3);
        let on = choose(&state, "", "on", &Choice::Switch(true));
        assert_eq!(on, Ok(Step::Switch(true)));
    }

    #[test]
    fn a_tv_without_keys_says_where_they_come_from() {
        let state = state("");
        assert_eq!(titles(&state, ""), ["Login", "No Keys"]);
        assert_eq!(page(&state, "").unwrap().summary, "No keys");
        assert!(choose(&state, "", "none", &Choice::Action).is_err());
    }
}
