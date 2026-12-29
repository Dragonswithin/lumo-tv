// SPDX-License-Identifier: GPL-2.0-or-later
//! Lumo Hub supplies pages and remembers choices. The TV owns the keys,
//! selects actual sockets and draws these pages with the rest of its menus.
pub mod library;
pub mod mcp;
pub mod package;
mod pages;

use library::{Catalog, Installed, Library};
use lumo_line::hub::{PINS, Sockets};
use lumo_line::page::{self, Choice, Order, Page, Row, Value};
use package::MAX_APPS;
use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Result;
use std::path::{Path, PathBuf};

pub struct Hub {
    library: Library,
    catalog: Catalog,
    folder: Option<PathBuf>,
    revision: String,
    changes: u64,
    clients: BTreeSet<u64>,
}

const CHANGED: &str = "This page changed. Open it again.";
const UNAVAILABLE: &str = "This item is unavailable.";
const READ_ONLY: &str = "This session is read only.";

impl Hub {
    pub fn open(folder: &Path, offers: &Path) -> Result<Self> {
        let library = Library::load(folder)?;
        Ok(Self::new(
            library,
            Catalog::load(offers),
            Some(folder.into()),
        ))
    }

    pub fn sample(offers: &Path) -> Self {
        Self::new(Library::default(), Catalog::load(offers), None)
    }

    fn new(library: Library, catalog: Catalog, folder: Option<PathBuf>) -> Self {
        let mut app = Self {
            library,
            catalog,
            folder,
            revision: String::new(),
            changes: 0,
            clients: BTreeSet::new(),
        };
        app.identify();
        app
    }

    /// A freshness check for an already authorized local request. A replacement
    /// package, changed permission or different pin list invalidates the page.
    fn identify(&mut self) {
        let mut hash = DefaultHasher::new();
        // Turning access off and back on must not revive a previous plan.
        self.changes.hash(&mut hash);
        serde_json::to_vec(&(&self.library, &self.catalog.offers))
            .unwrap_or_default()
            .hash(&mut hash);
        self.revision = format!("{:016x}", hash.finish());
    }

