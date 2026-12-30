// SPDX-License-Identifier: GPL-2.0-or-later
//! HID over GATT. Report Reference supplies the ID outside the value.
//! A map and every value are untrusted. Compile only the input fields
//! we understand, consume padding and keep each ID's keys independently.
//! No input or derived state here is for display or logging.
use lumo_line::{hid::Input, radio::Kind};

// More than the combined keyboard, pointer, consumer and pad layouts.
// Limit both the encoded map and its expansion from Report Count.
const MAP: usize = 4096;
const REPORTS: usize = 16;
const BITS: usize = 512 * 8;
const FIELDS: usize = 512;
const DEPTH: usize = 8;

// Page and usage, including the four-byte form with its own page.
type Usage = (u16, u16);
#[derive(Clone, Copy, Default)]
struct Globals {
    page: u16,
    low: i32,
    high: i32,
    physical: (i32, i32),
    size: usize,
    count: usize,
    id: u8,
}

#[derive(Default)]
struct Local {
    groups: Vec<(Usage, u16)>,
    first: Option<Usage>,
}
impl Local {
    fn add(&mut self, start: Usage, last: Usage) -> Option<()> {
        if self.groups.len() >= 64 || start.0 != last.0 || start.1 > last.1 {
            return None;
        }
        self.groups.push((start, last.1));
        Some(())
    }

    fn usage(&self, mut index: usize) -> Option<Usage> {
        for &((page, lo), hi) in &self.groups {
            let length = usize::from(hi - lo) + 1;
            if index < length {
                return Some((page, lo + index as u16));
            }
            index -= length;
        }
        None
    }
}

#[derive(Clone, Copy)]
struct Collection {
    app: Kind,
    wheel: i32,
}

#[derive(Clone, Copy)]
enum Action {
    Key(u16),
    Array(Usage),
    Relative(usize, i32),
    Pad(Usage),
    Hat,
}

struct Field {
    bit: usize,
    width: usize,
    low: i32,
    high: i32,
    action: Action,
    pointer: bool,
}

struct Report {
    id: u8,
    bits: usize,
    fields: Vec<Field>,
    held: Keys,
}

pub(crate) struct Descriptor {
    kind: Kind,
    reports: Vec<Report>,
    pad: Pad,
    // Some pads use Z and Rz for triggers, others for the second stick.
    rx_ry: bool,
    invalid: u8,
}

fn signed(value: u32, width: usize) -> i32 {
    ((value << (32 - width)) as i32) >> (32 - width)
}

fn application(usage: Usage) -> Kind {
    match usage {
        (1, 6) => Kind::Keyboard,
        (1, 2) => Kind::Mouse,
        (1, 4 | 5) => Kind::Controller,
        (12, 1) => Kind::Remote,
        _ => Kind::Unknown,
    }
}

