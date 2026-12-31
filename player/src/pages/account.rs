// SPDX-License-Identifier: GPL-2.0-or-later
//! Server selection and Quick Connect live behind the visit's lock.
//! Opening a page never broadcasts on the network.
//!
//! These are the pages for Jellyfin and the settings. A server for music or photos has its own sign-in
//! in `special`. The first page of the app chooses a source, except when a code needs approval.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    #[default]
    Off,
    Read,
    Control,
}

impl Access {
    fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Read => "Library",
            Self::Control => "Playback",
        }
    }
}

impl Visit {
    pub(crate) fn with_access(mut self, file: crate::logins::Preferences) -> Self {
        if !self.local {
            self.access = match file.read() {
                Ok(None) => Access::Off,
                Ok(Some(value)) if value == Access::Off.label() => Access::Off,
                Ok(Some(value)) if value == Access::Read.label() => Access::Read,
                Ok(Some(value)) if value == Access::Control.label() => Access::Control,
                _ => {
                    self.access_notice = Some("Could not read Assistant Access. Access is off.");
                    Access::Off
                }
            };
            self.sorts = file.sorts();
            self.access_file = Some(file);
        }
        self
    }

    pub(super) fn choose_access(&mut self, id: &str) -> Result<&'static str> {
        let choice = match id {
            "off" => Access::Off,
            "read" => Access::Read,
            "control" => Access::Control,
            _ => return Err(STALE),
        };
        if let Some(file) = &self.access_file
            && file.save(choice.label()).is_err()
        {
            self.access = Access::Off;
            self.access_notice = Some("Access is off now. Could not save. Check next time.");
            return Ok("access");
        }
        self.access_notice = None;
        self.access = choice;
        Ok("settings")
    }
}

// Only this visit may reuse a checked address. There is no server
// history on disk. The saved login has its own lifetime.
#[derive(Default)]
pub(super) struct Setup {
    pub(super) servers: Vec<Server>,
    search_error: Option<&'static str>,
    address: String,
    failed: Option<&'static str>,
}

/// The setup of Jellyfin for somebody who already has another library.
pub(super) const SETUP: &str = "setup";

const SEARCH: &str = "Press OK to look for Jellyfin on this network. Choose your server, then approve the TV in a signed-in Jellyfin app.";
const MANUAL: &str = "Type a local name or IP with Lumo Remote. Port 8096 is automatic. For HTTPS, use the full URL. Use HTTP only on a trusted network.";
const QUICK: &str = "On a phone or computer signed in to this server, open your Jellyfin profile and choose Quick Connect. Enter the code there. The TV will open your library.";

fn find(title: &str, help: &str) -> Row {
    Row::new("discover", title, Value::Action).with_help(help)
}

impl Setup {
    fn entry(&self) -> Row {
        let mut row = ask("address", "Server Address", &self.address).with_help(MANUAL);
        if !self.address.is_empty() {
            row.title = "Edit Address".into();
        }
        row
    }

    /// `offers` lead to the other kinds of servers.
    pub(super) fn picker(&self, offers: Vec<Row>) -> Page {
        let mut page = Page {
            title: "Set Up Jellyfin".into(),
            about: "Step 1 of 2  ·  Choose a server".into(),
            ..Page::default()
        };
        if let Some(why) = self.failed {
            // A disabled feature or an expired code means the server
            // answered. Keep its address and offer the next useful step.
            let (title, about, action) = match why {
                crate::jellyfin::QUICK_OFF => (
                    "Quick Connect Is Off",
                    "Enable it on the server",
                    "Try Again",
                ),
                crate::jellyfin::CODE_EXPIRED => {
                    ("Code Expired", "Keep the same server", "Get a New Code")
                }
                crate::jellyfin::CODE_REFUSED => {
                    ("Code Refused", "Keep the same server", "Get a New Code")
                }
                _ => ("Could Not Connect", "Check the server address", "Try Again"),
            };
            page.title = title.into();
            page.about = about.into();
            if !self.address.is_empty() {
                page.rows.push(
                    Row::new("reconnect", action, Value::Action)
                        .with_help(&format!("{why}  {}", self.address)),
                );
                page.rows.push(self.entry());
            } else {
                page.rows
                    .push(self.entry().with_help(&format!("{why}  {MANUAL}")));
            }
        } else {
            page.rows.push(find("Find Servers", SEARCH));
            page.rows.push(self.entry());
        }
        if !self.servers.is_empty() {
            let count = match self.servers.len() {
                1 => "1 server".to_string(),
                n => format!("{n} servers"),
            };
            let last = link("last-search", "Last Search", "servers", &count)
                .with_help("Choose from the servers already found during this visit.");
            page.rows.push(last);
        }
        if self.failed.is_some() {
            page.rows.push(find("Find Servers", SEARCH));
        }
        page.rows.extend(offers);
        page
    }

