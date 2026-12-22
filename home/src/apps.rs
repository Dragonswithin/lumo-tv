// SPDX-License-Identifier: GPL-2.0-or-later
//! The TV's streaming apps: which one is open, and opening one for a phone.
//!
//! An app has the number of its kind (`NAME_SPACE`), a name within it (`APP_ID`)
//! and what it should open (`MESSAGE`), usually a web address. A phone often sends
//! only the first two, because the TV has a list of the addresses. VIZIO wrote that
//! list and may have moved an app to another kind since the phone learned about it.
//! `List::read` takes the TV's own copy, for each request again, since a download
//! can replace it at any time. No address of it is part of Lumo.
//!
//! Lumo opens an app only after the owner has accepted the TV's terms for apps, and
//! never answers them for the owner. It asks the TV to pause its recognition of what
//! is on the screen first. The original manager does that for some apps and starts
//! the recognition again for others. Lumo never starts it.
//!
//! Lumo's own pages come first and are not here (launch.rs). Apps of the Cast
//! receiver, which belong to the sending phone, are not either. Apart from
//! `List::read`, this module does no I/O and does not know who is asking.
use crate::remote::{APP, LAUNCH};
use crate::state::updating;
use crate::status::Refusal;
use crate::tv::{INPUTS, Reply, Tv, selected};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Kinds of apps. Pages open in the TV's browser. `OLD_PAGE` was for a browser that
/// this TV no longer has, but phones still send it. YouTube has its own browser.
const CAST: u64 = 0;
const OLD_PAGE: u64 = 2;
const PROGRAM: u64 = 3;
const PAGE: u64 = 4;
const YOUTUBE: u64 = 5;
const INPUT: u64 = 8;

/// The input for apps, and what the TV's list says about it. USB and VIZIO's free
/// channels are inputs of this type too.
const SMARTCAST: &str = "cast";
const FOR_APPS: u8 = 1;
/// Where a new input goes. As a question it is not reliable (see `tv::selected`).
const SOURCE: &str = "system/input/current_input";
const TERMS: &str = "tv_settings/cast/tos_accepted";
const RECOGNITION: &str = "system/acr/state";
const PAUSE: u8 = 0;

/// Where a TV has its list: the last download, then the one of its firmware.
const LISTS: [&str; 2] = ["data/tv/save/sc-config.json", "system/misc/sc-config.json"];
const ADDRESS_LIMIT: usize = 2048;
/// The names in VIZIO's lists have up to eight digits and letters.
const NAME_LIMIT: usize = 32;

/// An app, the way the interface names it.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct App {
    name_space: u64,
    app_id: String,
    #[serde(default)]
    message: Option<String>,
}

/// What Lumo uses of the TV's list of apps. The default is an empty list.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct List {
    #[serde(rename = "ChromiumHtmlAppUris")]
    pages: BTreeMap<String, String>,
    #[serde(rename = "CobaltAppUris")]
    youtube: BTreeMap<String, String>,
    /// The new place of an app by its old one, like `N2:A10`.
    #[serde(rename = "AppMigration")]
    moved: BTreeMap<String, App>,
    #[serde(rename = "ApplicationFramework")]
    rules: Rules,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Rules {
    /// VIZIO's own pages that send it what is being watched.
    #[serde(rename = "ActivityDataRequiredApps2")]
    watched: Vec<App>,
}

/// Answer a request, or return `None` if its path is not about apps.
pub fn answer(tv: &mut impl Tv, method: &str, uri: &str, body: &[u8]) -> Option<Reply> {
    let mut fields = Map::new();
    let outcome = match (uri, method) {
        (APP, "GET") => open(tv).map(|app| {
            let item = json!({"TYPE": "T_APP_V1", "VALUE": app});
            fields.insert("ITEM".to_owned(), item);
        }),
        (LAUNCH, "PUT") => match serde_json::from_slice(body) {
            Ok(body) => launch(tv, &body),
            Err(_) => return Some(Reply::unreadable(uri)),
        },
        (APP, "PUT") => Err(Refusal::READ_ONLY_ERROR),
        (APP | LAUNCH, _) => Err(Refusal::NOT_SUPPORTED),
        _ => return None,
    };
    Some(Reply::new(uri, outcome, fields))
}

/// What is on the screen. An input counts as an app of its own kind. For a moment the
/// TV goes on naming the last app after a change to HDMI, so the input comes first.
fn open(tv: &mut impl Tv) -> Result<Option<App>, Refusal> {
    let inputs = tv.read(INPUTS)?.value;
    let input = selected(&inputs).ok_or(Refusal::FAILURE)?;
    if input["INPUT_TYPE"] == FOR_APPS {
        let app = Option::<App>::deserialize(tv.read("app/current")?.value);
        let app = app.map_err(|_| Refusal::FAILURE)?;
        let app = app.filter(|app| !app.app_id.is_empty());
        if app.is_some() || input["CNAME"] == SMARTCAST {
            return Ok(app);
        }
    }
    let name = input["CNAME"].as_str().ok_or(Refusal::FAILURE)?;
    Ok(Some(App {
        name_space: INPUT,
        app_id: name.to_owned(),
        message: None,
    }))
}