impl Descriptor {
    pub(crate) fn parse(mut map: &[u8]) -> Option<Self> {
        if map.len() > MAP {
            return None;
        }
        let mut result = Self {
            kind: Kind::Unknown,
            reports: Vec::new(),
            pad: Pad::default(),
            rx_ry: false,
            invalid: 0,
        };
        let (mut g, mut local) = (Globals::default(), Local::default());
        let mut saved = Vec::new();
        let mut collections = Vec::<Collection>::new();
        let mut remaining = FIELDS;
        while let Some((&prefix, rest)) = map.split_first() {
            let n = [0, 1, 2, 4][usize::from(prefix & 3)];
            let (data, tail) = rest.split_at_checked(n)?;
            map = tail;
            let tag = prefix & 0xfc;
            if n != 0 && matches!(tag, 0xa4 | 0xb4 | 0xc0) {
                return None;
            }
            let value = data
                .iter()
                .rev()
                .fold(0u32, |v, b| (v << 8) | u32::from(*b));
            let sign = || if n == 0 { 0 } else { signed(value, n * 8) };
            let upper = |low| {
                if low < 0 {
                    Some(sign())
                } else {
                    i32::try_from(value).ok()
                }
            };
            let usage = (
                if n == 4 { (value >> 16) as u16 } else { g.page },
                value as u16,
            );
            match tag {
                0x04 => g.page = value.try_into().ok()?,
                0x14 => g.low = sign(),
                0x24 => g.high = upper(g.low)?,
                0x34 => g.physical.0 = sign(),
                0x44 => g.physical.1 = upper(g.physical.0)?,
                0x54 | 0x64 => {} // Unit exponent and unit.
                0x74 => g.size = value as usize,
                0x84 if n == 1 && value != 0 => g.id = value as u8,
                0x94 => g.count = value as usize,
                0xa4 if saved.len() < DEPTH => saved.push(g),
                0xb4 => g = saved.pop()?,
                // Designator and string indices/ranges describe the controls.
                // They do not supply usages or consume bits in the report.
                0x38 | 0x48 | 0x58 | 0x78 | 0x88 | 0x98 => {}
                0x08 if local.first.is_none() => local.add(usage, usage)?,
                0x18 if local.first.is_none() => local.first = Some(usage),
                0x28 => {
                    let start = local.first.take()?;
                    local.add(start, usage)?
                }
                // A main item consumes all local usages. Output and
                // Feature items never move the input bit offset.
                0xa0 | 0xc0 | 0x80 | 0x90 | 0xb0 => {
                    if local.first.is_some() {
                        return None;
                    }
                    if tag == 0xa0 {
                        if collections.len() >= DEPTH {
                            return None;
                        }
                        let next = match collections.last() {
                            None if value == 1 => Collection {
                                app: application(local.usage(0)?),
                                wheel: 120,
                            },
                            Some(parent) if value != 1 => *parent,
                            _ => return None,
                        };
                        collections.push(next);
                    } else if tag == 0xc0 {
                        collections.pop()?;
                    } else {
                        let collection = collections.last_mut()?;
                        if !(1..=32).contains(&g.size) || !(1..=BITS).contains(&g.count) {
                            return None;
                        }
                        if tag == 0x80 {
                            // Count even ignored fields against the work limit.
                            remaining = remaining.checked_sub(g.count)?;
                            result.input(*collection, g, &local, value)?;
                        } else if tag == 0xb0 && local.usage(0) == Some((1, 0x48)) {
                            // A fixed Resolution Multiplier gives us fine
                            // wheel steps. Never assume an optional feature
                            // has been negotiated by merely seeing its maximum.
                            let (lo, hi) = g.physical;
                            if lo == hi && lo > 0 && 120 % lo == 0 {
                                collection.wheel = 120 / lo
                            }
                        }
                    }
                    local.groups.clear();
                }
                _ => return None,
            }
        }
        if !collections.is_empty()
            || !saved.is_empty()
            || local.first.is_some()
            || !local.groups.is_empty()
        {
            return None;
        }
        if result.reports.len() > 1 && result.reports.iter().any(|r| r.id == 0) {
            return None;
        }
        if result.kind == Kind::Controller {
            // The Share button in the gamepad collection belongs to the
            // game, but a sibling keyboard must never control TV settings.
            for report in &mut result.reports {
                report
                    .fields
                    .retain(|f| matches!(f.action, Action::Pad(_) | Action::Hat));
            }
        }
        result.reports.retain(|r| !r.fields.is_empty());
        (!result.reports.is_empty()).then_some(result)
    }

    /// A mouse may advertise an extra keyboard for shortcuts. With
    /// encryption alone restrict it to the pointer, buttons and wheel.
    /// Keep each field's original bit offset, even within a shared ID.
    pub(crate) fn for_link(bytes: &[u8], authenticated: bool) -> Option<Self> {
        let mut map = Self::parse(bytes)?;
        if !authenticated && matches!(map.kind, Kind::Keyboard | Kind::Mouse) {
            for r in &mut map.reports {
                r.fields.retain(|f| f.pointer);
            }
            map.reports.retain(|r| !r.fields.is_empty());
            if map.reports.is_empty() {
                return None;
            }
            map.kind = Kind::Mouse;
        }
        Some(map)
    }

