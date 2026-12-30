// SPDX-License-Identifier: GPL-2.0-or-later
//! Small, self-contained TV apps. A package is a graph of screens with up to
//! four remote choices and two local counters. Every transition needs a press.
//! No executable code, addresses, timers, paths, background work or TV commands.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_BYTES: usize = 16 * 1024;
pub const MAX_APPS: usize = 12;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub format: u8,
    pub id: String,
    pub title: String,
    pub version: u32,
    pub summary: String,
    /// Optional on older packages. Default serialization stays byte-for-byte
    /// unchanged, including the installed size and catalog comparison.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_awake: bool,
    pub screens: Vec<Screen>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    pub heading: String,
    pub body: String,
    pub choices: Vec<Button>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Button {
    pub label: String,
    pub to: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<Count>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Count {
    AddA,
    AddB,
    TakeA,
    TakeB,
    Reset,
}

/// The entire session fits in a page address. Back or Exit forgets it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub screen: usize,
    a: u8,
    b: u8,
}

impl Position {
    pub fn id(self, app: &str) -> String {
        format!("run.{app}.{}.{}.{}", self.screen, self.a, self.b)
    }

    pub fn read(name: &str) -> Option<(&str, Self)> {
        let mut fields = name.strip_prefix("run.")?.split('.');
        let app = fields.next()?;
        let here = Self {
            screen: fields.next()?.parse().ok()?,
            a: fields.next()?.parse().ok()?,
            b: fields.next()?.parse().ok()?,
        };
        (here.a <= 99 && here.b <= 99 && fields.next().is_none()).then_some((app, here))
    }

    pub fn fill(self, text: &str) -> String {
        text.replace("$a", &self.a.to_string())
            .replace("$b", &self.b.to_string())
    }

    pub fn press(mut self, button: &Button) -> Self {
        self.screen = button.to;
        match button.count {
            Some(Count::AddA) => self.a = (self.a + 1).min(99),
            Some(Count::AddB) => self.b = (self.b + 1).min(99),
            Some(Count::TakeA) => self.a = self.a.saturating_sub(1),
            Some(Count::TakeB) => self.b = self.b.saturating_sub(1),
            Some(Count::Reset) => (self.a, self.b) = (0, 0),
            None => {}
        }
        self
    }
}

impl Package {
    /// The release contains the full definitions of these local apps.
    /// Compare parsed fields, since catalog export removes formatting.
    /// There is no publisher field that an outside package can claim.
    pub fn publisher(&self) -> Option<&'static str> {
        let original: &[u8] = match self.id.as_str() {
            "lanternbay" => include_bytes!("../catalog/lanternbay.lumo"),
            "quickcount" => include_bytes!("../catalog/quickcount.lumo"),
            "scoreboard" => include_bytes!("../catalog/scoreboard.lumo"),
            _ => return None,
        };
        let expected = serde_json::from_slice::<Self>(original).ok()?;
        (self == &expected).then_some("Lumo TV")
    }

    pub fn bytes(&self) -> usize {
        serde_json::to_vec(self).map_or(usize::MAX, |data| data.len())
    }

    /// Keep titles legible with the smallest TV font. The first format uses
    /// printable ASCII, with the same two placeholders everywhere in an app.
    pub fn valid(&self) -> bool {
        let fits = |s: &str, limit| {
            !s.trim().is_empty() && s.len() <= limit && s.bytes().all(|b| (32..=126).contains(&b))
        };
        if self.format != 1
            || self.version == 0
            || !lumo_line::hub::valid_package(&self.id)
            || !fits(&self.title, 24)
            || !fits(&self.summary, 96)
            || !(1..=32).contains(&self.screens.len())
            || self.bytes() > MAX_BYTES
        {
            return false;
        }
        let mut reached = BTreeSet::new();
        let mut visit = vec![0];
        while let Some(i) = visit.pop() {
            if !reached.insert(i) {
                continue;
            }
            let Some(screen) = self.screens.get(i) else {
                return false;
            };
            if !fits(&screen.heading, 40)
                || !fits(&screen.body, 150)
                || !(1..=4).contains(&screen.choices.len())
            {
                return false;
            }
            let mut labels = BTreeSet::new();
            for button in &screen.choices {
                if !fits(&button.label, 19) || !labels.insert(&button.label) {
                    return false;
                }
                visit.push(button.to);
            }
        }
        reached.len() == self.screens.len()
    }
}