    fn commit(&mut self, next: Library) -> std::result::Result<(), &'static str> {
        let folder = self.folder.as_ref().ok_or(READ_ONLY)?;
        next.save(folder)
            .map_err(|_| "Could not save. Check the space for apps.")?;
        self.library = next;
        self.changes = self.changes.wrapping_add(1);
        self.identify();
        Ok(())
    }

    pub fn respond(&mut self, order: &Order) -> Vec<String> {
        order.answer(self.answer(order))
    }

    /// Only private, explicitly attached MCP clients count in System.
    /// A disconnect also drops requests already queued on those sockets.
    pub fn hear(&mut self, socket: &mut lumo_line::server::Server) {
        let news = socket.news();
        self.clients.retain(|client| socket.has(*client));
        for (client, line) in news.lines {
            if !socket.has(client) {
                continue;
            }
            let answer = if let Some(order) = Order::read(&line) {
                let before = self.clients.clone();
                let answer = self.respond(&order);
                for number in before.difference(&self.clients) {
                    socket.disconnect(*number);
                }
                answer
            } else if let Some(lines) = self.assistant_request(&line) {
                self.clients.insert(client);
                lines
            } else {
                vec![r#"{"failed":"unknown"}"#.into()]
            };
            for line in answer {
                socket.say(client, &line);
            }
        }
    }

    fn answer(&mut self, order: &Order) -> std::result::Result<Vec<String>, &'static str> {
        let address = match order {
            Order::Page(id) | Order::Choose { page: id, .. } => id,
        };
        if address.is_empty() {
            return self.settings(order);
        }
        let (sockets, name) = Sockets::read(address).ok_or(UNAVAILABLE)?;
        let mut page = self.page(name, sockets).ok_or(UNAVAILABLE)?;
        let mut lines = Vec::new();
        if let Order::Choose { row, choice, .. } = order {
            let Choice::Text(action) = choice else {
                return Err(CHANGED);
            };
            let current = page
                .rows
                .iter()
                .find(|item| item.id == *row)
                .ok_or(CHANGED)?;
            let Value::Page { id, .. } = &current.value else {
                return Err(CHANGED);
            };
            // No mutation by asking for a page or presenting an arbitrary target.
            if !current.obstacle.is_empty() || id != action {
                return Err(CHANGED);
            }
            let verb = action
                .strip_prefix(&format!("do.{}.", self.revision))
                .ok_or(CHANGED)?;
            let destination = self.perform(verb)?.unwrap_or_else(|| name.to_owned());
            page = self.page(&destination, sockets).ok_or(UNAVAILABLE)?;
            if destination != name {
                lines.push(page::go(&destination));
            }
        }
        lines.extend(page.lines(address));
        Ok(lines)
    }

    fn settings(&mut self, order: &Order) -> std::result::Result<Vec<String>, &'static str> {
        if let Order::Choose { row, choice, .. } = order {
            match (row.as_str(), choice) {
                ("assistant", Choice::Switch(on)) => {
                    let mut next = self.library.clone();
                    next.assistant = *on;
                    self.commit(next)?;
                }
                ("disconnect", Choice::Action) => self.clients.clear(),
                _ => return Err(UNAVAILABLE),
            }
            return Ok(Vec::new());
        }
        let mut disconnect = Row::new("disconnect", "Disconnect AI clients", Value::Action)
            .with_help("End the local AI sessions and discard their plans. This leaves Home Assistant and paired phones alone.");
        if self.clients.is_empty() {
            disconnect.obstacle = "No AI client is connected.".into();
        }
        let open = Row::new(
            "open",
            "Open from Inputs",
            Value::Fact(lumo_line::hub::NAME.into()),
        )
        .with_help("Select Lumo Hub in Inputs even if Home on the phone opens a different source.");
        let clients = Row::new("clients", "Local AI clients", Value::Fact(self.clients.len().to_string()))
            .with_help("Local MCP access uses /system/bin/lumo-hub mcp run=/tmp/lumo-hub. Read the status to check the connection.");
        let edits = Row::new("assistant", "AI edits", Value::Switch(self.library.assistant))
            .with_help("Allow a local AI client to change favorites after confirmation. It cannot install or remove apps.");
        Ok(Page {
            title: lumo_line::hub::NAME.into(),
            summary: "Apps and devices".into(),
            rows: vec![open, clients, edits, disconnect],
            ..Page::default()
        }
        .lines(""))
    }

    fn perform(&mut self, action: &str) -> std::result::Result<Option<String>, &'static str> {
        let (verb, id) = action.split_once('.').ok_or(UNAVAILABLE)?;
        let mut next = self.library.clone();
        let mut destination = None;
        match verb {
            "pin" | "unpin" => {
                next.pins = Some(self.edited_pins(id, verb == "pin")?);
            }
            "defaults" if id == "pins" => {
                next.pins = None;
                destination = Some("edit".to_owned());
            }
            "install" | "update" => {
                let app = self.catalog.offers.get(id).ok_or(UNAVAILABLE)?.clone();
                if let Some(item) = next.apps.iter_mut().find(|item| item.app.id == id) {
                    if verb != "update" || item.app.version >= app.version {
                        return Err(CHANGED);
                    }
                    item.app = app;
                } else {
                    if verb != "install" || next.apps.len() >= MAX_APPS {
                        return Err(UNAVAILABLE);
                    }
                    next.apps.push(Installed { app, enabled: true });
                }
            }
            "disable" | "enable" | "remove" => {
                let item = next
                    .apps
                    .iter_mut()
                    .find(|item| item.app.id == id)
                    .ok_or(UNAVAILABLE)?;
                item.enabled = verb == "enable";
                if !item.enabled
                    && let Some(pins) = &mut next.pins
                {
                    pins.retain(|pin| pin != &format!("app.{id}"));
                }
                if verb == "remove" {
                    next.apps.retain(|item| item.app.id != id);
                    destination = Some("store".to_string());
                }
            }
            _ => return Err(UNAVAILABLE),
        }
        self.commit(next)?;
        Ok(destination)
    }

    // Watch already has the current input and signal details. Keep one
    // spare slot so the first pin does not require removing another.
    const DEFAULTS: [&'static str; 3] = ["store", "guide", "assistant"];

    fn pins(&self) -> Vec<String> {
        self.library
            .pins
            .clone()
            .unwrap_or_else(|| Self::DEFAULTS.map(String::from).into())
    }

    fn edited_pins(&self, id: &str, add: bool) -> std::result::Result<Vec<String>, &'static str> {
        let mut pins = self.pins();
        if !self.library.available(id) || pins.iter().any(|pin| pin == id) == add {
            return Err(CHANGED);
        }
        if add {
            if pins.len() >= PINS {
                return Err("Remove a favorite to make room.");
            }
            pins.push(id.to_string());
        } else {
            pins.retain(|pin| pin != id);
        }
        Ok(pins)
    }
}
