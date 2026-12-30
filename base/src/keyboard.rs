// SPDX-License-Identifier: GPL-2.0-or-later
//! A keyboard on the screen, for a name or a password: what the keys do with it.
//!
//! `Keyboard` knows the text so far, what is on its keys and which of them has the focus.
//! It gets the keys of the TV until the text is done or the person leaves. How it looks
//! is the work of `view`.
//!
//! A text should need few presses. The focus goes around at every edge, so no key is far
//! away. Large letters and signs count for one letter, because most texts go on with
//! small ones, and Menu brings them wherever the focus is. The digits of a remote control
//! are written at once.
//!
//! A PIN has digits only, so its keyboard has two rows: the digits, and what ends it.
//!
//! The three buttons on the TV are enough, too. Two of them go through all keys in one
//! line, and from row to row while they are held. The third one chooses. The title is the
//! way back, as on a page of the menu. It is far from the keys, so that nobody leaves by
//! accident: above the text, and between the last key and the first one.
use crate::keys::{Button, Key};
use crate::lock;
use std::fmt;
use std::ops::{Range, RangeInclusive};
use std::time::{Duration, Instant};

/// The size of the largest keyboard in keys. The last row has wider ones.
pub const COLUMNS: usize = 11;
pub const ROWS: usize = 5;

const DIGITS: &str = "1234567890";
/// The three rows below the digits. Each layer has as many letters as there are columns.
/// Together they have all that a Wi-Fi password can have, which is all of printable ASCII.
const SMALL: [&str; 3] = ["qwertyuiop-", "asdfghjkl@_", "zxcvbnm.!#$"];
const LARGE: [&str; 3] = ["QWERTYUIOP-", "ASDFGHJKL@_", "ZXCVBNM.!#$"];
/// The first ten are below the digits that they share a key with on other keyboards.
const SIGNS: [&str; 3] = ["!@#$%^&*()-", "[]{}<>/\\|+_", ".,:;?'\"=~` "];

/// The focus begins in the middle of the letters, on this key.
const FIRST: usize = 2 * COLUMNS + 5;
/// How long a letter of a password can be read after it was written.
const READABLE: Duration = Duration::from_millis(1500);
/// How long a held button on the TV stays in a row.
const ROW: Duration = Duration::from_millis(250);

/// What a text is, so which keys it needs and who may read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Text {
    Name,
    /// Shows dots, and the last letter for a moment. A key shows all of it.
    Password,
    /// Only digits. A person who chooses one can look at it like at a password.
    NewPin,
    /// Whoever sits beside the person who types it must not read it.
    Pin,
}

/// What is on a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Letter(char),
    /// Takes the letter before the cursor away.
    Delete,
    /// Start a replacement address without sending a run of backspaces.
    Clear,
    Shift,
    Signs,
    /// Makes a password readable, and hides it again.
    Show,
    Done,
}

/// Which letters are on the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Small,
    /// For one letter.
    Large,
    /// Large ones until Shift ends it.
    Capitals,
    /// For one sign.
    Signs,
}

/// A key with its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    pub row: usize,
    pub columns: Range<usize>,
    pub cap: Cap,
}

/// What OK counts for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// The title. OK leaves there.
    Title,
    /// The text. Left and Right move the cursor in it, and OK goes back to the keys.
    Text,
    /// A key, in the order of `keys`.
    Key(usize),
}

/// How it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    Done(String),
    Left,
}

#[derive(Clone, PartialEq)]
pub struct Keyboard {
    title: String,
    /// How many letters the text needs, and how many it can have.
    length: RangeInclusive<usize>,
    kind: Text,
    /// Keep the same keys throughout a visit to a prefilled address.
    address: bool,
    /// Nobody can read it at the moment.
    hidden: bool,
    // Locally typed text stays on the display even in an ordinary field.
    local: bool,
    text: Vec<char>,
    /// The number of letters before the cursor.
    cursor: usize,
    /// The letter before the cursor is new and can be read until then.
    fresh: Option<Instant>,
    layer: Layer,
    focus: Focus,
    /// Up and Down stay in this column, also over wide keys.
    column: usize,
    /// Where the held button on the TV went down, and when the focus goes on to the next
    /// row.
    hold: (Focus, Duration),
}

/// Without the text, so that no password gets into a log.
impl fmt::Debug for Keyboard {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut fields = f.debug_struct("Keyboard");
        fields.field("title", &self.title).finish_non_exhaustive()
    }
}