fn launch(tv: &mut impl Tv, body: &Value) -> Result<(), Refusal> {
    let wanted = App::deserialize(&body["VALUE"]).ok();
    let wanted = wanted.filter(|app| !app.app_id.is_empty());
    let wanted = wanted.ok_or(Refusal::INVALID_PARAMETER)?;
    if updating(tv)? {
        return Err(Refusal::BLOCKED);
    }
    if wanted.name_space == INPUT {
        return select(tv, &wanted.app_id);
    }
    let named = wanted.message.is_some();
    let list = tv.apps();
    let app = list.find(wanted)?;
    if list.rules.watched.iter().any(|page| page.is(&app)) {
        return Err(Refusal::APP_NOT_AUTHORIZED);
    }
    let terms = tv.read(TERMS)?.value;
    let yes = |word: &str| word.eq_ignore_ascii_case("true");
    if !terms.as_str().is_some_and(yes) {
        return Err(Refusal::APP_NOT_AUTHORIZED);
    }
    // An app that is open already goes on. If the TV cannot tell, it starts anew.
    let same = |now: App| now.is(&app) && (!named || now.message == app.message);
    if open(tv).ok().flatten().is_some_and(same) {
        return Ok(());
    }
    // A TV without the recognition refuses this, which is just as well.
    let _ = tv.write(RECOGNITION, "T_VALUE_V1", &PAUSE.into());
    tv.write("app/launch", "T_APP_V1", &json!(app))
}

/// Change to an input that the owner has not hidden.
fn select(tv: &mut impl Tv, wanted: &str) -> Result<(), Refusal> {
    let inputs = tv.read(INPUTS)?.value;
    let mut rows = inputs.as_array().into_iter().flatten();
    let row = rows.find(|row| row["CNAME"] == wanted);
    let row = row.ok_or(Refusal::APP_NOT_FOUND)?;
    if row["ENABLED"] == false || row["VISIBLE"] == false {
        return Err(Refusal::BLOCKED);
    }
    tv.write(SOURCE, "T_STRING_V1", &wanted.into())
}

impl App {
    /// The same app, whatever it shows.
    fn is(&self, other: &Self) -> bool {
        (self.name_space, &self.app_id) == (other.name_space, &other.app_id)
    }
}

impl List {
    /// The list of the TV whose files are below `root`. A damaged one counts as
    /// missing. Without any, only apps that need no address can open.
    pub fn read(root: &Path) -> Self {
        let texts = LISTS
            .iter()
            .filter_map(|name| fs::read(root.join(name)).ok());
        let mut lists = texts.filter_map(|text| serde_json::from_slice(&text).ok());
        lists.next().unwrap_or_default()
    }

    /// The app that opens for a phone's request, with its address.
    fn find(&self, wanted: App) -> Result<App, Refusal> {
        if !name(&wanted.app_id) {
            return Err(Refusal::INVALID_PARAMETER);
        }
        let given = match wanted.message {
            // This one is for the Cast receiver, and no app of that kind opens here.
            Some(text) if wanted.name_space == CAST || text.is_empty() => None,
            Some(text) if !address(&text) => return Err(Refusal::INVALID_PARAMETER),
            text => text,
        };
        let old = format!("N{}:A{}", wanted.name_space, wanted.app_id);
        let mut app = match self.moved.get(&old) {
            Some(app) => app.clone(),
            None => App {
                message: None,
                ..wanted
            },
        };
        if app.name_space == OLD_PAGE {
            app.name_space = PAGE;
        }
        let known = match app.name_space {
            PAGE => self.pages.get(&app.app_id),
            YOUTUBE => self.youtube.get(&app.app_id),
            // A program of the TV has no address, and takes no orders from a phone.
            PROGRAM if given.is_none() => return Ok(app),
            PROGRAM => return Err(Refusal::INVALID_PARAMETER),
            _ => return Err(Refusal::NOT_SUPPORTED),
        };
        let known = known.map(|text| text.trim()).filter(|text| address(text));
        // An older page has often left the server that a phone still knows.
        let left = |given: &String| {
            wanted.name_space == OLD_PAGE && known.is_some_and(|now| server(now) != server(given))
        };
        let given = given.filter(|given| !left(given));
        app.message = given.or_else(|| known.map(str::to_owned));
        if app.message.is_none() {
            return Err(Refusal::APP_NOT_FOUND);
        }
        Ok(app)
    }
}

/// Whether a text can be the name of an app. It goes to the TV as it is.
fn name(text: &str) -> bool {
    text.len() <= NAME_LIMIT && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// Whether a text is a web address that can go to the TV's browser as it is.
fn address(text: &str) -> bool {
    const SIGNS: &[u8] = b"-._~:/?#[]@!$&'()*+,;=%";
    let web = text.starts_with("https://") || text.starts_with("http://");
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || SIGNS.contains(&byte);
    web && text.len() <= ADDRESS_LIMIT && text.bytes().all(plain) && !server(text).is_empty()
}

fn server(address: &str) -> &str {
    let rest = address.split_once("://").map_or("", |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}
