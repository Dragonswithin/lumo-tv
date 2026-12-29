// SPDX-License-Identifier: GPL-2.0-or-later
//! The sign-in to a server with nothing but music or photos: an address, a name and a password.
//!
//! There is no search and no code as for Jellyfin, because these servers have none. After the third text
//! Player signs in without another key. What somebody has typed stays in this visit alone. The
//! password never goes back to the page, and it is gone after an answer of the server.
use super::{Page, Row, STALE, ask, link, words};
use crate::library::{Account, Library, Login, Result, Special};
use lumo_line::page::{Choice, Value};

/// What is not the same for each of them.
struct Texts {
    page: &'static str,
    logout: &'static str,
    title: &'static str,
    about: &'static str,
    /// In the setup of Jellyfin, for somebody who wants only this.
    offer: &'static str,
    entry: &'static str,
    /// The way back from there to what is here already.
    back: &'static str,
    address: &'static str,
    /// The row for the name, the same after somebody has typed it, and what belongs there.
    name: [&'static str; 3],
    /// What else has to be there before the password.
    first: &'static str,
    password: &'static str,
    /// What a sign-out changes.
    out: &'static str,
    /// Ends of an address in a browser that are no part of the address of the server.
    routes: &'static [&'static str],
}

static MUSIC: Texts = Texts {
    page: "music",
    logout: "music-logout",
    title: "Music Server",
    about: "Navidrome or Subsonic",
    offer: "Only for music, from Navidrome or another Subsonic server.",
    entry: "Music from Navidrome or another server with the Subsonic protocol.",
    back: "Go to Your Music",
    address: "Type a local name or IP with Lumo Remote. Port 4533 is automatic. For HTTPS, use the full URL. Use HTTP only on a trusted network.",
    name: [
        "User Name",
        "Edit User Name",
        "The name with which you sign in to the server.",
    ],
    first: "Type the address and the user name first.",
    password: "The TV signs in after this. It keeps a key made from the password, not the password.",
    out: "Remove the saved sign-in on this TV. The music stays on the server.",
    routes: &["/app"],
};

static PHOTOS: Texts = Texts {
    page: "photos",
    logout: "photos-logout",
    title: "Photo Server",
    about: "Immich",
    offer: "Only for photos, from Immich.",
    entry: "Photos and albums from Immich.",
    back: "Go to Your Photos",
    address: "Type a local name or IP with Lumo Remote. Port 2283 is automatic. For HTTPS, use the full URL. Use HTTP only on a trusted network.",
    name: [
        "E-Mail Address",
        "Edit E-Mail Address",
        "The e-mail address with which you sign in to Immich.",
    ],
    first: "Type the server address and the e-mail address first.",
    password: "The TV signs in after this. It keeps a key from the server, not the password.",
    out: "End the sign-in of this TV. The photos stay on the server.",
    routes: &["/auth/login", "/photos", "/api"],
};

impl Special {
    fn texts(self) -> &'static Texts {
        match self {
            Self::Music => &MUSIC,
            Self::Photos => &PHOTOS,
        }
    }
}

/// Whose sign-in this page is.
pub(super) fn page(name: &str) -> Option<Special> {
    Special::ALL
        .into_iter()
        .find(|one| one.texts().page == name)
}

/// The same for the question before a sign-out.
pub(super) fn logout_page(name: &str) -> Option<Special> {
    Special::ALL
        .into_iter()
        .find(|one| one.texts().logout == name)
}

/// What somebody has typed for each.
#[derive(Default)]
pub(super) struct Forms([Form; Special::ALL.len()]);

#[derive(Default)]
struct Form {
    login: Login,
    failed: Option<&'static str>,
}

fn is_there(account: &Account) -> bool {
    matches!(account, Account::SignedIn { .. })
}

/// What the setup of Jellyfin has at its end: the way to these pages, or back to what is there.
pub(super) fn offers(library: &dyn Library) -> Vec<Row> {
    let all = Special::ALL.into_iter();
    let all: Vec<_> = all
        .filter_map(|which| Some((which.texts(), library.special_account(which)?)))
        .collect();
    if let Some((texts, _)) = all.iter().find(|(_, account)| is_there(account)) {
        let back = Row::new("refresh", texts.back, Value::Action);
        return vec![back.with_help("Go on without Jellyfin. It can wait in Settings.")];
    }
    let offer = |(texts, _): &(&Texts, _)| {
        link(texts.page, texts.title, texts.page, "").with_help(texts.offer)
    };
    all.iter().map(offer).collect()
}