/// A place in a circle of `count`, some places further or back.
fn around(place: usize, way: isize, count: usize) -> usize {
    (place as isize + way).rem_euclid(count as isize) as usize
}

impl Keyboard {
    /// A keyboard for a text with so many letters. A `secret` text shows dots.
    pub fn new(title: &str, secret: bool, length: RangeInclusive<usize>) -> Self {
        let kind = if secret { Text::Password } else { Text::Name };
        Self::of(kind, title, length)
    }

    /// A keyboard for a PIN, or for a `new` one.
    pub fn pin(title: &str, new: bool) -> Self {
        let kind = if new { Text::NewPin } else { Text::Pin };
        let mut keyboard = Self::of(kind, title, lock::LENGTH);
        keyboard.go_to(FIRST % COLUMNS);
        keyboard
    }

    fn of(kind: Text, title: &str, length: RangeInclusive<usize>) -> Self {
        let mut keyboard = Self {
            title: title.into(),
            length,
            kind,
            address: false,
            hidden: kind != Text::Name,
            local: false,
            text: Vec::new(),
            cursor: 0,
            fresh: None,
            layer: Layer::Small,
            focus: Focus::Key(FIRST),
            column: FIRST % COLUMNS,
            hold: (Focus::Key(FIRST), Duration::ZERO),
        };
        keyboard.settle();
        keyboard
    }