    /// Whether the last attempt has failed, so that its page stays.
    pub(super) fn has_failed(&self) -> bool {
        self.failed.is_some()
    }

    pub(super) fn search(&mut self, library: &mut dyn Library) {
        self.failed = None;
        self.servers.clear();
        self.search_error = match library.servers() {
            Ok(found) => {
                self.servers = found;
                None
            }
            Err(why) => Some(why),
        };
    }

    pub(super) fn found(&self) -> Page {
        let mut page = Page {
            title: "Choose a Server".into(),
            about: "Step 1 of 2  ·  Jellyfin".into(),
            ..Page::default()
        };
        for (i, item) in self.servers.iter().enumerate() {
            let id = format!("server.{i}");
            if item.review {
                let mut row = ask(&id, "Check Server Address", &item.address);
                row.title = words::cut(&format!("Check address · {}", item.name), 64);
                let hint = if item.address.starts_with("https://") {
                    "Use your usual HTTPS name if the certificate needs it."
                } else {
                    "Use HTTP only on a trusted network."
                };
                let help = format!(
                    "This server listed a different host. Press OK to check or edit the local address. {hint}  {}",
                    item.address
                );
                page.rows.push(row.with_help(&words::cut(&help, 240)));
                continue;
            }
            let help = format!(
                "{}  ·  Press OK for a Quick Connect code. Only continue if you recognize this server.",
                item.address
            );
            page.rows.push(
                Row::new(&id, &words::cut(&item.name, 64), Value::Action)
                    .with_help(&words::cut(&help, 240)),
            );
        }
        let help = if self.servers.is_empty() {
            page.title = "No Servers Found".into();
            page.about = "Try again or enter an address".into();
            self.search_error.unwrap_or("Check that Jellyfin is running on the same network as the TV and server discovery is on. You can also use Server Address.")
        } else {
            "Look for Jellyfin servers on this network again."
        };
        page.rows.push(find("Search Again", help));
        page.rows.push(self.entry());
        page
    }

    pub(super) fn connect(&mut self, library: &mut dyn Library, address: &str) {
        self.address.clear();
        if address.len() <= 128 && crate::wire::Origin::read(address, crate::wire::JELLYFIN).is_ok()
        {
            self.address.push_str(address);
        }
        self.failed = library.sign_in(address).err();
    }

    pub(super) fn retry(&mut self, library: &mut dyn Library) -> Result<()> {
        if self.address.is_empty() || self.failed.is_none() {
            return Err(STALE);
        }
        self.failed = library.sign_in(&self.address).err();
        Ok(())
    }
}

fn waiting(server: String, code: String, problem: Option<&str>) -> Page {
    let mut page = Page {
        title: "Quick Connect".into(),
        about: words::cut(&format!("Step 2 of 2  ·  {server}"), 64),
        ..Page::default()
    };
    page.rows
        .push(Row::new("code", "Your code", Value::Fact(code)).with_help(problem.unwrap_or(QUICK)));
    page.rows.push(
        Row::new("cancel", "Change Server", Value::Action)
            .with_help("Stop waiting for this code and choose another server."),
    );
    page
}

pub(super) fn try_again(why: &str) -> Page {
    Page {
        title: player::NAME.into(),
        about: "Could not connect".into(),
        rows: vec![
            Row::new("retry", "Try Again", Value::Action).with_help(why),
            link("settings", "Settings", "settings", ""),
        ],
        ..Page::default()
    }
}

impl Visit {
    pub(super) fn root(&mut self, library: &mut dyn Library, poll: bool) -> Page {
        library.release_usb();
        let status = library.identity();
        if self.local || !matches!(status, Account::Code { .. }) && sources::multiple(library) {
            return self.sources(library);
        }
        let offers = match status {
            Account::SignedIn { .. } => Vec::new(),
            _ => special::offers(library),
        };
        if poll && matches!(status, Account::Code { .. }) {
            return match library.account() {
                Ok(Account::Code { server, code }) => waiting(server, code, None),
                // A second library call gets its own time allowance.
                Ok(Account::SignedIn { .. }) => {
                    self.setup = Setup::default();
                    self.home = None;
                    Page {
                        title: player::NAME.into(),
                        rows: vec![Row::new("refresh", "Opening…", Value::Action)],
                        ..Page::default()
                    }
                }
                Ok(Account::Nobody) => self.setup.picker(offers),
                Err(why) => {
                    if let Account::Code { server, code } = library.identity() {
                        waiting(server, code, Some(why))
                    } else {
                        self.setup.failed = Some(why);
                        self.setup.picker(offers)
                    }
                }
            };
        }
        match status {
            Account::Nobody => {
                // A server can revoke a login from any page. Clear the
                // old library and its permissions before showing setup.
                self.clear_shelves();
                self.signed_in = false;
                self.setup.picker(offers)
            }
            Account::Code { server, code } => waiting(server, code, None),
            Account::SignedIn { server, .. } => {
                if self.home.is_none() {
                    match library.home() {
                        Ok(home) => {
                            self.home = Some(home);
                            // Such a list is a part of the home before.
                            self.shelf.take_if(|s| shelves::is_of_home(&s.name));
                        }
                        Err(why) if !matches!(library.identity(), Account::SignedIn { .. }) => {
                            self.forget();
                            let mut page = self.setup.picker(offers);
                            page.rows.insert(
                                0,
                                Row::new("retry", "Try Again", Value::Action).with_help(why),
                            );
                            return page;
                        }
                        Err(why) => return try_again(why),
                    }
                }
                shelves::home(self.home.as_ref().expect("loaded"), &server)
            }
        }
    }