/// The same in the settings.
pub(super) fn entries(library: &dyn Library) -> Vec<Row> {
    let entry = |which: Special| {
        let account = library.special_account(which)?;
        let texts = which.texts();
        let summary = match &account {
            Account::SignedIn { server, .. } => server,
            _ => "Not set up",
        };
        Some(link(texts.page, texts.title, texts.page, summary).with_help(texts.entry))
    };
    Special::ALL.into_iter().filter_map(entry).collect()
}

/// Somebody can paste the address of the web page.
fn server_address(input: &str, routes: &[&str]) -> String {
    let address = input.trim();
    let end = address.find(['#', '?']).unwrap_or(address.len());
    let address = address[..end].trim_end_matches('/');
    let mut routes = routes.iter();
    let short = routes.find_map(|route| address.strip_suffix(route));
    short.unwrap_or(address).into()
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
}

impl Forms {
    #[cfg(test)]
    pub fn are_forgotten(&self) -> bool {
        self.0.iter().all(|form| form.login.password.is_empty())
    }

    pub fn page(&self, library: &dyn Library, which: Special) -> Result<Page> {
        let texts = which.texts();
        let form = &self.0[which as usize];
        let account = library.special_account(which).ok_or(STALE)?;
        let mut page = Page {
            title: texts.title.into(),
            about: texts.about.into(),
            ..Page::default()
        };
        if let Account::SignedIn { server, user } = account {
            page.about = words::cut(&server, 64);
            let user = Value::Fact(words::cut(&user, 64));
            page.rows.push(Row::new("account", "Signed in as", user));
            page.rows.push(link("logout", "Sign Out", texts.logout, ""));
            return Ok(page);
        }
        let Login { address, name, .. } = &form.login;
        let guess = library.special_nearby(which).unwrap_or_default();
        let shown = if address.is_empty() { &guess } else { address };
        let mut password = question("password", "Password", "", true).with_help(texts.password);
        if address.is_empty() || name.is_empty() {
            password.obstacle = texts.first.into();
        }
        let [name_title, name_edit, name_help] = texts.name;
        let mut address_row = question("address", "Server Address", shown, false);
        let mut name_row = question("name", name_title, name, false);
        // The list has no room for what somebody has typed, so it is beside it.
        for (row, text, edit, help) in [
            (&mut address_row, address, "Edit Address", texts.address),
            (&mut name_row, name, name_edit, name_help),
        ] {
            row.help = help.into();
            if !text.is_empty() {
                row.title = edit.into();
                row.help = words::cut(&format!("{text}  ·  {help}"), 240);
            }
        }
        page.rows = vec![address_row, name_row, password];
        // The first row has the reason, and OK does what is needed next.
        if let Some(why) = form.failed {
            page.title = "Could Not Sign In".into();
            if form.is_full() {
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
    pub fn choose(
        &mut self,
        library: &mut dyn Library,
        which: Special,
        row: &str,
        choice: &Choice,
    ) -> bool {
        let form = &mut self.0[which as usize];
        match (row, choice) {
            ("address", Choice::Text(text)) => {
                form.login.address = server_address(text, which.texts().routes);
            }
            ("name", Choice::Text(text)) => form.login.name = text.trim().into(),
            // Every letter counts here, also a space at the end.
            ("password", Choice::Text(text)) => form.login.password = text.clone(),
            _ => {}
        }
        form.failed = None;
        if !form.is_full() {
            return false;
        }
        let Err(why) = library.sign_in_special(which, &form.login) else {
            form.login = Login::default();
            return true;
        };
        form.failed = Some(why);
        if [crate::subsonic::WRONG, crate::immich::WRONG].contains(&why) {
            form.login.password.clear();
        }
        false
    }
}

pub(super) fn logout(library: &dyn Library, which: Special) -> Result<Page> {
    let Some(Account::SignedIn { server, .. }) = library.special_account(which) else {
        return Err(STALE);
    };
    Ok(Page {
        title: words::cut(&format!("Sign out of {server}?"), 64),
        rows: vec![
            Row::new("cancel", "Cancel", Value::Leave),
            Row::new("confirm", "Sign Out", Value::Action).with_help(which.texts().out),
        ],
        ..Page::default()
    })
}
