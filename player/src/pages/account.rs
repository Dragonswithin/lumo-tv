// SPDX-License-Identifier: GPL-2.0-or-later
//! Server selection and Quick Connect live behind the visit's lock.
//! Opening a page never broadcasts on the network.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    #[default]
    Off,
    Read,
    Control,
}

fn picker() -> Page {
    let mut page = Page {
        title: player::NAME.into(),
        about: "Connect to Jellyfin".into(),
        ..Page::default()
    };
    page.rows
        .push(ask("address", "Server Address", "").with_help(
        "Enter the server name and port or its HTTPS address. Use HTTP only on a trusted network.",
    ));
    page.rows.push(
        Row::new("discover", "Find Servers", Value::Action)
            .with_help("Ask Jellyfin servers on this home network to identify themselves."),
    );
    page
}

fn waiting(server: String, code: String) -> Page {
    let mut page = Page {
        title: "Quick Connect".into(),
        about: server,
        ..Page::default()
    };
    page.rows.push(
        Row::new("code", "Code", Value::Fact(code))
            .with_help("Open Quick Connect in a signed-in Jellyfin app. Enter this code there."),
    );
    page.rows.push(Row::new("cancel", "Cancel", Value::Action));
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
        if poll && matches!(status, Account::Code { .. }) {
            return match library.account() {
                Ok(Account::Code { server, code }) => waiting(server, code),
                // A second library call gets its own time allowance.
                Ok(Account::SignedIn { .. }) => Page {
                    title: player::NAME.into(),
                    rows: vec![Row::new("refresh", "Opening…", Value::Action)],
                    ..Page::default()
                },
                Ok(Account::Nobody) => picker(),
                Err(why) => {
                    // The code can still be confirmed. Base asks again only
                    // while it sees one.
                    if let Account::Code { server, code } = library.identity() {
                        let mut page = waiting(server, code);
                        page.rows[0].help = why.into();
                        return page;
                    }
                    let mut page = picker();
                    page.rows.insert(
                        0,
                        Row::new("cancel", "Cancel", Value::Action).with_help(why),
                    );
                    page
                }
            };
        }
        match status {
            Account::Nobody => {
                self.forget();
                picker()
            }
            Account::Code { server, code } => waiting(server, code),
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
                            let mut page = picker();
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

    pub(super) fn servers(&self) -> Page {
        let mut page = Page {
            title: "Choose a Server".into(),
            ..Page::default()
        };
        for (i, item) in self.servers.iter().enumerate() {
            page.rows.push(
                Row::new(
                    &format!("server.{i}"),
                    &words::cut(&item.name, 64),
                    Value::Action,
                )
                .with_help(&words::cut(&item.address, 240)),
            );
        }
        if page.rows.is_empty() {
            page.rows.push(
                Row::new("discover", "Try Again", Value::Action)
                    .with_help("No servers answered. You can also enter an address."),
            );
        }
        page.rows.push(ask("address", "Server Address", ""));
        page
    }

    pub(super) fn settings(&self, user: &str, server: &str) -> Page {
        Page {
            title: "Settings".into(),
            about: words::cut(server, 64),
            rows: vec![
                Row::new("account", "Signed in as", Value::Fact(words::cut(user, 64))),
                link(
                    "access",
                    "Assistant Access",
                    "access",
                    match self.access {
                        Access::Off => "Off",
                        Access::Read => "Library",
                        Access::Control => "Playback",
                    },
                ),
                link("logout", "Sign Out", "logout", ""),
            ],
            ..Page::default()
        }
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
        self.servers.clear();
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
