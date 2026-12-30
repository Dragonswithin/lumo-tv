// SPDX-License-Identifier: GPL-2.0-or-later
//! What a page of the menu says. `menu` draws it.

/// A page of the menu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    /// 0 for the first page, more for the pages below it. It tells from which side the
    /// page comes. Two pages one after the other are the same one if this and the title
    /// are the same.
    pub depth: usize,
    pub title: String,
    /// What the page is about, such as the input whose settings it has. May be empty.
    pub about: String,
    /// The time, beside the title if that leaves room for it. Empty if the TV does not know
    /// it.
    pub clock: String,
    pub rows: Vec<Row>,
    /// The row with the focus. Without one, the title has it. OK goes back there, for
    /// people who only have the buttons on the TV.
    pub focus: Option<usize>,
    /// One or two sentences about the row with the focus. May be empty.
    pub help: String,
    /// Only the row with the focus stays, low in the picture, so that nothing covers what
    /// somebody judges while a level changes.
    pub alone: bool,
}

impl Page {
    /// A live list can change between the draw and a click. Compare
    /// the labels without retaining the strings in the pointer state.
    pub(crate) fn identity(&self, row: Option<usize>) -> Option<u64> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.title.hash(&mut h);
        if let Some(i) = row {
            self.rows.get(i)?.title.hash(&mut h);
        }
        Some(h.finish())
    }

    /// How far it lies below the picture of an input, which is 0, see `View::next_floor`. A
    /// row that is alone lies right below its list, and above the pages that the list leads to.
    pub fn floor(&self) -> usize {
        1 + 2 * self.depth + usize::from(self.alone)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub title: String,
    pub value: Value,
    /// Whether it has an effect now. If not, the row is dim, but it can have the focus:
    /// the help says why.
    pub works: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Leads to a page of its own. The text says what is set there. May be empty.
    Page(String),
    Switch(bool),
    /// With a negative `lowest`, the bar begins at 0.
    Level {
        value: i16,
        lowest: i16,
        highest: i16,
    },
    /// One of `count` values, changed with Left and Right.
    Choice {
        name: String,
        place: usize,
        count: usize,
    },
    /// One value on a page that lists them all. The note says more about it, such as the
    /// time in a time zone. May be empty.
    Pick {
        chosen: bool,
        note: String,
    },
    /// Something that OK does.
    Action,
    /// Something to read.
    Fact(String),
}

/// Where a level is between its lowest and its highest value, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Scale {
    /// The bright part of its bar, from and to.
    pub fill: [f32; 2],
    /// The end where it begins. In a level with two directions this is the place of 0.
    pub zero: f32,
}

impl Page {
    /// The row with the focus.
    pub fn row(&self) -> Option<&Row> {
        self.rows.get(self.focus?)
    }
}

impl Value {
    pub(super) fn scale(&self) -> Option<Scale> {
        let Self::Level {
            value,
            lowest,
            highest,
        } = *self
        else {
            return None;
        };
        let [value, lowest, highest] = [value, lowest, highest].map(f32::from);
        let width = (highest - lowest).max(1.0);
        let place = |value: f32| ((value - lowest) / width).clamp(0.0, 1.0);
        let (zero, value) = (place(lowest.max(0.0)), place(value));
        let fill = [zero.min(value), zero.max(value)];
        Some(Scale { fill, zero })
    }

    /// Where the part is that moves inside of the row: the knob of a switch, 0 or 1, or
    /// the mark of a choice, from 0.
    pub(super) fn knob(&self) -> f32 {
        match *self {
            Self::Switch(on) => f32::from(u8::from(on)),
            Self::Choice { place, count, .. } => place.min(count.max(1) - 1) as f32,
            _ => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_shows_where_the_value_is() {
        let level = |value, lowest, highest| {
            let level = Value::Level {
                value,
                lowest,
                highest,
            };
            let Scale { fill, zero } = level.scale().unwrap();
            (fill, zero)
        };
        assert_eq!(level(0, 0, 100), ([0.0, 0.0], 0.0));
        assert_eq!(level(70, 0, 100), ([0.0, 0.7], 0.0));
        assert_eq!(level(20, 10, 30), ([0.0, 0.5], 0.0));
        // Around 0 it goes to both sides.
        assert_eq!(level(0, -32, 32), ([0.5, 0.5], 0.5));
        assert_eq!(level(16, -32, 32), ([0.5, 0.75], 0.5));
        assert_eq!(level(-32, -32, 32), ([0.0, 0.5], 0.5));
        // Nonsense stays within the bar.
        assert_eq!(level(300, 0, 100), ([0.0, 1.0], 0.0));
        assert_eq!(level(5, 5, 5), ([0.0, 0.0], 0.0));
        assert_eq!(level(-5, -10, -1).1, 1.0);
        let whole = level(i16::MIN, i16::MIN, i16::MAX);
        assert_eq!(whole.0, [0.0, whole.1]);
        assert_eq!(Value::Switch(true).scale(), None);
    }

    #[test]
    fn a_knob_is_where_the_value_is() {
        let choice = |place, count| {
            let name = String::new();
            Value::Choice { name, place, count }.knob()
        };
        assert_eq!([choice(0, 4), choice(3, 4)], [0.0, 3.0]);
        assert_eq!([choice(9, 2), choice(3, 0)], [1.0, 0.0]);
        assert_eq!(Value::Switch(true).knob(), 1.0);
        assert_eq!(Value::Action.knob(), 0.0);
    }
}
