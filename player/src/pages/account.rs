// SPDX-License-Identifier: GPL-2.0-or-later
//! Server selection and Quick Connect live behind the visit's lock.
//! Opening a page never broadcasts on the network.
//!
//! These are the pages for Jellyfin and the settings. A music server has its own sign-in in
//! `music_server`. Without Jellyfin, `ROOT` is either its setup or, with a music server, the first
//! page of that. Then the setup is the page `SETUP`.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    #[default]
    Off,
    Read,
    Control,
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

/// The setup of Jellyfin for somebody who already has music.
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

    /// `offer` leads to the other kind of server.
    pub(super) fn picker(&self, offer: Option<Row>) -> Page {
        let mut page = Page {
            title: "Set Up Jellyfin".into(),
            about: "Step 1 of 2  ·  Choose a server".into(),
            ..Page::default()
        };
        if let Some(why) = self.failed {
            page.title = "Could Not Connect".into();
            page.about = "Check the server address".into();
            if !self.address.is_empty() {
                page.rows.push(
                    Row::new("reconnect", "Try Again", Value::Action)
                        .with_help(&format!("{why}  {}", self.address)),
                );
                page.rows.push(self.entry());
            } else {
                page.rows
                    .push(self.entry().with_help(&format!("{why}  {MANUAL}")));
            }
            page.rows.push(find("Find Servers", SEARCH));
        } else {
            page.rows.push(find("Find Servers", SEARCH));
            page.rows.push(self.entry());
        }
        page.rows.extend(offer);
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

// A pasted web client link can contain an item ID or a route.
// Neither belongs in server requests or in a retry field.
pub(super) fn server_address(input: &str) -> &str {
    let address = input.trim();
    let path = address.split_once('#').map_or(address, |(path, _)| path);
    for end in ["/web/index.html", "/web/"] {
        if let Some(base) = path.strip_suffix(end)
            && !base.is_empty()
            && !base.ends_with('/')
        {
            return base;
        }
    }
    address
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

fn try_again(why: &str) -> Page {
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
        let status = library.identity();
        let offer = || music_server::offer(library.music_account().as_ref());
        let offer = offer().filter(|_| !matches!(status, Account::SignedIn { .. }));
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
                Ok(Account::Nobody) => self.setup.picker(offer),
                Err(why) => {
                    if let Account::Code { server, code } = library.identity() {
                        waiting(server, code, Some(why))
                    } else {
                        self.setup.failed = Some(why);
                        self.setup.picker(offer)
                    }
                }
            };
        }
        match status {
            Account::Nobody => {
                // A server can revoke a login from any page. Clear the
                // old library and its permissions before showing setup.
                self.clear_shelves();
                self.access = Access::Off;
                self.setup.picker(offer)
            }
            Account::Code { server, code } => waiting(server, code, None),
            Account::SignedIn { server, .. } => {
                if self.home.is_none() {
                    match library.home() {
                        Ok(home) => {
                            self.home = Some(home);
                            // These two lists are parts of the home before.
                            self.shelf
                                .take_if(|s| matches!(s.name.as_str(), "begun" | "next"));
                        }
                        Err(why) if !matches!(library.identity(), Account::SignedIn { .. }) => {
                            self.forget();
                            let mut page = self.setup.picker(offer);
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
        page.rows.extend(music_server::entry(library));
        page.rows.push(link(
            "access",
            "Assistant Access",
            "access",
            match self.access {
                Access::Off => "Off",
                Access::Read => "Library",
                Access::Control => "Playback",
            },
        ));
        if is_there {
            page.rows.push(link("logout", "Sign Out", "logout", ""));
        }
        page
    }

    pub(super) fn access_page(&self) -> Page {
        let mut page = Page {
            title: "Assistant Access".into(),
            about: "Only during this visit".into(),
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
        self.login = music_server::Form::default();
        self.access = Access::Off;
        self.visible = None;
    }

    /// Dropping a visit must not consume a newly confirmed code.
    pub fn leave(self, library: &mut dyn Library) {
        if matches!(library.identity(), Account::Code { .. }) {
            let _ = library.sign_out();
        }
    }
}
