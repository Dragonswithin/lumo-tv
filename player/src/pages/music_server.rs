// SPDX-License-Identifier: GPL-2.0-or-later
//! The sign-in to a music server: an address, a name and a password.
//!
//! There is no search and no code as for Jellyfin, because the protocol has none. After the third text
//! Player signs in without another key. What somebody has typed stays in this visit alone. The
//! password never goes back to the page, and it is gone after an answer of the server.
use super::{Page, Row, STALE, ask, link, words};
use crate::library::{Account, Library, Login, Result};
use lumo_line::page::{Choice, Value};

pub(super) const PAGE: &str = "music";
pub(super) const LOGOUT: &str = "music-logout";

const TITLE: &str = "Music Server";
const ABOUT: &str = "Navidrome or Subsonic";
const ADDRESS: &str = "Type a local name or IP with Lumo Remote. Port 4533 is automatic. For HTTPS, use the full URL. Use HTTP only on a trusted network.";
const USER: &str = "The name with which you sign in to the server.";
const PASSWORD: &str =
    "The TV signs in after this. It keeps a key made from the password, not the password.";

#[derive(Default)]
pub(super) struct Form {
    login: Login,
    failed: Option<&'static str>,
}

/// What the setup of Jellyfin has at its end: the way to this page, or back to the music that is there.
pub(super) fn offer(account: Option<&Account>) -> Option<Row> {
    Some(match account? {
        Account::SignedIn { .. } => Row::new("refresh", "Go to Your Music", Value::Action)
            .with_help("Go on without Jellyfin. It can wait in Settings."),
        _ => link("music", TITLE, PAGE, "")
            .with_help("Only for music, from Navidrome or another Subsonic server."),
    })
}

/// The same in the settings.
pub(super) fn entry(library: &dyn Library) -> Option<Row> {
    let account = library.music_account()?;
    let summary = match &account {
        Account::SignedIn { server, .. } => server,
        _ => "Not set up",
    };
    let row = link("music", TITLE, PAGE, summary);
    Some(row.with_help("Music from Navidrome or another server with the Subsonic protocol."))
}

/// Somebody can paste the address of the web page of Navidrome.
fn server_address(input: &str) -> &str {
    let address = input.trim();
    let address = address.split_once('#').map_or(address, |(path, _)| path);
    let address = address.trim_end_matches('/');
    address.strip_suffix("/app").unwrap_or(address)
}

fn question(id: &str, title: &str, text: &str, is_secret: bool) -> Row {
    let mut row = ask(id, title, text);
    if let Value::Text(question) = &mut row.value {
        question.secret = is_secret;
    }
    row
}

impl Form {
    fn is_full(&self) -> bool {
        let Login {
            address,
            name,
            password,
        } = &self.login;
        [address, name, password]
            .iter()
            .all(|text| !text.is_empty())
    }

    #[cfg(test)]
    pub fn is_forgotten(&self) -> bool {
        self.login.password.is_empty()
    }

    pub fn page(&self, library: &dyn Library) -> Result<Page> {
        let account = library.music_account().ok_or(STALE)?;
        let mut page = Page {
            title: TITLE.into(),
            about: ABOUT.into(),
            ..Page::default()
        };
        if let Account::SignedIn { server, user } = account {
            page.about = words::cut(&server, 64);
            let user = Value::Fact(words::cut(&user, 64));
            page.rows.push(Row::new("account", "Signed in as", user));
            page.rows.push(link("logout", "Sign Out", LOGOUT, ""));
            return Ok(page);
        }
        let Login { address, name, .. } = &self.login;
        let guess = library.music_nearby().unwrap_or_default();
        let shown = if address.is_empty() { &guess } else { address };
        let mut password = question("password", "Password", "", true).with_help(PASSWORD);
        if address.is_empty() || name.is_empty() {
            password.obstacle = "Type the address and the user name first.".into();
        }
        let mut address_row = question("address", "Server Address", shown, false);
        let mut name_row = question("name", "User Name", name, false);
        // The list has no room for what somebody has typed, so it is beside it.
        for (row, text, edit, help) in [
            (&mut address_row, address, "Edit Address", ADDRESS),
            (&mut name_row, name, "Edit User Name", USER),
        ] {
            row.help = help.into();
            if !text.is_empty() {
                row.title = edit.into();
                row.help = words::cut(&format!("{text}  ·  {help}"), 240);
            }
        }
        page.rows = vec![address_row, name_row, password];
        // The first row has the reason, and OK does what is needed next.
        if let Some(why) = self.failed {
            page.title = "Could Not Sign In".into();
            if self.is_full() {
                let retry = Row::new("retry", "Try Again", Value::Action);
                page.rows.insert(0, retry.with_help(why));
            } else {
                page.rows.rotate_right(1);
                page.rows[0].help = why.into();
            }
        }
        Ok(page)
    }

    /// Whether somebody is signed in now.
    pub fn choose(&mut self, library: &mut dyn Library, row: &str, choice: &Choice) -> bool {
        match (row, choice) {
            ("address", Choice::Text(text)) => {
                self.login.address = server_address(text).into();
            }
            ("name", Choice::Text(text)) => self.login.name = text.trim().into(),
            // Every letter counts here, also a space at the end.
            ("password", Choice::Text(text)) => self.login.password = text.clone(),
            _ => {}
        }
        self.failed = None;
        if !self.is_full() {
            return false;
        }
        let Err(why) = library.sign_in_music(&self.login) else {
            self.login = Login::default();
            return true;
        };
        self.failed = Some(why);
        if why == crate::subsonic::WRONG {
            self.login.password.clear();
        }
        false
    }
}

pub(super) fn logout(library: &dyn Library) -> Result<Page> {
    let Some(Account::SignedIn { server, .. }) = library.music_account() else {
        return Err(STALE);
    };
    Ok(Page {
        title: words::cut(&format!("Sign out of {server}?"), 64),
        rows: vec![
            Row::new("cancel", "Cancel", Value::Leave),
            Row::new("confirm", "Sign Out", Value::Action)
                .with_help("Remove the saved sign-in on this TV. The music stays on the server."),
        ],
        ..Page::default()
    })
}