    /// Begin with this text instead of none, to change it.
    pub fn with(mut self, text: &str) -> Self {
        self.text = text.chars().take(*self.length.end()).collect();
        self.cursor = self.text.len();
        self.settle();
        self
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn length(&self) -> &RangeInclusive<usize> {
        &self.length
    }

    pub fn is_secret(&self) -> bool {
        self.kind != Text::Name
    }

    /// Whether it takes digits only.
    pub fn is_pin(&self) -> bool {
        matches!(self.kind, Text::Pin | Text::NewPin)
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub fn layer(&self) -> Layer {
        self.layer
    }

    /// All letters, whether they can be read or not.
    pub fn text(&self) -> &[char] {
        &self.text
    }

    /// The number of letters before the cursor.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The letters that can be read now. `readable_until` says when that changes.
    pub fn readable(&self, now: Instant) -> Range<usize> {
        match self.readable_until() {
            _ if !self.hidden => 0..self.text.len(),
            Some(until) if now < until => self.cursor - 1..self.cursor,
            _ => 0..0,
        }
    }

    /// When the new letter of a hidden text becomes a dot.
    pub fn readable_until(&self) -> Option<Instant> {
        self.fresh.filter(|_| self.hidden && self.kind != Text::Pin)
    }

    /// Whether the text can be done as it is.
    pub fn is_enough(&self) -> bool {
        self.length.contains(&self.text.len())
    }

    pub fn focus(&self) -> Focus {
        self.focus
    }

    /// The number of rows that this keyboard has.
    pub fn rows(&self) -> usize {
        if self.is_pin() { 2 } else { ROWS }
    }

    /// All keys, in the order in which the buttons on the TV go through them.
    pub fn keys(&self) -> Vec<Spot> {
        let letters = match self.layer {
            Layer::Small => SMALL,
            Layer::Large | Layer::Capitals => LARGE,
            Layer::Signs => SIGNS,
        };
        let digits = DIGITS.chars().map(Cap::Letter).chain([Cap::Delete]);
        let letters = letters.iter().filter(|_| !self.is_pin());
        let letters = letters.flat_map(|row| row.chars()).map(Cap::Letter);
        // A reviewed address has no Show key. Put Clear in the same
        // space next to Done. All rows still have eleven columns.
        let [shift, signs, space, show, done] = match self.kind {
            Text::Name if self.address => [2, 2, 2, 2, 3],
            Text::Name => [2, 2, 4, 0, 3],
            Text::Password => [2, 2, 2, 2, 3],
            Text::NewPin => [0, 0, 0, 5, 6],
            Text::Pin => [0, 0, 0, 0, 11],
        };
        let wide = [
            (Cap::Shift, shift),
            (Cap::Signs, signs),
            (Cap::Letter(' '), space),
            (if self.address { Cap::Clear } else { Cap::Show }, show),
            (Cap::Done, done),
        ];
        let mut place = 0;
        let keys = digits.chain(letters).map(|cap| (cap, 1)).chain(wide);
        keys.filter(|(_, width)| *width > 0)
            .map(|(cap, width)| {
                let (row, start) = (place / COLUMNS, place % COLUMNS);
                place += width;
                let columns = start..start + width;
                Spot { row, columns, cap }
            })
            .collect()
    }

    /// A key of the TV went down, or it is `held` for this long already. The buttons on
    /// the TV that move the focus come as they are, and the third one as `Ok`.
    pub fn press(&mut self, key: Key, held: Option<Duration>, now: Instant) -> Option<Typed> {
        match key {
            Key::Up => self.step(-1),
            Key::Down => self.step(1),
            Key::Left => self.go_aside(-1),
            Key::Right => self.go_aside(1),
            Key::Button(Button::Louder) => self.go_along(-1, held),
            Key::Button(Button::Quieter) => self.go_along(1, held),
            Key::Ok | Key::Button(Button::Input) => return self.choose(now),
            // A held key takes all of the text away, but then it stays here.
            Key::Back if self.text.is_empty() => return held.is_none().then_some(Typed::Left),
            Key::Back => self.delete(),
            Key::Exit => return Some(Typed::Left),
            Key::Menu if self.is_pin() => {}
            Key::Menu => {
                self.layer = match self.layer {
                    Layer::Small => Layer::Large,
                    Layer::Large | Layer::Capitals => Layer::Signs,
                    Layer::Signs => Layer::Small,
                }
            }
            Key::Digit(digit) => {
                self.write((b'0' + digit).into(), now);
                if self.is_pin() {
                    // Somebody with digits on the remote control needs only OK after them.
                    self.go_to(self.keys().len() - 1);
                }
            }
            _ => {}
        }
        None
    }

    pub(crate) fn local(&self) -> bool {
        self.local
    }

    /// Entry from a physical keyboard. Let the usual OK path accept or
    /// cancel so the owner still checks a visible prompt before submission.
    pub(crate) fn edit(&mut self, action: crate::hid::Event, now: Instant) -> bool {
        use crate::controller::Press;
        use crate::hid::Event;
        match action {
            Event::Text(c) if !c.is_control() => self.write(c, now),
            Event::Boundary { end } => {
                if !self.text.is_empty() {
                    self.focus = Focus::Text;
                    self.cursor = if end { self.text.len() } else { 0 };
                    self.fresh = None;
                }
                return false;
            }
            Event::Backspace => self.delete(),
            Event::Delete => {
                if self.cursor < self.text.len() {
                    self.cursor += 1;
                    self.delete();
                }
            }
            Event::Key(Key::Back, Press::Down) => {
                self.focus = Focus::Title;
                return true;
            }
            Event::Key(Key::Ok, Press::Down) => {
                self.focus_done();
                return true;
            }
            Event::Key(key @ (Key::Left | Key::Right), Press::Down | Press::Held)
                if !self.text.is_empty() =>
            {
                self.focus = Focus::Text;
                self.go_aside(if key == Key::Left { -1 } else { 1 });
                return false;
            }
            _ => return false,
        }
        self.local = true;
        self.focus_done();
        false
    }

    /// Take text that somebody types elsewhere, such as on a phone. A backspace takes the
    /// letter before it away. The focus goes to Done, because that is what comes next.
    pub fn take(&mut self, text: &str, now: Instant) {
        for letter in text.chars() {
            match letter {
                '\u{8}' => self.delete(),
                letter if !letter.is_control() => self.write(letter, now),
                _ => {}
            }
        }
        self.focus_done();
    }

    /// Accepting a suggestion, correcting one character and replacing
    /// the entire address should all be within reach when it opens.
    pub(crate) fn review_address(&mut self) {
        if !self.is_secret() && !self.text.is_empty() && self.is_enough() {
            self.address = true;
            self.focus_done();
        }
    }

    pub(crate) fn reviews_address(&self) -> bool {
        self.address
    }

    fn focus_done(&mut self) {
        self.go_to(self.keys().len() - 1);
    }

    /// Write a letter at the cursor if the text can have one more.
    pub fn write(&mut self, letter: char, now: Instant) {
        let fits = !self.is_pin() || letter.is_ascii_digit();
        if fits && self.text.len() < *self.length.end() {
            self.text.insert(self.cursor, letter);
            self.cursor += 1;
            self.fresh = Some(now + READABLE);
            self.settle();
        }
    }

    fn delete(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.text.remove(self.cursor);
            self.fresh = None;
            if self.focus == Focus::Text && self.text.is_empty() {
                self.go_to_row(0);
            }
            self.settle();
        }
    }

    /// Bring the letters that the text most likely goes on with.
    fn settle(&mut self) {
        let begins = self.cursor == 0 || self.text[self.cursor - 1] == ' ';
        self.layer = match self.layer {
            Layer::Capitals => Layer::Capitals,
            _ if begins && self.kind == Text::Name => Layer::Large,
            _ => Layer::Small,
        };
    }

    fn choose(&mut self, now: Instant) -> Option<Typed> {
        let key = match self.focus {
            Focus::Title => return Some(Typed::Left),
            Focus::Text => {
                self.go_to_row(0);
                return None;
            }
            Focus::Key(key) => key,
        };
        match self.keys()[key].cap {
            Cap::Letter(letter) => self.write(letter, now),
            Cap::Delete => self.delete(),
            Cap::Clear => {
                self.text.clear();
                self.cursor = 0;
                self.fresh = None;
                self.settle();
                self.go_to(FIRST);
            }
            Cap::Shift => {
                self.layer = match self.layer {
                    Layer::Small | Layer::Signs => Layer::Large,
                    Layer::Large => Layer::Capitals,
                    Layer::Capitals => Layer::Small,
                }
            }
            Cap::Signs if self.layer == Layer::Signs => self.layer = Layer::Small,
            Cap::Signs => self.layer = Layer::Signs,
            Cap::Show => self.hidden = !self.hidden,
            Cap::Done if self.is_enough() => {
                return Some(Typed::Done(self.text.iter().collect()));
            }
            Cap::Done => {}
        }
        None
    }

    /// Go up or down. Above the digits are the text, if there is one, and the title.
    fn step(&mut self, way: isize) {
        let (is_up, has_text) = (way < 0, !self.text.is_empty());
        match self.focus {
            Focus::Title if is_up => self.go_to_row(self.rows() - 1),
            Focus::Title if has_text => self.focus = Focus::Text,
            Focus::Text if is_up => self.focus = Focus::Title,
            Focus::Title | Focus::Text => self.go_to_row(0),
            Focus::Key(key) => match self.keys()[key].row {
                0 if is_up && has_text => self.focus = Focus::Text,
                0 if is_up => self.focus = Focus::Title,
                row => self.go_to_row(around(row, way, self.rows())),
            },
        }
    }

    /// Go left or right, and around at the end of the row.
    fn go_aside(&mut self, way: isize) {
        match self.focus {
            Focus::Title => {}
            Focus::Text => {
                let place = self.cursor.saturating_add_signed(way);
                self.cursor = place.min(self.text.len());
                // Another letter is before the cursor now.
                self.fresh = None;
            }
            Focus::Key(key) => {
                let keys = self.keys();
                let is_beside = |other: &&Spot| other.row == keys[key].row;
                let first = keys.iter().take_while(|other| !is_beside(other)).count();
                let count = keys.iter().filter(is_beside).count();
                self.go_to(first + around(key - first, way, count));
            }
        }
    }

    /// Go to the next key or back, over the ends of the rows. The title is between the
    /// last key and the first one. While the button is held, go by whole rows instead,
    /// from where it went down.
    fn go_along(&mut self, way: isize, held: Option<Duration>) {
        if self.focus == Focus::Text {
            self.go_to_row(0);
        }
        let (began, due) = self.hold;
        match held {
            None => {
                self.hold = (self.focus, Duration::ZERO);
                let count = self.keys().len();
                let place = match self.focus {
                    Focus::Key(key) => key,
                    _ => count,
                };
                match around(place, way, count + 1) {
                    key if key < count => self.go_to(key),
                    _ => self.focus = Focus::Title,
                }
            }
            Some(held) if held >= due => {
                if due.is_zero() {
                    self.focus = began;
                    if let Focus::Key(key) = began {
                        self.go_to(key);
                    }
                }
                self.hold.1 = held + ROW;
                let row = match self.focus {
                    Focus::Key(key) => self.keys()[key].row,
                    _ => self.rows(),
                };
                match around(row, way, self.rows() + 1) {
                    row if row == self.rows() => self.focus = Focus::Title,
                    row => self.go_to_row(row),
                }
            }
            Some(_) => {}
        }
    }

    fn go_to(&mut self, key: usize) {
        let columns = &self.keys()[key].columns;
        self.column = (columns.start + columns.end - 1) / 2;
        self.focus = Focus::Key(key);
    }

    /// Go to a row in the same column.
    fn go_to_row(&mut self, row: usize) {
        let is_there = |key: &Spot| key.row == row && key.columns.contains(&self.column);
        if let Some(key) = self.keys().iter().position(is_there) {
            self.focus = Focus::Key(key);
        }
    }
}

#[cfg(test)]
mod tests;
