// SPDX-License-Identifier: GPL-2.0-or-later
//! One vocabulary for the TV, the test remote and the read-only inspector.
use super::Hub;
use crate::package::{MAX_APPS, Package, Position};
use lumo_line::hub::{ROOT, Sockets};
use lumo_line::page::{Page, Row, Value};
use std::collections::BTreeSet;

fn publisher(app: &Package) -> &'static str {
    app.publisher().unwrap_or("Publisher unverified")
}

fn link(id: &str, title: &str, to: &str, note: &str, help: &str) -> Row {
    Row::new(
        id,
        title,
        Value::Page {
            id: to.into(),
            summary: note.into(),
        },
    )
    .with_help(help)
}

fn back(title: &str, help: &str) -> Row {
    link("back", title, "tv.back", "", help)
}

fn page(title: &str, about: &str, rows: Vec<Row>) -> Page {
    Page {
        title: title.into(),
        about: about.into(),
        rows,
        ..Page::default()
    }
}

fn tip(id: &str, title: &str, help: &str) -> Row {
    link(id, title, "tv.next", "Next", help)
}

fn last_tip(id: &str, title: &str, help: &str) -> Row {
    link(id, title, "tv.back", "Done", help)
}

fn socket(number: u8) -> Row {
    let id = format!("hdmi{number}");
    link(
        &id,
        &format!("HDMI-{number}"),
        &format!("tv.{id}"),
        "",
        "Switch to this input.",
    )
}

fn devices(sockets: Sockets) -> Vec<Row> {
    (1..=5)
        .filter(|n| sockets.includes(*n))
        .map(socket)
        .collect()
}

fn tools() -> Vec<Row> {
    vec![
        link(
            "edit",
            "Favorites",
            "edit",
            "",
            "Change the order of cards on the first page.",
        ),
        link(
            "apps",
            "Manage apps",
            "apps",
            "",
            "Open an app or manage app locks and sign-ins.",
        ),
        link(
            "tvtools",
            "TV settings",
            "tv.settings",
            "",
            "Adjust picture, sound, inputs and more.",
        ),
        link(
            "guide",
            "Remote guide",
            "guide",
            "",
            "Learn how to use the remote.",
        ),
        link(
            "assistant",
            "Home Assistant",
            "assistant",
            "",
            "Use Home Assistant as another remote.",
        ),
    ]
}

fn store() -> Row {
    link(
        "store",
        "App Store",
        "store",
        "Local catalog",
        "Browse small TV apps. Review the size and permissions before installing.",
    )
}

impl Hub {
    fn installed(&self) -> Vec<Row> {
        self.library
            .apps
            .iter()
            .filter(|item| item.enabled)
            .map(|item| {
                let app = &item.app;
                let id = format!("app.{}", app.id);
                link(
                    &id,
                    &app.title,
                    &Position::default().id(&app.id),
                    "Open",
                    &app.summary,
                )
            })
            .collect()
    }

    /// Local apps come from this verified library. Base adds its own
    /// enabled Player and Web apps before it presents the complete row.
    fn cards(&self, editing: bool) -> Page {
        let mut rows = self.installed();
        for row in &mut rows {
            if let Value::Page { summary, .. } = &mut row.value {
                *summary = "Ready".into();
            }
        }
        let updates = self
            .library
            .apps
            .iter()
            .filter(|a| {
                self.catalog
                    .offers
                    .get(&a.app.id)
                    .is_some_and(|offer| offer.version > a.app.version)
            })
            .count();
        let status = match updates {
            0 => String::new(),
            1 => "1 update".into(),
            count => format!("{count} updates"),
        };
        rows.push(link(
            "store",
            "App Store",
            "store",
            &status,
            "Get and update apps",
        ));
        rows.push(link("inputs", "Inputs", "devices", "", "Switch devices"));
        if !editing {
            rows.push(link(
                "settings",
                "Settings",
                "tools",
                "",
                "Arrange cards and manage apps.",
            ));
        } else if self.library.pins.is_some() {
            rows.push(link(
                "defaults",
                "Restore defaults",
                "defaults",
                "",
                "Review the original card order.",
            ));
        }
        page(
            if editing {
                "Favorites"
            } else {
                "Apps and inputs"
            },
            "",
            rows,
        )
    }

