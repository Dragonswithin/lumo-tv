// SPDX-License-Identifier: GPL-2.0-or-later
//! Recognized HDMI information for the existing phone reader. Drop all
//! other TV information, including device identifiers and custom labels.
use crate::inputs::Snapshot;
use lumo_manager::{Port, Source};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Value, json};

/// Keep a complete validated observation copyable with its screen revision.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
struct Text<const N: usize>([u8; N]);

impl<const N: usize> Text<N> {
    fn new(s: &str) -> Option<Self> {
        let mut bytes = [0; N];
        bytes.get_mut(..s.len())?.copy_from_slice(s.as_bytes());
        Some(Self(bytes))
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap().trim_end_matches('\0')
    }
}

impl<const N: usize> Serialize for Text<N> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    port: Port,
    resolution: String,
    hz: Option<String>,
    range: Option<String>,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Video {
    port: Port,
    resolution: Text<10>,
    hz: Option<Text<7>>,
    range: Option<&'static str>,
}

impl<'de> Deserialize<'de> for Video {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        Fields::deserialize(de)?
            .try_into()
            .map_err(serde::de::Error::custom)
    }
}

impl TryFrom<Fields> for Video {
    type Error = &'static str;

    fn try_from(fields: Fields) -> Result<Self, Self::Error> {
        let resolution = resolution(&fields.resolution)
            .and_then(|s| Text::new(&s))
            .ok_or("Unknown HDMI resolution")?;
        Ok(Self {
            port: fields.port,
            resolution,
            hz: fields.hz.and_then(rate).and_then(|s| Text::new(&s)),
            range: fields.range.and_then(range),
        })
    }
}

fn field(items: &[Value], name: &str) -> Option<String> {
    let mut matching = items.iter().filter(|row| row["CNAME"] == name);
    let v = matching.next()?.get("VALUE")?;
    if matching.next().is_some() {
        return None;
    }
    match v {
        Value::String(text) if text.len() <= 48 => Some(text.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn digits(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len()) && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit())
}

fn resolution(text: &str) -> Option<String> {
    let timing = text.to_ascii_lowercase().replace(' ', "").replace('×', "x");
    match timing.as_str() {
        "3840x2160" | "2160p" | "4k" | "uhd" | "4kuhd" => Some("4K UHD".into()),
        "7680x4320" | "4320p" | "8k" | "8kuhd" => Some("8K UHD".into()),
        _ => {
            if let Some(lines) = timing.strip_suffix(['i', 'p']) {
                return matches!(
                    lines,
                    "480" | "576" | "720" | "1080" | "1440" | "2160" | "4320"
                )
                .then_some(timing);
            }
            let (w, h) = timing.split_once('x')?;
            (digits(w, 3, 4) && digits(h, 3, 4)).then(|| format!("{w}×{h}"))
        }
    }
}

fn rate(text: String) -> Option<String> {
    let value = text.to_ascii_lowercase();
    let value = value.strip_suffix("hz").unwrap_or(&value).trim();
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if !digits(whole, 1, 3)
        || value.ends_with('.')
        || fraction.len() > 3
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let fraction = fraction.trim_end_matches('0');
    Some(if fraction.is_empty() {
        whole.to_owned()
    } else {
        format!("{whole}.{fraction}")
    })
}

fn range(text: String) -> Option<&'static str> {
    match text.to_ascii_uppercase().as_str() {
        "NO" | "OFF" | "SDR" | "FALSE" | "0" => Some("SDR"),
        "YES" | "ON" | "HDR" | "TRUE" | "1" => Some("HDR"),
        "HDR10" | "HDR 10" => Some("HDR10"),
        "HDR10+" | "HDR 10+" => Some("HDR10+"),
        "DOLBY VISION" | "DOLBYVISION" | "DV" => Some("Dolby Vision"),
        "HLG" => Some("HLG"),
        _ => None,
    }
}

impl Video {
    /// Obtain both snapshots independently, on either side of these reads.
    /// The selected input alone cannot establish the presence of video.
    pub fn observe(before: &Snapshot, items: &[Value], after: &Snapshot) -> Option<Self> {
        if before != after {
            return None;
        }
        let Source::Hdmi(port) = before.view().source else {
            return None;
        };
        Self::from_items(port, items)
    }

    /// A caller must already have bracketed these fields with matching inputs.
    pub(crate) fn from_items(port: Port, items: &[Value]) -> Option<Self> {
        if items.len() > 128 || !field(items, "source_type")?.eq_ignore_ascii_case("HDMI") {
            return None;
        }
        Self::try_from(Fields {
            port,
            resolution: field(items, "resolution")?,
            hz: field(items, "vertical_frequency"),
            range: field(items, "hdr"),
        })
        .ok()
    }

    pub fn port(&self) -> Port {
        self.port
    }

    pub fn resolution(&self) -> &str {
        self.resolution.as_str()
    }

    pub fn hz(&self) -> Option<&str> {
        self.hz.as_ref().map(Text::as_str)
    }

    pub fn range(&self) -> Option<&'static str> {
        self.range
    }

    /// The TV font atlas covers printable ASCII. Keep the phone's
    /// multiplication sign in the API and use an x on the TV.
    pub fn caption(&self) -> String {
        let mut s = self.resolution().replace('×', "x");
        if let Some(hz) = self.hz() {
            s.push_str(&format!(" / {hz} Hz"));
        }
        if let Some(range) = self.range() {
            s.push_str(" / ");
            s.push_str(range);
        }
        s
    }

    pub fn reply(&self) -> Value {
        let mut items = vec![
            json!({"CNAME":"source_type","VALUE":"HDMI"}),
            json!({"CNAME":"resolution","VALUE":self.resolution}),
        ];
        if let Some(hz) = self.hz() {
            let value = hz.parse::<u32>().map_or_else(|_| json!(hz), |n| json!(n));
            items.push(json!({"CNAME":"vertical_frequency","VALUE":value}));
        }
        if let Some(range) = self.range() {
            items.push(json!({"CNAME":"hdr","VALUE":range}));
        }
        json!({"STATUS":{"RESULT":"SUCCESS"},"ITEMS":items})
    }
}