    pub(super) fn settings(&self, library: &dyn Library) -> Page {
        let mut page = Page {
            title: "Settings".into(),
            ..Page::default()
        };
        let main = library.main_account();
        let is_there = matches!(main, Account::SignedIn { .. });
        if let Account::SignedIn { server, user } = main {
            page.about = words::cut(&server, 64);
            let user = Value::Fact(words::cut(&user, 64));
            page.rows.push(Row::new("account", "Signed in as", user));
        } else {
            page.rows.push(
                link("main", "Jellyfin", SETUP, "Not set up")
                    .with_help("Add films, series and books from your Jellyfin server."),
            );
        }
        page.rows.extend(special::entries(library));
        page.rows.push(
            link("access", "Assistant Access", "access", self.access.label()).with_help(
                self.access_notice
                    .unwrap_or("Stays on until you turn it off"),
            ),
        );
        if is_there {
            page.rows.push(link("logout", "Sign Out", "logout", ""));
        }
        page
    }

    pub(super) fn access_page(&self) -> Page {
        let mut page = Page {
            title: "Assistant Access".into(),
            about: self
                .access_notice
                .unwrap_or("Stays on until you turn it off")
                .into(),
            ..Page::default()
        };
        if self.clients != 0 {
            page.rows.push(
                Row::new(
                    "connections",
                    "Connected assistants",
                    Value::Fact(self.clients.to_string()),
                )
                .with_help("Choose Off to disconnect all assistants."),
            );
        }
        for (id, name, access, help) in [
            ("off", "Off", Access::Off, "Keep the library private."),
            (
                "read",
                "Library",
                Access::Read,
                "Allow a local assistant to read titles and progress.",
            ),
            (
                "control",
                "Playback",
                Access::Control,
                "Also allow playback controls after you review a plan.",
            ),
        ] {
            page.rows.push(
                Row::new(
                    id,
                    name,
                    Value::Pick {
                        chosen: access == self.access,
                        note: String::new(),
                    },
                )
                .with_help(help),
            );
        }
        page
    }

    pub(super) fn logout(&self) -> Page {
        Page {
            title: "Sign out of Jellyfin?".into(),
            rows: vec![
                Row::new("cancel", "Cancel", Value::Leave),
                Row::new("confirm", "Sign Out", Value::Action).with_help(
                    "Remove the saved sign-in on this TV. The library stays on the server.",
                ),
            ],
            ..Page::default()
        }
    }

    pub(super) fn forget(&mut self) {
        self.clear_shelves();
        self.setup = Setup::default();
        self.logins = special::Forms::default();
        self.signed_in = false;
        self.visible = None;
    }

    /// Dropping a visit must not consume a newly confirmed code.
    pub fn leave(self, library: &mut dyn Library) {
        library.release_usb();
        library.leave_browse();
        if !self.local && matches!(library.identity(), Account::Code { .. }) {
            let _ = library.sign_out();
        }
    }
}

#[test]
fn quick_connect_problems_keep_the_server_for_one_press_retry() {
    use crate::jellyfin::{CODE_EXPIRED, CODE_REFUSED, QUICK_OFF};
    use crate::sample::{ADDRESS, Sample};

    for (reason, title, action) in [
        (CODE_EXPIRED, "Code Expired", "Get a New Code"),
        (CODE_REFUSED, "Code Refused", "Get a New Code"),
        (QUICK_OFF, "Quick Connect Is Off", "Try Again"),
    ] {
        let mut setup = Setup {
            address: ADDRESS.into(),
            failed: Some(reason),
            ..Setup::default()
        };
        let picker = setup.picker(Vec::new());
        assert_eq!(picker.title, title);
        assert_eq!(picker.rows[0].title, action);
        assert!(picker.rows[0].help.contains(reason));
        assert!(matches!(&picker.rows[1].value, Value::Text(q) if q.text == ADDRESS));
        let mut server = Sample::without_account();
        assert_eq!(server.identity(), Account::Nobody);
        setup.retry(&mut server).unwrap();
        assert!(matches!(server.identity(), Account::Code { .. }));
        assert!(setup.retry(&mut server).is_err());
    }
}
