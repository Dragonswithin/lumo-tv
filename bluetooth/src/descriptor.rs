// SPDX-License-Identifier: GPL-2.0-or-later
//! HID over GATT. Report Reference supplies the ID outside the value.
//! A map and every value are untrusted. Compile only the input fields
//! we understand, consume padding and keep each ID's keys independently.
//! A field or application collection we don't understand only loses itself.
//! The whole map is refused when its bits can't be counted, a limit is
//! passed or nothing usable is left, and `Refusal` says where.
//! No input or derived state here is for display or logging.
use lumo_line::{hid::Input, radio::Kind};

// More than the combined keyboard, pointer, consumer and pad layouts.
// Limit both the encoded map and its expansion from Report Count.
const MAP: usize = 4096;
const REPORTS: usize = 16;
const BITS: usize = 512 * 8;
const FIELDS: usize = 512;
const DEPTH: usize = 8;
// Single usages that one selector may name.
const LIST: usize = 32;

/// Why a map was refused. Holds one item and its place, never the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    Item { tag: u8, value: u32, at: usize },
    NoReport,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::Item { tag, value, at } => {
                write!(f, "map refused: item {tag:02x} value {value:x} byte {at}")
            }
            Self::NoReport => f.write_str("no report left"),
        }
    }
}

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
    /// The usages can't be trusted, so the field that takes them is skipped.
    bad: bool,
}
impl Local {
    fn add(&mut self, start: Usage, last: Usage) -> Option<()> {
        if self.groups.len() >= 64 {
            return None;
        }
        if start.0 != last.0 || start.1 > last.1 {
            self.bad = true;
        } else {
            self.groups.push((start, last.1));
        }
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
    /// A selector that names its usages one by one, in `Descriptor::lists`.
    List(usize),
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
    lists: Vec<Vec<Usage>>,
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
    pub(crate) fn parse(map: &[u8]) -> Result<Self, Refusal> {
        let mut item = (0, 0, map.len());
        let read = (map.len() <= MAP)
            .then(|| Self::read(map, &mut item))
            .flatten();
        let Some(mut result) = read else {
            let (tag, value, at) = item;
            return Err(Refusal::Item { tag, value, at });
        };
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
        if result.reports.is_empty() {
            return Err(Refusal::NoReport);
        }
        Ok(result)
    }

    /// `item` is left at the one that stopped the reading.
    fn read(mut map: &[u8], item: &mut (u8, u32, usize)) -> Option<Self> {
        let whole = map.len();
        let mut result = Self {
            lists: Vec::new(),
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
            *item = (prefix, 0, whole - map.len());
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
            item.1 = value;
            let sign = || if n == 0 { 0 } else { signed(value, n * 8) };
            let upper = |low| {
                if low < 0 {
                    sign()
                } else {
                    i32::try_from(value).unwrap_or(i32::MAX)
                }
            };
            let usage = (
                if n == 4 { (value >> 16) as u16 } else { g.page },
                value as u16,
            );
            match tag {
                0x04 => g.page = value.try_into().ok()?,
                0x14 => g.low = sign(),
                0x24 => g.high = upper(g.low),
                0x34 => g.physical.0 = sign(),
                0x44 => g.physical.1 = upper(g.physical.0),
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
                0x08 | 0x18 => local.bad = true,
                0x28 => match local.first.take() {
                    Some(start) => local.add(start, usage)?,
                    None => local.bad = true,
                },
                // A main item consumes all local usages. Output and
                // Feature items never move the input bit offset.
                0xa0 | 0xc0 | 0x80 | 0x90 | 0xb0 => {
                    local.bad |= local.first.take().is_some();
                    if tag == 0xa0 {
                        if collections.len() >= DEPTH {
                            return None;
                        }
                        // An application inside another, or one without a
                        // usage we know, is skipped with all that it holds.
                        let unknown = Collection {
                            app: Kind::Unknown,
                            wheel: 120,
                        };
                        let next = match collections.last() {
                            None if value == 1 => Collection {
                                app: local.usage(0).map_or(Kind::Unknown, application),
                                wheel: 120,
                            },
                            Some(parent) if value != 1 => *parent,
                            _ => unknown,
                        };
                        collections.push(next);
                    } else if tag == 0xc0 {
                        collections.pop()?;
                    } else {
                        let collection = collections.last_mut()?;
                        if g.size > BITS || g.count > BITS {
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
                    local = Local::default();
                }
                // Another local item, such as a delimiter, moves no bits.
                _ if tag & 0x0c == 0x08 => local.bad = true,
                _ => return None,
            }
        }
        if !collections.is_empty()
            || !saved.is_empty()
            || local.first.is_some()
            || !local.groups.is_empty()
        {
            *item = (0, 0, whole);
            return None;
        }
        if result.reports.len() > 1 && result.reports.iter().any(|r| r.id == 0) {
            *item = (0x85, 0, whole);
            return None;
        }
        Some(result)
    }

    /// A mouse may advertise an extra keyboard for shortcuts. With
    /// encryption alone restrict it to the pointer, buttons and wheel.
    /// Keep each field's original bit offset, even within a shared ID.
    pub(crate) fn for_link(bytes: &[u8], authenticated: bool) -> Result<Self, Refusal> {
        let mut map = Self::parse(bytes)?;
        if !authenticated && matches!(map.kind, Kind::Keyboard | Kind::Mouse) {
            for r in &mut map.reports {
                r.fields.retain(|f| f.pointer);
            }
            map.reports.retain(|r| !r.fields.is_empty());
            if map.reports.is_empty() {
                return Err(Refusal::NoReport);
            }
            map.kind = Kind::Mouse;
        }
        Ok(map)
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
        report.bits = g
            .size
            .checked_mul(g.count)
            .and_then(|bits| bits.checked_add(start))
            .filter(|&bits| bits <= BITS)?;
        let Collection { app, wheel } = collection;
        if app == Kind::Unknown || flags & 1 != 0 {
            return Some(());
        }
        let relative = flags & 4 != 0;
        // From here a field we don't understand only loses itself. Of the
        // flags, "no preferred state" (0x20) and "null state" (0x40) say
        // nothing about how the bits are read.
        if local.bad || flags & !0x66 != 0 || !(1..=16).contains(&g.size) || g.low >= g.high {
            return Some(());
        }
        let top = 1_i32 << (g.size - usize::from(g.low < 0));
        if g.low < -top || g.high >= top {
            return Some(());
        }
        let selector = if flags & 2 == 0 {
            // A selector indexes its usages, starting at Logical
            // Minimum. Never trust a selector as a key code.
            if relative || g.low < 0 {
                return Some(());
            }
            let allowed = |page| {
                matches!(
                    (app, page),
                    (Kind::Keyboard, 7 | 12) | (Kind::Remote, 12) | (Kind::Mouse, 12)
                )
            };
            match local.groups.as_slice() {
                &[((page, first), last)] if first != last => {
                    if g.high - g.low > i32::from(last - first) || !allowed(page) {
                        return Some(());
                    }
                    Some(Action::Array((page, first)))
                }
                groups
                    if groups.len() <= LIST
                        && groups.iter().all(|&((_, first), last)| first == last)
                        && groups.iter().any(|&((page, _), _)| allowed(page)) =>
                {
                    // A usage of another page keeps its place and does nothing.
                    let list = groups.iter().map(
                        |&(usage, _)| {
                            if allowed(usage.0) { usage } else { (0, 0) }
                        },
                    );
                    self.lists.push(list.collect());
                    Some(Action::List(self.lists.len() - 1))
                }
                _ => return Some(()),
            }
        } else {
            None
        };
        for i in 0..g.count {
            let action = if let Some(selector) = selector {
                selector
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
            if field
                .read(data, &self.lists, self.rx_ry, &mut next)
                .is_none()
            {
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

impl Sample {
    /// The key that a selector names, if it is one.
    fn select(&mut self, usage: Usage) -> Option<()> {
        // Rollover or failed self-test.
        if usage.0 == 7 && (1..=3).contains(&usage.1) {
            return None;
        }
        match key(usage) {
            Some(code) => self.held.press(code),
            None => Some(()),
        }
    }
}

impl Field {
    fn read(
        &self,
        data: &[u8],
        lists: &[Vec<Usage>],
        rx_ry: bool,
        next: &mut Sample,
    ) -> Option<()> {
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
                next.select((page, first + (value - self.low) as u16))?
            }
            Action::List(list) => {
                if let Some(&usage) = lists.get(list)?.get((value - self.low) as usize) {
                    next.select(usage)?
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
mod tests;