    fn input(
        &mut self,
        collection: Collection,
        g: Globals,
        local: &Local,
        flags: u32,
    ) -> Option<()> {
        let id = g.id;
        if !self.accepts(id) {
            if self.reports.len() >= REPORTS {
                return None;
            }
            self.reports.push(Report {
                id,
                bits: 0,
                fields: Vec::new(),
                held: Keys::default(),
            });
        }
        let report = self.reports.iter_mut().find(|r| r.id == id)?;
        let start = report.bits;
        report.bits += g.size * g.count;
        if report.bits > BITS {
            return None;
        }
        let Collection { app, wheel } = collection;
        if app == Kind::Unknown || flags & 1 != 0 {
            return Some(());
        }
        let relative = flags & 4 != 0;
        if g.size > 16 || g.low >= g.high || flags & !0x46 != 0 {
            return None;
        }
        {
            let top = 1_i32 << (g.size - usize::from(g.low < 0));
            if g.low < -top || g.high >= top {
                return None;
            }
        }
        for i in 0..g.count {
            let action = if flags & 2 == 0 {
                // A selector indexes the declared range, starting at
                // Logical Minimum. Never trust a selector as a key code.
                let &[((page, first), last)] = local.groups.as_slice() else {
                    return None;
                };
                if relative || g.low < 0 || g.high - g.low > i32::from(last - first) {
                    return None;
                }
                if !matches!(
                    (app, page),
                    (Kind::Keyboard, 7 | 12) | (Kind::Remote, 12) | (Kind::Mouse, 12)
                ) {
                    continue;
                }
                Action::Array((page, first))
            } else {
                let Some(usage) = local.usage(i) else {
                    continue;
                };
                let switch = g.low == 0 && g.high == 1;
                match (app, usage, relative) {
                    (Kind::Mouse, (1, 0x30 | 0x31), true) => {
                        Action::Relative(usize::from(usage.1 - 0x30), 1)
                    }
                    (Kind::Mouse | Kind::Remote, (12, 0x238), true) => Action::Relative(2, wheel),
                    (Kind::Mouse, (1, 0x38), true) => Action::Relative(3, wheel),
                    (Kind::Controller, (1, 0x39), false) => {
                        if !matches!((g.low, g.high), (1, 8) | (0, 7)) {
                            return None;
                        }
                        Action::Hat
                    }
                    (Kind::Controller, (1, 0x30..=0x35) | (2, 0xc4 | 0xc5), false) => {
                        self.rx_ry |= matches!(usage, (1, 0x33 | 0x34));
                        Action::Pad(usage)
                    }
                    (Kind::Controller, (9, 1..=15) | (12, 0xb2), false) if switch => {
                        Action::Pad(usage)
                    }
                    (Kind::Keyboard, (7 | 12, _), false)
                    | (Kind::Mouse, (9 | 12, _), false)
                    | (Kind::Remote, (12, _), false)
                        if switch =>
                    {
                        let Some(code) = key(usage) else { continue };
                        Action::Key(code)
                    }
                    _ => continue,
                }
            };
            self.kind = match (self.kind, app) {
                (Kind::Controller, _) | (_, Kind::Controller) => Kind::Controller,
                (Kind::Keyboard, _) | (_, Kind::Keyboard) => Kind::Keyboard,
                (Kind::Mouse, _) | (_, Kind::Mouse) => Kind::Mouse,
                _ => Kind::Remote,
            };
            let pointer = app == Kind::Mouse
                && flags & 2 != 0
                && matches!(local.usage(i), Some((1, 0x30 | 0x31 | 0x38) | (9, _)));
            report.fields.push(Field {
                bit: start + g.size * i,
                width: g.size,
                low: g.low,
                high: g.high,
                action,
                pointer,
            });
        }
        Some(())
    }

    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    pub(crate) fn accepts(&self, id: u8) -> bool {
        self.reports.iter().any(|r| r.id == id)
    }

    // Count only a whole, accepted pointer report. In particular, never
    // count keyboard or consumer reports on a composite device.
    pub(crate) fn mouse_report(&self, id: u8) -> bool {
        self.invalid == 0
            && self.kind == Kind::Mouse
            && self
                .reports
                .iter()
                .any(|r| r.id == id && r.fields.iter().any(|f| f.pointer))
    }

    /// A lost or malformed report releases held keys (including repeats).
    /// Sixteen consecutive failures indicate an incompatible report layout.
    pub(crate) fn report(&mut self, id: u8, data: &[u8], out: &mut Vec<Input>) -> bool {
        if self.decode(id, data, out) {
            self.invalid = 0;
            return true;
        }
        for r in &mut self.reports {
            r.held = Keys::default();
        }
        self.pad = Pad::default();
        out.push(Input::Cancel);
        self.invalid = self.invalid.saturating_add(1);
        self.invalid < 16
    }

