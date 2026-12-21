// SPDX-License-Identifier: GPL-2.0-or-later
//! Read-only TV audio information for the remote's meter and output selector.
//! The adapter supplies fresh values, after authorizing the paired caller.
//! A partial menu must never be mistaken for an unmuted TV.
use serde_json::{Value, json};

pub const STATIC: &str = "/menu_native/static/tv_settings/audio";
pub const DYNAMIC: &str = "/menu_native/dynamic/tv_settings/audio";

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Field {
    Volume,
    Mute,
    Speakers,
    Indicator,
}

const FIELDS: [Field; 4] = [
    Field::Volume,
    Field::Mute,
    Field::Speakers,
    Field::Indicator,
];

impl Field {
    pub fn name(self) -> &'static str {
        match self {
            Self::Volume => "volume",
            Self::Mute => "mute",
            Self::Speakers => "tv_speakers",
            Self::Indicator => "volume_control_display",
        }
    }

    fn definition(self) -> Value {
        let name = match self {
            Self::Volume => "Volume",
            Self::Mute => "Mute",
            Self::Speakers => "Speakers",
            Self::Indicator => "Volume Control Display",
        };
        let mut item = json!({"CNAME":self.name(), "NAME":name, "READONLY":true});
        if self == Self::Volume {
            item["TYPE"] = "T_VALUE_V1".into();
        } else {
            item["TYPE"] = "T_LIST_V1".into();
            item["ELEMENTS"] = if self == Self::Speakers {
                json!(["Auto", "On", "Off"])
            } else {
                json!(["Off", "On"])
            };
        }
        item
    }

    /// Accept only the value for this field, never an entire platform reply.
    /// Preserve Auto as a separate speaker setting. It does not establish
    /// whether the internal speakers or an external receiver is active.
    pub fn normalize(self, raw: &Value) -> Option<Value> {
        if self == Self::Volume {
            let level = match raw {
                Value::String(s)
                    if (1..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()) =>
                {
                    s.parse().ok()?
                }
                _ => raw.as_u64()?,
            };
            return (level <= 100).then(|| level.into());
        }
        let choice = match raw {
            Value::String(s) if s.eq_ignore_ascii_case("on") => "On",
            Value::String(s) if s.eq_ignore_ascii_case("off") => "Off",
            Value::String(s) if self == Self::Speakers && s.eq_ignore_ascii_case("auto") => "Auto",
            _ => return None,
        };
        Some(choice.into())
    }
}

/// A closed set of supported GET routes. An adapter can use the field
/// names to merge the items into a larger menu as other controls arrive.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Query {
    live: bool,
    field: Option<Field>,
}

impl Query {
    pub fn get(path: &str) -> Option<Self> {
        let (base, live) = [(DYNAMIC, true), (STATIC, false)]
            .into_iter()
            .find(|(base, _)| path.starts_with(base))?;
        let field = if path == base {
            None
        } else {
            let name = path.strip_prefix(base)?.strip_prefix('/')?;
            Some(FIELDS.into_iter().find(|f| f.name() == name)?)
        };
        Some(Self { live, field })
    }

    /// Static metadata needs no I/O. A leaf reads exactly one field.
    /// For the folder, report success only with every value present.
    pub fn reply(self, mut read: impl FnMut(Field) -> Option<Value>) -> Option<Value> {
        let mut items = Vec::new();
        for field in FIELDS {
            if self.field.is_some_and(|wanted| field != wanted) {
                continue;
            }
            let mut item = field.definition();
            if self.live {
                item["VALUE"] = field.normalize(&read(field)?)?;
            }
            items.push(item);
        }
        Some(json!({"STATUS":{"RESULT":"SUCCESS"},"ITEMS":items}))
    }

    /// Bind a response to this exact menu or leaf. Reconstruct only
    /// recognized fields so a failed or unrelated reply cannot leak
    /// platform metadata through the FastCGI response.
    pub(crate) fn accepts(self, response: &Value) -> bool {
        let Some(items) = response["ITEMS"].as_array() else {
            return false;
        };
        let required = if self.field.is_some() {
            1
        } else {
            FIELDS.len()
        };
        if items.len() != required {
            return false;
        }
        let expected = self.reply(|field| {
            let item = items.iter().find(|row| row["CNAME"] == field.name())?;
            field.normalize(item.get("VALUE")?)
        });
        expected.as_ref() == Some(response)
    }
}