    fn action(&self, id: &str, title: &str, verb: &str, note: &str, help: &str) -> Row {
        link(
            id,
            title,
            &format!("do.{}.{verb}", self.revision),
            note,
            help,
        )
    }

    /// Installed apps stay manageable when the catalog is unplugged.
    fn store(&self) -> Page {
        let mut ids: BTreeSet<&str> = self.catalog.offers.keys().map(String::as_str).collect();
        ids.extend(self.library.apps.iter().map(|item| item.app.id.as_str()));
        let mut rows: Vec<_> = ids
            .into_iter()
            .filter_map(|id| {
                let here = self.library.app(id);
                let offer = self.catalog.offers.get(id);
                let app = here.map(|item| &item.app).or(offer)?;
                let note = match here {
                    Some(item) if offer.is_some_and(|new| new.version > item.app.version) => {
                        "Update"
                    }
                    Some(item) if item.enabled => "Installed",
                    Some(_) => "Off",
                    None => "Get",
                };
                Some(link(
                    id,
                    &app.title,
                    &format!("detail.{id}"),
                    note,
                    &app.summary,
                ))
            })
            .collect();
        if rows.is_empty() {
            rows.push(back(
                "Back",
                "No compatible apps are available. Your TV and local tools still work offline.",
            ));
        }
        let about = if self.catalog.rejected > 0 {
            "Some packages were skipped"
        } else if self.catalog.offers.is_empty() {
            "Catalog offline"
        } else {
            "Local apps"
        };
        page("App Store", about, rows)
    }

    fn details(&self, id: &str) -> Option<Page> {
        let item = self.library.app(id);
        let offer = self.catalog.offers.get(id);
        let installed = item.map(|item| &item.app);
        let app = installed.or(offer)?;
        let mut rows = Vec::new();
        if let Some(item) = item {
            let installed_size = format!("{} bytes", app.bytes());
            if item.enabled {
                rows.push(link(
                    "open",
                    "Open",
                    &Position::default().id(id),
                    &installed_size,
                    &format!("{}  ·  {installed_size}. {}", app.title, app.summary),
                ));
            }
            let (verb, title, help) = if item.enabled {
                (
                    "disable",
                    "Turn off",
                    "Hide this card. The app stays on the TV.",
                )
            } else {
                ("enable", "Turn on", "Show the app on the first page again.")
            };
            let details = format!("{}  ·  {installed_size}. {help}", app.title);
            rows.push(self.action(verb, title, &format!("{verb}.{id}"), "", &details));
        }
        if let Some(new) = offer.filter(|new| installed.is_none_or(|old| old.version < new.version))
        {
            let (verb, title) = if installed.is_some() {
                ("update", "Update")
            } else {
                ("install", "Install")
            };
            let size = format!("{} bytes", new.bytes());
            // Identify this offer separately from the installed app above it.
            // Keep the publisher and access before any text from the package.
            let mut help = format!(
                "{}  ·  Version {}, {size}. No network, device permissions or background work.",
                publisher(new),
                new.version
            );
            if new.keep_awake {
                help.push_str(" Keeps the TV on while open.");
            }
            help.push_str(&format!(" {}. {}", new.title, new.summary));
            let mut row = self.action(verb, title, &format!("{verb}.{id}"), &size, &help);
            if installed.is_none() && self.library.apps.len() >= MAX_APPS {
                row.obstacle = "Remove an app to make room.".into();
            }
            rows.push(row);
        }
        if installed.is_some() {
            rows.push(link(
                "remove",
                "Remove",
                &format!("remove.{id}"),
                "",
                "Review what will be deleted before removing this app.",
            ));
        }
        Some(page(
            &app.title,
            &format!("{} · v{}", publisher(app), app.version),
            rows,
        ))
    }