    fn decode(&mut self, id: u8, data: &[u8], out: &mut Vec<Input>) -> bool {
        let Some(index) = self.reports.iter().position(|r| r.id == id) else {
            return false;
        };
        let report = &self.reports[index];
        if data.len() != report.bits.div_ceil(8) {
            return false;
        }
        let mut next = Sample {
            pad: self.pad,
            ..Sample::default()
        };
        for field in &report.fields {
            if field.read(data, self.rx_ry, &mut next).is_none() {
                return false;
            }
        }
        if self.kind == Kind::Controller {
            self.pad = next.pad;
            let Pad {
                sticks,
                triggers,
                buttons,
                hat,
                share,
            } = self.pad;
            out.push(Input::Controller {
                sticks,
                triggers,
                buttons,
                hat,
                share,
            });
            return true;
        }
        let mut others = Keys::default();
        for other in &self.reports {
            if other.id != id {
                others.include(&other.held)
            }
        }
        report.held.changes(&next.held, &others, out);
        self.reports[index].held = next.held;
        let [dx, dy, x, y] = next.motion;
        if (dx, dy) != (0, 0) {
            out.push(Input::Motion { dx, dy })
        }
        if (x, y) != (0, 0) {
            out.push(Input::Wheel { x, y })
        }
        true
    }
}

#[derive(Default)]
struct Sample {
    held: Keys,
    motion: [i32; 4],
    pad: Pad,
}

impl Field {
    fn read(&self, data: &[u8], rx_ry: bool, next: &mut Sample) -> Option<()> {
        // A field may cross a byte, for example the pair of 12-bit
        // mouse axes. Width and ending bit were checked while parsing.
        let bytes = data.get(self.bit / 8..(self.bit + self.width).div_ceil(8))?;
        let raw = bytes
            .iter()
            .rev()
            .fold(0u64, |v, b| (v << 8) | u64::from(*b));
        let raw = ((raw >> (self.bit % 8)) & ((1u64 << self.width) - 1)) as u32;
        let value = if self.low < 0 {
            signed(raw, self.width)
        } else {
            raw as i32
        };
        let valid = (self.low..=self.high).contains(&value);
        if !valid && !matches!(self.action, Action::Pad(_)) {
            // Null values contribute no key or motion. Hat state is
            // shared between report IDs, so explicitly release it.
            if matches!(self.action, Action::Hat) {
                next.pad.hat = 0;
            }
            return Some(());
        }
        match self.action {
            Action::Key(code) => {
                if value != 0 {
                    next.held.press(code)?
                }
            }
            Action::Array((page, first)) => {
                let item = first + (value - self.low) as u16;
                // Rollover or failed self-test.
                if page == 7 && (1..=3).contains(&item) {
                    return None;
                }
                if let Some(code) = key((page, item)) {
                    next.held.press(code)?
                }
            }
            Action::Relative(index, unit) => {
                next.motion[index] = next.motion[index].checked_add(value * unit)?;
            }
            Action::Hat => next.pad.hat = (value - self.low + 1) as u8,
            Action::Pad(usage) => {
                let pad = &mut next.pad;
                // Round the full declared range to our wire units.
                let scale = |limit: u32| {
                    if !valid {
                        return if limit == 65535 { 32768 } else { 0 };
                    }
                    let range = (self.high - self.low) as u32;
                    (((value - self.low) as u32 * limit + range / 2) / range) as u16
                };
                match usage {
                    (1, 0x30) => pad.sticks[0] = scale(65535),
                    (1, 0x31) => pad.sticks[1] = scale(65535),
                    (1, 0x32) if rx_ry => pad.triggers[0] = scale(1023),
                    (1, 0x35) if rx_ry => pad.triggers[1] = scale(1023),
                    (1, 0x32 | 0x33) => pad.sticks[2] = scale(65535),
                    (1, 0x34 | 0x35) => pad.sticks[3] = scale(65535),
                    (2, 0xc5) => pad.triggers[0] = scale(1023),
                    (2, 0xc4) => pad.triggers[1] = scale(1023),
                    (9, 1..=15) => {
                        let mask = 1u16 << (usage.1 - 1);
                        if !valid || value == 0 {
                            pad.buttons &= !mask
                        } else {
                            pad.buttons |= mask
                        }
                    }
                    (12, 0xb2) => pad.share = valid && value != 0,
                    _ => return None,
                }
            }
        }
        Some(())
    }
}

#[derive(Clone, Copy)]
struct Pad {
    sticks: [u16; 4],
    triggers: [u16; 2],
    hat: u8,
    buttons: u16,
    share: bool,
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            sticks: [32768; 4],
            triggers: [0; 2],
            hat: 0,
            buttons: 0,
            share: false,
        }
    }
}

const MODIFIERS: [u16; 8] = [29, 42, 56, 125, 97, 54, 100, 126];

#[derive(Default)]
struct Keys([u64; 5]);
impl Keys {
    fn press(&mut self, code: u16) -> Option<()> {
        let word = self.0.get_mut(usize::from(code / 64))?;
        let bit = 1 << (code % 64);
        if *word & bit != 0 {
            return None;
        }
        *word |= bit;
        Some(())
    }

