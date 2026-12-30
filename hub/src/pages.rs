// SPDX-License-Identifier: GPL-2.0-or-later
//! One vocabulary for the TV, the test remote and the read-only inspector.
use super::Hub;
use crate::package::{MAX_APPS, Package, Position};
use lumo_line::hub::{ACTIONS, PINS, ROOT, Sockets};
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
            "signal",
            "Signal info",
            "signal",
            "Picture and sound",
            "Learn how to check an input’s picture and sound.",
        ),
        link(
            "guide",
            "Remote guide",
            "guide",
            "Buttons",
            "Find Lumo Hub, move around and choose an input.",
        ),
        link(
            "assistant",
            "Home Assistant",
            "assistant",
            "Setup",
            "Use Home Assistant as another remote for this TV.",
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

    fn favorite_options(&self, sockets: Sockets) -> Vec<Row> {
        let mut rows = devices(sockets);
        rows.extend(self.installed());
        rows.push(store());
        rows.extend(tools());
        rows
    }

    fn watch(&self, sockets: Sockets) -> Page {
        let options = self.favorite_options(sockets);
        let mut rows = vec![
            link(
                "apps",
                "Apps",
                "apps",
                "",
                "Open an installed app or visit the App Store.",
            ),
            link(
                "devices",
                "Devices",
                "devices",
                "",
                "See all visible inputs.",
            ),
        ];
        rows.extend(
            self.pins()
                .iter()
                .filter_map(|id| options.iter().find(|row| row.id == *id).cloned()),
        );
        if rows.len() == ACTIONS {
            rows.push(link(
                "first",
                "Choose favorites",
                "edit",
                "Start here",
                "Pick up to four items for quick access.",
            ));
        }
        rows.extend([
            link("shop", "App Store", "store", "", "Browse small TV apps."),
            link(
                "help",
                "Remote guide",
                "guide",
                "",
                "Learn how to use your remote.",
            ),
            link(
                "tools",
                "TV tools",
                "tools",
                "",
                "Signal info, remote guide and Home Assistant setup.",
            ),
            link(
                "edit",
                "Favorites",
                "edit",
                "",
                "Choose up to four favorites in the order you want them.",
            ),
        ]);
        page("Watch", "", rows)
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

    fn edit(&self, sockets: Sockets) -> Page {
        let pins = self.pins();
        let mut options = self.favorite_options(sockets);
        // Allow a hidden socket to be unpinned. It is never offered as an input.
        for n in 1..=5 {
            if !sockets.includes(n) && pins.contains(&format!("hdmi{n}")) {
                let mut hidden = socket(n);
                hidden.title.push_str(" (hidden)");
                options.push(hidden);
            }
        }
        let mut rows: Vec<_> = options
            .into_iter()
            .map(|item| {
                let id = &item.id;
                let slot = pins.iter().position(|pin| pin == id);
                let mut row = match slot {
                    Some(i) => self.action(
                        id,
                        &item.title,
                        &format!("unpin.{id}"),
                        &format!("Pin {}", i + 1),
                        "Press OK to remove this favorite. Its app or input stays available.",
                    ),
                    None => self.action(
                        id,
                        &item.title,
                        &format!("pin.{id}"),
                        "Add",
                        "Press OK to add this favorite at the end.",
                    ),
                };
                if slot.is_none() && pins.len() >= PINS {
                    row.obstacle = "Remove a favorite to make room.".into();
                }
                row
            })
            .collect();
        if self.library.pins.is_some() {
            rows.push(link(
                "defaults",
                "Restore defaults",
                "defaults",
                "",
                "Review the three original shortcuts on Watch.",
            ));
        }
        page(
            "Edit favorites",
            &format!("{} of {PINS} pinned", pins.len()),
            rows,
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
                    "Hide the app from Apps and Favorites. Its package stays on the TV.",
                )
            } else {
                ("enable", "Turn on", "Show the app in Apps again.")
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
            ROOT => self.watch(sockets),
            "edit" => self.edit(sockets),
            "defaults" if self.library.pins.is_some() => {
                let help =
                    "Use App Store, Remote guide and Home Assistant. Your apps stay installed.";
                page(
                    "Reset favorites?",
                    "Edit favorites",
                    vec![
                        back("Keep favorites", help),
                        self.action("defaults", "Restore defaults", "defaults.pins", "", help),
                    ],
                )
            }
            "devices" => {
                let mut rows = devices(sockets);
                if rows.is_empty() {
                    rows.push(back(
                        "No visible HDMI inputs",
                        "Show a socket in the TV's Input settings.",
                    ));
                }
                page("Devices", "TV inputs", rows)
            }
            "apps" => {
                let mut rows = self.installed();
                rows.push(store());
                page("Apps", "On this TV", rows)
            }
            "tools" => page("TV tools", "On this TV", tools()),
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
                        "Select Lumo Hub in Inputs. You can also assign the Home button to it in Lumo Remote.",
                    ),
                    tip(
                        "arrows",
                        "Arrows and OK",
                        "Move with the arrows. Press OK to open the highlighted item.",
                    ),
                    tip(
                        "keyboard",
                        "Keyboard and mouse",
                        "In web apps use arrows, Enter, Escape and the wheel, and type in an open text box.",
                    ),
                    tip(
                        "exit",
                        "Back and Exit",
                        "Back goes up one page. Exit and Home go to the first page of Lumo Hub.",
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