    fn confirm(&self, id: &str) -> Option<Page> {
        let item = self.library.app(id)?;
        let warning = if self.catalog.offers.contains_key(id) {
            "Delete this app and its favorite. You can install it again from this catalog."
        } else {
            "Delete this app and its favorite. Its package is unavailable for reinstall right now."
        };
        Some(page(
            "Remove app?",
            &item.app.title,
            vec![
                back("Keep app", warning),
                self.action("remove", "Remove app", &format!("remove.{id}"), "", warning),
            ],
        ))
    }

    fn run(&self, name: &str) -> Option<Page> {
        let (id, position) = Position::read(name)?;
        let app = &self.library.app(id).filter(|item| item.enabled)?.app;
        let screen = app.screens.get(position.screen)?;
        let rows = screen
            .choices
            .iter()
            .enumerate()
            .map(|(i, button)| {
                let target = position.press(button).id(id);
                link(
                    &format!("button{i}"),
                    &position.fill(&button.label),
                    &target,
                    "",
                    &position.fill(&screen.body),
                )
            })
            .collect();
        Some(page(&app.title, &position.fill(&screen.heading), rows))
    }

    pub fn page(&self, name: &str, sockets: Sockets) -> Option<Page> {
        Some(match name {
            ROOT => self.cards(false),
            "edit" => self.cards(true),
            "defaults" if self.library.pins.is_some() => {
                let help = "Put Lumo Player and installed apps first, then App Store and Inputs.";
                page(
                    "Reset card order?",
                    "Favorites",
                    vec![
                        back("Keep favorites", help),
                        self.action("defaults", "Restore defaults", "defaults.pins", "", help),
                    ],
                )
            }
            "devices" => {
                let mut rows = devices(sockets);
                rows.push(link(
                    "lumohub",
                    "Lumo Hub",
                    "tv.hub",
                    "Current input",
                    "Open the first page.",
                ));
                page("Inputs", "", rows)
            }
            "apps" => {
                let mut rows = self.installed();
                rows.push(store());
                page("Manage apps", "On this TV", rows)
            }
            "tools" => page("Settings", "", tools()),
            "signal" => page(
                "Signal info",
                "",
                vec![back(
                    "Done",
                    "Choose a device in Inputs, then press Info to check its picture and sound.",
                )],
            ),
            "guide" => page(
                "Remote guide",
                "Lumo Remote",
                vec![
                    tip(
                        "open",
                        "Open Lumo Hub",
                        "Choose Lumo Hub from Inputs or press Home.",
                    ),
                    tip(
                        "arrows",
                        "Arrows and OK",
                        "Left and Right choose a card. OK opens it. Down goes to Settings.",
                    ),
                    tip(
                        "keyboard",
                        "Keyboard and mouse",
                        "In web apps use arrows, Enter, Escape and the wheel, and type in an open text box.",
                    ),
                    tip(
                        "exit",
                        "Back and Exit",
                        "Back goes up one page. Exit and Home open the first page.",
                    ),
                    last_tip(
                        "volume",
                        "Volume and mute",
                        "The TV keeps control of volume and mute while you use an app.",
                    ),
                ],
            ),
            "assistant" => page(
                "Home Assistant",
                "Control this TV",
                vec![
                    link(
                        "phone",
                        "Phone Control",
                        "tv.phone",
                        "",
                        "Connect the TV and Home Assistant to the same network. Open Phone Control to check pairing access.",
                    ),
                    tip(
                        "add",
                        "Find this TV",
                        "In Home Assistant, open Settings, then Devices & services. Select this TV by name from the discovered devices.",
                    ),
                    tip(
                        "pair",
                        "Pair with a PIN",
                        "Leave the access token blank. When the PIN appears on this TV, enter it in Home Assistant.",
                    ),
                    last_tip(
                        "source",
                        "Select a source",
                        "Choose Lumo Hub from the TV sources in Home Assistant. The TV never needs your Home Assistant password.",
                    ),
                ],
            ),
            "store" => self.store(),
            _ if name.starts_with("detail.") => self.details(name.strip_prefix("detail.")?)?,
            _ if name.starts_with("remove.") => self.confirm(name.strip_prefix("remove.")?)?,
            _ => return self.run(name),
        })
    }
}