    fn include(&mut self, keys: &Keys) {
        for (word, held) in self.0.iter_mut().zip(keys.0) {
            *word |= held
        }
    }

    fn changes(&self, next: &Self, others: &Self, out: &mut Vec<Input>) {
        // Keys still held by another ID never come up. Release the old
        // chord before the first press of the new one.
        for (value, down, up) in [(0, self, next), (1, next, self)] {
            for modifiers in [value == 1, value == 0] {
                for i in 0..self.0.len() {
                    let mut bits = down.0[i] & !(up.0[i] | others.0[i]);
                    while bits != 0 {
                        let code = i as u16 * 64 + bits.trailing_zeros() as u16;
                        if MODIFIERS.contains(&code) == modifiers {
                            out.push(Input::Key { code, value })
                        }
                        bits &= bits - 1;
                    }
                }
            }
        }
    }
}

// HID usages to Linux EV_KEY. Power, sleep and vendor controls never
// become keyboard events. Base handles layout, shortcuts and text entry.
fn key((page, id): Usage) -> Option<u16> {
    Some(match (page, id) {
        (7, 4..=29) => {
            // HID numbers letters in alphabetical order. EV_KEY counts
            // along the three physical rows used by base/src/hid/keys.rs.
            let letter = b'a' + (id - 4) as u8;
            for (start, row) in [
                (16, &b"qwertyuiop"[..]),
                (30, b"asdfghjkl"),
                (44, b"zxcvbnm"),
            ] {
                if let Some(column) = row.iter().position(|&v| v == letter) {
                    return Some(start + column as u16);
                }
            }
            return None;
        }
        (7, 30..=39) => id - 28,
        (7, 40) | (12, 0x41) => 28, // Enter
        (7, 41) => 1,
        (7, 42 | 43) => id - 28, // Backspace, Tab
        (7, 44) => 57,
        (7, 45 | 46) => id - 33,
        (7, 47 | 48) => id - 21,
        (7, 49 | 50) => 43,
        (7, 51..=53) => id - 12,
        (7, 54..=56) => id - 3,
        (7, 57) => 58, // Caps lock
        (7, 58..=67) => id + 1,
        (7, 68 | 69) => id + 19,
        (7, 73) => 110, // Insert
        (7, 74) => 102, // Home
        (7, 75) => 104, // Page up
        (7, 76) => 111, // Delete
        (7, 77) => 107, // End
        (7, 78) => 109, // Page down
        (7, 79) | (12, 0x45) => 106,
        (7, 80) | (12, 0x44) => 105,
        (7, 81) | (12, 0x43) => 108,
        (7, 82) | (12, 0x42) => 103,
        (7, 83) => 69, // Num lock
        (7, 84) => 98,
        (7, 85) => 55,
        (7, 86) => 74,
        (7, 87) => 78,
        (7, 88) => 96,
        // Keypad 1..9, three rows numbered from the bottom in HID.
        (7, 89..=97) => 79 - 4 * ((id - 89) / 3) + (id - 89) % 3,
        (7, 98 | 99) => id - 16,
        (7, 100) => 86,
        (7, 101) | (12, 0x40) => 139,
        (7, 127) | (12, 0xe2) => 113,
        (7, 128) | (12, 0xe9) => 115,
        (7, 129) | (12, 0xea) => 114,
        (7, 0xe0..=0xe7) => MODIFIERS[usize::from(id - 0xe0)],
        (9, 1..=8) => 271 + id,
        (12, 0xb0) => 207,
        (12, 0xb1) => 201,
        (12, 0xb3) => 208,
        (12, 0xb4) => 168,
        (12, 0xb5) => 163,
        (12, 0xb6) => 165,
        (12, 0xb7) => 166,
        (12, 0xcd) => 164,
        (12, 0x223) => 172,
        (12, 0x224) => 158,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn map(hex: &str) -> Vec<u8> {
        hex.split_ascii_whitespace()
            .map(|v| u8::from_str_radix(v, 16).unwrap())
            .collect()
    }
    // Same simple layouts as the LE lab. Report Reference, not the
    // notification, provides each report ID.
    const KEYBOARD: &str = "05 01 09 06 a1 01 85 01 05 07 19 e0 29 e7 15 00 25 01 75 01 95 08 81 02
        75 08 95 01 81 01 19 00 29 65 15 00 25 65 95 06 81 00 c0";
    const REMOTE: &str =
        "05 0c 09 01 a1 01 85 02 15 00 26 ff 03 19 00 2a ff 03 75 10 95 01 81 00 c0";
    const MOUSE: &str = "05 01 09 02 a1 01 85 01 09 01 a1 00 05 09 19 01 29 03 15 00 25 01 75 01
        95 03 81 02 75 05 95 01 81 01 05 01 09 30 09 31 09 38 15 81 25 7f 75 08 95 03 81 06 c0 c0";

    #[test]
    fn keyboard_rows_and_remote_directions_match_linux_input() {
        let letters = (4..=29)
            .map(|usage| key((7, usage)).unwrap())
            .collect::<std::collections::BTreeSet<_>>();
        assert!(
            letters
                .into_iter()
                .eq((16..=25).chain(30..=38).chain(44..=50))
        );
        for step in 0..4 {
            assert!(key((7, 79 + step)) == key((12, 0x45 - step)));
        }
        for (usage, number) in [
            (4, 30),
            (29, 44),
            (42, 14),
            (76, 111),
            (89, 79),
            (93, 76),
            (97, 73),
        ] {
            assert!(key((7, usage)) == Some(number));
        }
        assert!(key((7, 102)).is_none() && key((12, 0x30)).is_none());
    }

    #[test]
    fn independent_keys_and_consumer_controls() {
        let mut d = Descriptor::parse(&[map(KEYBOARD), map(REMOTE)].concat()).unwrap();
        assert!(d.kind() == Kind::Keyboard && d.accepts(1) && d.accepts(2) && !d.accepts(0));
        let mut out = Vec::new();
        let chord = [2, 0, 4, 0, 0, 0, 0, 0];
        assert!(d.report(1, &chord, &mut out));
        assert!(d.report(1, &chord, &mut out));
        assert!(d.report(2, &[0xcd, 0], &mut out));
        assert!(d.report(1, &[0; 8], &mut out));
        assert!(d.report(2, &[0; 2], &mut out));
        let key = |code, value| Input::Key { code, value };
        assert!(
            out == [
                key(42, 1),
                key(30, 1),
                key(164, 1),
                key(30, 0),
                key(42, 0),
                key(164, 0)
            ]
        );
    }

    #[test]
    fn unauthenticated_mouse_never_sends_keys_or_consumer_controls() {
        assert!(Descriptor::for_link(&map(KEYBOARD), false).is_none());
        assert!(Descriptor::for_link(&map(KEYBOARD), true).is_some());
        let composite = [map(KEYBOARD), map(MOUSE), map(REMOTE)].concat();
        let mut d = Descriptor::for_link(&composite, false).unwrap();
        assert!(d.kind() == Kind::Mouse && !d.accepts(2));
        let mut out = Vec::new();
        let report = [1, 0, 4, 0, 0, 0, 0, 0, 1, 23, 0, 1];
        assert!(d.report(1, &[], &mut out) && !d.mouse_report(1));
        out.clear();
        assert!(d.report(1, &report, &mut out));
        assert!(d.mouse_report(1) && !d.mouse_report(2));
        assert!(
            out == [
                Input::Key {
                    code: 272,
                    value: 1
                },
                Input::Motion { dx: 23, dy: 0 },
                Input::Wheel { x: 0, y: 120 }
            ]
        );
        let mut d = Descriptor::for_link(&composite, true).unwrap();
        out.clear();
        assert!(d.accepts(2) && d.report(1, &report, &mut out));
        assert!(!d.mouse_report(1));
        assert!(out.contains(&Input::Key { code: 30, value: 1 }));
    }

    #[test]
    fn short_zero_and_unused_local_items_do_not_change_keys() {
        let bytes = map(&KEYBOARD.replace("15 00", "14 38 49 03 59 05 78 89 03 99 05"));
        let mut d = Descriptor::parse(&bytes).unwrap();
        let mut out = Vec::new();
        assert!(d.report(1, &[0, 255, 4, 0, 0, 0, 0, 0], &mut out));
        assert!(d.report(1, &[0, 127, 102, 0, 0, 0, 0, 0], &mut out));
        assert!(
            out == [
                Input::Key { code: 30, value: 1 },
                Input::Key { code: 30, value: 0 }
            ]
        );
    }

    #[test]
    fn an_invalid_report_releases_the_chord_and_a_good_report_clears_the_streak() {
        let mut d = Descriptor::parse(&map(KEYBOARD)).unwrap();
        let mut out = Vec::new();
        let held = [1, 0, 4, 0, 0, 0, 0, 0];
        assert!(d.report(1, &held, &mut out));
        let initial = std::mem::take(&mut out);
        for data in [
            &[0; 7][..],
            &[0; 9],
            &[0, 0, 1, 0, 0, 0, 0, 0],
            &[0, 0, 9, 9, 0, 0, 0, 0],
        ] {
            assert!(d.report(1, data, &mut out));
            assert!(out == [Input::Cancel]);
            out.clear();
        }
        assert!(d.report(1, &held, &mut out));
        assert!(out == initial);
        for count in 1..=16 {
            out.clear();
            assert_eq!(d.report(1, &[], &mut out), count < 16);
            assert!(out == [Input::Cancel]);
        }
    }

    #[test]
    fn shared_keys_need_the_last_release_and_output_ids_do_not_subscribe() {
        let mut desc = map(REMOTE);
        desc.pop();
        desc.extend(map("85 04 91 02 c0"));
        desc.extend(map(&REMOTE.replace("85 02", "85 03")));
        let mut d = Descriptor::parse(&desc).unwrap();
        assert!(d.kind() == Kind::Remote && !d.accepts(4));
        let mut out = Vec::new();
        for id in [2, 3] {
            assert!(d.report(id, &[0xe9, 0], &mut out))
        }
        assert!(d.report(2, &[0, 0], &mut out));
        assert!(
            out == [Input::Key {
                code: 115,
                value: 1
            }]
        );
        assert!(d.report(3, &[0, 0], &mut out));
        assert!(
            out.last()
                == Some(&Input::Key {
                    code: 115,
                    value: 0
                })
        );
    }

    #[test]
    fn mouse_reports_are_relative_and_padded() {
        let mut d = Descriptor::parse(&map(MOUSE)).unwrap();
        let mut out = Vec::new();
        assert!(d.kind() == Kind::Mouse);
        assert!(d.report(1, &[1, 12, 249, 255], &mut out));
        assert!(d.report(1, &[249, 0, 0, 0], &mut out));
        assert!(d.report(1, &[0, 128, 0, 0], &mut out));
        assert!(d.report(1, &[0; 4], &mut out));
        assert!(
            out == [
                Input::Key {
                    code: 272,
                    value: 1
                },
                Input::Motion { dx: 12, dy: -7 },
                Input::Wheel { x: 0, y: -120 },
                Input::Key {
                    code: 272,
                    value: 0
                }
            ]
        );
    }

    #[test]
    fn side_buttons_packed_axes_fine_scroll_and_horizontal_pan() {
        let descriptor = map(
            "05 01 09 02 a1 01 05 09 19 01 29 08 15 00 25 01 75 01 95 08 81 02
            05 01 09 30 09 31 16 00 f8 26 ff 07 75 0c 95 02 81 06
            a1 02 a4 09 48 15 00 25 01 35 08 45 08 75 01 95 01 b1 02 b4
            09 38 15 81 25 7f 75 08 95 01 81 06 c0
            05 0c 0a 38 02 81 06 c0",
        );
        let mut d = Descriptor::parse(&descriptor).unwrap();
        let mut out = Vec::new();
        assert!(d.report(0, &[8, 0xff, 0x07, 0x80, 0xfe, 1], &mut out));
        assert!(
            out == [
                Input::Key {
                    code: 275,
                    value: 1
                },
                Input::Motion {
                    dx: 2047,
                    dy: -2048
                },
                Input::Wheel { x: 120, y: -30 }
            ]
        );
    }

    fn controller(other: bool) -> Vec<u8> {
        let mut desc = map("05 01 09 05 a1 01 85 01");
        let first = "05 01 09 30 09 31 15 00 27 ff ff 00 00 75 10 95 02 81 02";
        let second = "05 01 09 32 09 35 15 00 27 ff ff 00 00 75 10 95 02 81 02";
        let left = "05 02 09 c5 15 00 26 ff 03 75 0a 95 01 81 02 75 06 81 03";
        let right = "05 02 09 c4 15 00 26 ff 03 75 0a 95 01 81 02 75 06 81 03";
        let hat = "05 01 09 39 15 01 25 08 75 04 95 01 81 42";
        let buttons = "05 09 19 01 29 0f 15 00 25 01 75 01 95 0f 81 02";
        let share = "05 0c 09 b2 15 00 25 01 75 01 95 01 81 02";
        if other {
            for part in [
                second,
                first,
                right,
                left,
                share,
                buttons,
                hat,
                "75 0c 81 03 c0",
            ] {
                desc.extend(map(part))
            }
        } else {
            for part in [
                first,
                second,
                left,
                right,
                hat,
                "75 04 81 03",
                buttons,
                "95 01 81 03",
                share,
                "75 07 81 03 c0",
            ] {
                desc.extend(map(part))
            }
        }
        desc
    }

    #[test]
    fn reordered_controller_layouts_preserve_share_and_all_axes() {
        for other in [false, true] {
            let mut d = Descriptor::parse(&controller(other)).unwrap();
            assert!(d.kind() == Kind::Controller);
            let fields: [u16; 8] = if other {
                [432, 50123, 111, 65432, 910, 231, 0x8003, 6]
            } else {
                [111, 65432, 432, 50123, 231, 910, 0x0106, 0x0140]
            };
            let mut data = fields
                .into_iter()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>();
            let mut out = Vec::new();
            assert!(d.report(1, &data, &mut out));
            assert!(
                out == [Input::Controller {
                    sticks: [111, 65432, 432, 50123],
                    triggers: [231, 910],
                    buttons: 0x4001,
                    hat: 6,
                    share: true
                }]
            );
            data[9] |= 4;
            assert!(d.report(1, &data, &mut out));
            assert!(out[0] == out[1]);
            data.fill(0);
            data[if other { 14 } else { 12 }] = 9;
            assert!(d.report(1, &data, &mut out));
            assert!(matches!(out.last(), Some(Input::Controller { hat: 0, .. })));
        }
    }

    #[test]
    fn controller_reports_share_state_without_becoming_tv_keys() {
        let mut desc = map("05 01 09 05 a1 01 85 01 09 39 15 00 25 07 75 04 95 01 81 42
            85 02 05 09 09 01 15 00 25 01 75 01 95 01 81 02 c0");
        let mut d = Descriptor::parse(&desc).unwrap();
        let mut out = Vec::new();
        for (id, value) in [(1, 0), (2, 1), (1, 15), (2, 0)] {
            assert!(d.report(id, &[value], &mut out));
        }
        assert!(matches!(
            out.as_slice(),
            [
                Input::Controller {
                    hat: 1,
                    buttons: 0,
                    ..
                },
                Input::Controller {
                    hat: 1,
                    buttons: 1,
                    ..
                },
                Input::Controller {
                    hat: 0,
                    buttons: 1,
                    ..
                },
                Input::Controller {
                    hat: 0,
                    buttons: 0,
                    ..
                },
            ]
        ));
        desc.extend(map(REMOTE));
        desc.extend(map(&KEYBOARD.replace("85 01", "85 03")));
        let mut d = Descriptor::for_link(&desc, false).unwrap();
        assert!(d.kind() == Kind::Controller && !d.accepts(3));
        out.clear();
        assert!(d.report(2, &[1, 0xcd, 0], &mut out));
        assert!(matches!(
            out.as_slice(),
            [Input::Controller { buttons: 1, .. }]
        ));
    }

    #[test]
    fn bounded_maps_and_values() {
        for bad in [
            "",
            "05 01 09 06 a1 01 85",
            "05 01 09 06 a1 01 85 00",
            "fe",
            "b4",
            "c0",
            "05 01 09 06 a1 01 05 07 19 20 29 01",
            "05 01 09 06 a1 01 75 01 97 ff ff ff ff 81 01 c0",
        ] {
            assert!(Descriptor::parse(&map(bad)).is_none());
        }
        assert!(Descriptor::parse(&[0xa4; DEPTH + 1]).is_none());
        assert!(Descriptor::parse(&[0; MAP + 1]).is_none());
        let mut output = Vec::new();
        for mut bytes in [map(KEYBOARD), map(REMOTE), map(MOUSE), controller(false)] {
            for i in 0..bytes.len() {
                assert!(Descriptor::parse(&bytes[..i]).is_none());
                let old = bytes[i];
                for change in [0, 1, 0x80, 0xff] {
                    bytes[i] = change;
                    if let Some(mut d) = Descriptor::parse(&bytes) {
                        for index in 0..d.reports.len() {
                            let report = &d.reports[index];
                            let (id, len) = (report.id, report.bits.div_ceil(8));
                            for pattern in [0, 1, 0x80, 0xff] {
                                output.clear();
                                d.report(id, &vec![pattern; len], &mut output);
                            }
                        }
                    }
                }
                bytes[i] = old;
            }
        }
    }
}
