// SPDX-License-Identifier: GPL-2.0-or-later
//! A person types on the keyboard: with a remote control, and with the buttons on the TV.
use super::*;

const LOUDER: Key = Key::Button(Button::Louder);
const QUIETER: Key = Key::Button(Button::Quieter);
/// One key that leads to the right row, and one that leads to the right key in it.
type Way = [Key; 2];
const ARROWS: [Way; 4] = [
    [Key::Up, Key::Left],
    [Key::Up, Key::Right],
    [Key::Down, Key::Left],
    [Key::Down, Key::Right],
];
const BUTTONS: [Way; 2] = [[LOUDER; 2], [QUIETER; 2]];

fn password() -> Keyboard {
    Keyboard::new("Password", true, 8..=63)
}

fn name() -> Keyboard {
    Keyboard::new("Name", false, 1..=24)
}

impl Keyboard {
    /// Press a key for a moment. It must not end the keyboard.
    fn tap(&mut self, key: Key) -> &mut Self {
        assert_eq!(self.press(key, None, Instant::now()), None, "{key:?}");
        self
    }

    fn written(&self) -> String {
        self.text.iter().collect()
    }

    fn spot(&self) -> Option<Spot> {
        match self.focus {
            Focus::Key(key) => self.keys().get(key).cloned(),
            _ => None,
        }
    }

    fn has(&self, cap: Cap) -> bool {
        self.keys().iter().any(|key| key.cap == cap)
    }
}

/// Somebody who sees the shortest way.
struct Person<'a> {
    keyboard: Keyboard,
    ways: &'a [Way],
    /// Whether there is a button that can be held to go by rows.
    holds: bool,
    presses: usize,
}

impl<'a> Person<'a> {
    fn new(keyboard: Keyboard, ways: &'a [Way]) -> Self {
        Self {
            keyboard,
            ways,
            holds: false,
            presses: 0,
        }
    }

    /// Go from here to a key, one press after the other.
    fn go(from: &Keyboard, cap: Cap, [to_row, along]: Way) -> (usize, Keyboard) {
        let (mut keyboard, mut presses) = (from.clone(), 0);
        let keys = keyboard.keys();
        let there = keys.iter().find(|key| key.cap == cap).unwrap();
        while keyboard.spot().as_ref() != Some(there) {
            let is_row = keyboard.spot().is_some_and(|key| key.row == there.row);
            keyboard.tap(if is_row { along } else { to_row });
            presses += 1;
            assert!(presses < 100, "no way to {cap:?}");
        }
        (presses, keyboard)
    }

    fn choose(&mut self, cap: Cap) -> Option<Typed> {
        let mut starts = vec![(0, self.keyboard.clone())];
        for button in [LOUDER, QUIETER].into_iter().filter(|_| self.holds) {
            let mut held = self.keyboard.clone();
            held.tap(button);
            for repeat in 0..12 {
                let time = Duration::from_millis(400 + 90 * repeat);
                held.press(button, Some(time), Instant::now());
                starts.push((1, held.clone()));
            }
        }
        let ends = starts.iter().flat_map(|(presses, start)| {
            let end = |way| Self::go(start, cap, way);
            let ends = self.ways.iter().copied().map(end);
            ends.map(move |(more, end)| (presses + more, end))
        });
        let (presses, end) = ends.min_by_key(|(presses, _)| *presses).unwrap();
        self.presses += presses + 1;
        self.keyboard = end;
        self.keyboard.press(Key::Ok, None, Instant::now())
    }

    fn write(&mut self, text: &str) {
        for letter in text.chars().map(Cap::Letter) {
            let has_menu = self.ways[0] != BUTTONS[0];
            while has_menu && !self.keyboard.has(letter) {
                self.keyboard.tap(Key::Menu);
                self.presses += 1;
            }
            for switch in [Cap::Shift, Cap::Signs] {
                if !self.keyboard.has(letter) {
                    self.choose(switch);
                }
            }
            assert_eq!(self.choose(letter), None);
        }
    }
}

#[test]
fn every_letter_can_be_written_in_any_direction() {
    let all: String = (' '..='~').collect();
    for way in ARROWS.into_iter().chain(BUTTONS) {
        for secret in [true, false] {
            let ways = [way];
            let mut person = Person::new(Keyboard::new("", secret, 1..=95), &ways);
            person.write(&all);
            let done = person.choose(Cap::Done);
            assert_eq!(done, Some(Typed::Done(all.clone())), "{way:?}");
        }
    }
}

#[test]
fn a_password_of_sixteen_letters_needs_few_presses() {
    let count = |text: &str, ways: &[Way], holds: bool| {
        let mut person = Person::new(password(), ways);
        person.holds = holds;
        person.write(text);
        assert!(person.choose(Cap::Done).is_some());
        person.presses
    };
    // With arrows, with buttons that are held for the long ways, and with buttons that are
    // only pressed.
    for (text, most) in [
        ("brave1234tiger56", [60, 54, 166]),
        ("Summer2024!House", [80, 79, 214]),
        ("Kq7zW3nB9xTf2LpR", [98, 101, 368]),
    ] {
        let arrows = count(text, &ARROWS, false);
        let counts = [
            arrows,
            count(text, &BUTTONS, true),
            count(text, &BUTTONS, false),
        ];
        let is_few = counts.iter().zip(&most).all(|(count, most)| count <= most);
        assert!(is_few, "{text}: {counts:?} instead of {most:?}");
    }
}

#[test]
fn the_focus_goes_around_at_every_edge() {
    let mut keyboard = password();
    let start = keyboard.focus();
    for (key, count) in [
        (Key::Left, COLUMNS),
        (Key::Right, COLUMNS),
        // The title is on these ways, too.
        (Key::Up, ROWS + 1),
        (Key::Down, ROWS),
        (LOUDER, 4 * COLUMNS + 6),
        (QUIETER, 4 * COLUMNS + 6),
    ] {
        for i in 0..count {
            assert_eq!(keyboard.focus() == start, i == 0, "{key:?} {i}");
            keyboard.tap(key);
        }
        assert_eq!(keyboard.focus(), start, "{key:?}");
    }
}

#[test]
fn up_and_down_stay_in_their_column_over_wide_keys() {
    let mut keyboard = password();
    keyboard.tap(Key::Right).tap(Key::Right);
    assert_eq!(keyboard.spot().unwrap().cap, Cap::Letter('k'));
    keyboard.tap(Key::Down).tap(Key::Down);
    assert_eq!(keyboard.spot().unwrap().cap, Cap::Show);
    keyboard.tap(Key::Down);
    assert_eq!(keyboard.spot().unwrap().cap, Cap::Letter('8'));
    // After a wide key is chosen, its middle counts. The title is on the way up.
    keyboard.tap(Key::Up).tap(Key::Up);
    keyboard.tap(Key::Right).tap(Key::Up);
    assert_eq!(keyboard.spot().unwrap().cap, Cap::Letter('#'));
}

#[test]
fn a_held_button_goes_by_rows_from_where_it_went_down() {
    let mut keyboard = password();
    let cap = |keyboard: &Keyboard| keyboard.spot().map(|spot| spot.cap);
    keyboard.tap(QUIETER);
    assert_eq!(cap(&keyboard), Some(Cap::Letter('j')));
    let mut caps = Vec::new();
    for repeat in 0..13 {
        let held = Duration::from_millis(400 + 90 * repeat);
        keyboard.press(QUIETER, Some(held), Instant::now());
        caps.push(cap(&keyboard));
    }
    caps.dedup();
    let [n, space, six, y] = ['n', ' ', '6', 'y'].map(|letter| Some(Cap::Letter(letter)));
    // The title is between the last row and the first one.
    assert_eq!(caps, [n, space, None, six, y]);
    // The next press begins anew.
    keyboard.tap(LOUDER);
    assert_eq!(cap(&keyboard), Some(Cap::Letter('t')));
    let held = Some(Duration::from_millis(400));
    keyboard.press(LOUDER, held, Instant::now());
    assert_eq!(cap(&keyboard), six);
    // From the title, a held button goes into the rows on both sides.
    for (button, first, last) in [
        (QUIETER, Cap::Letter('1'), Cap::Letter('1')),
        (LOUDER, Cap::Done, Cap::Done),
    ] {
        keyboard.focus = Focus::Title;
        keyboard.tap(button);
        assert_eq!(cap(&keyboard), Some(first));
        keyboard.press(button, held, Instant::now());
        assert_eq!(cap(&keyboard), Some(last));
    }
}

#[test]
fn large_letters_and_signs_count_for_one_letter() {
    let mut person = Person::new(password(), &ARROWS);
    person.choose(Cap::Shift);
    assert_eq!(person.keyboard.layer(), Layer::Large);
    person.write("A");
    assert_eq!(person.keyboard.layer(), Layer::Small);
    person.choose(Cap::Signs);
    person.write("%");
    assert_eq!(person.keyboard.layer(), Layer::Small);
    // Shift again makes them stay.
    person.choose(Cap::Shift);
    person.choose(Cap::Shift);
    person.write("BC1D");
    assert_eq!(person.keyboard.layer(), Layer::Capitals);
    person.choose(Cap::Shift);
    person.write("e");
    // The key for the signs leads back.
    person.choose(Cap::Signs);
    person.choose(Cap::Signs);
    assert_eq!(person.keyboard.layer(), Layer::Small);
    assert_eq!(person.keyboard.written(), "A%BC1De");
}

#[test]
fn menu_goes_through_the_layers_and_leaves_the_focus_alone() {
    let mut keyboard = password();
    let start = keyboard.focus();
    for layer in [Layer::Large, Layer::Signs, Layer::Small] {
        keyboard.tap(Key::Menu);
        assert_eq!((keyboard.layer(), keyboard.focus()), (layer, start));
    }
}

#[test]
fn the_words_of_a_name_begin_large_but_not_those_of_a_password() {
    let mut keyboard = name();
    let write = |keyboard: &mut Keyboard, text: &str| {
        text.chars().for_each(|c| keyboard.write(c, Instant::now()));
        keyboard.layer()
    };
    assert_eq!(keyboard.layer(), Layer::Large);
    assert_eq!(write(&mut keyboard, "Xbox"), Layer::Small);
    assert_eq!(write(&mut keyboard, " "), Layer::Large);
    keyboard.tap(Key::Back);
    assert_eq!(keyboard.layer(), Layer::Small);
    let mut keyboard = password();
    assert_eq!(keyboard.layer(), Layer::Small);
    assert_eq!(write(&mut keyboard, "a "), Layer::Small);
}

#[test]
fn back_deletes_and_leaves_only_without_a_text() {
    let now = Instant::now();
    let mut keyboard = name().with("TV");
    let held = Some(Duration::from_secs(1));
    for text in ["T", "", ""] {
        assert_eq!(keyboard.press(Key::Back, held, now), None);
        assert_eq!(keyboard.written(), text);
    }
    assert_eq!(keyboard.press(Key::Back, None, now), Some(Typed::Left));
    // The key on the screen only deletes, also with one press too many.
    let mut person = Person::new(name().with("T"), &ARROWS);
    assert_eq!(person.choose(Cap::Delete), None);
    assert_eq!(person.keyboard.written(), "");
    assert_eq!(person.choose(Cap::Delete), None);
    let exit = name().with("TV").press(Key::Exit, None, now);
    assert_eq!(exit, Some(Typed::Left));
}

#[test]
fn the_title_is_the_way_back() {
    let now = Instant::now();
    let on_digits = |text: &str| {
        let mut keyboard = name().with(text);
        keyboard.tap(Key::Up).tap(Key::Up);
        assert_eq!(keyboard.spot().unwrap().cap, Cap::Letter('6'));
        keyboard
    };
    // Up leads there, over the text if there is one.
    for (text, ups) in [("", 1), ("TV", 2)] {
        let mut keyboard = on_digits(text);
        for _ in 0..ups {
            assert_ne!(keyboard.focus(), Focus::Title);
            keyboard.tap(Key::Up);
        }
        assert_eq!(keyboard.focus(), Focus::Title);
        // Left and Right have nothing to do there.
        assert_eq!(
            keyboard.tap(Key::Left).tap(Key::Right).focus(),
            Focus::Title
        );
        let mut below = keyboard.clone();
        for _ in 0..ups {
            below.tap(Key::Down);
        }
        assert!(below == on_digits(text));
        assert_eq!(keyboard.press(Key::Ok, None, now), Some(Typed::Left));
    }
    // It is the neighbor of the first and of the last key.
    let mut person = Person::new(name().with("TV"), &BUTTONS);
    for (cap, to_title, beyond) in [
        (Cap::Letter('1'), LOUDER, Cap::Done),
        (Cap::Done, QUIETER, Cap::Letter('1')),
    ] {
        person.keyboard = Person::go(&person.keyboard, cap, [to_title; 2]).1;
        assert_eq!(person.keyboard.tap(to_title).focus(), Focus::Title);
        let mut keyboard = person.keyboard.clone();
        let input = Key::Button(Button::Input);
        assert_eq!(keyboard.press(input, None, now), Some(Typed::Left));
        assert_eq!(person.keyboard.tap(to_title).spot().unwrap().cap, beyond);
    }
}

#[test]
fn text_from_a_phone_is_ready_to_be_done() {
    let now = Instant::now();
    let mut keyboard = name().with("TV");
    keyboard.focus = Focus::Text;
    keyboard.tap(Key::Left);
    keyboard.take("\u{8}Küche \n", now);
    assert_eq!(keyboard.written(), "Küche V");
    assert_eq!(
        keyboard.press(Key::Ok, None, now),
        Some(Typed::Done("Küche V".into()))
    );
    // More than a text can have is left out.
    keyboard.take("and all the other rooms", now);
    assert_eq!(keyboard.written().chars().count(), 24);
}

#[test]
fn a_text_has_as_many_letters_as_it_may() {
    let mut keyboard = Keyboard::new("", true, 3..=5);
    let mut done = Vec::new();
    for digit in 1..=7 {
        keyboard.tap(Key::Digit(digit));
        let mut person = Person::new(keyboard.clone(), &ARROWS);
        done.push(person.choose(Cap::Done));
    }
    let text = |text: &str| Some(Typed::Done(text.into()));
    let full = text("12345");
    let expected = [
        None,
        None,
        text("123"),
        text("1234"),
        full.clone(),
        full.clone(),
        full,
    ];
    assert_eq!(done, expected);
    assert_eq!(
        Keyboard::new("", false, 1..=3).with("Küche").written(),
        "Küc"
    );
}

#[test]
fn only_the_new_letter_of_a_password_can_be_read() {
    let now = Instant::now();
    let mut keyboard = password();
    assert_eq!(keyboard.readable(now), 0..0);
    keyboard.write('a', now);
    keyboard.write('b', now);
    let until = keyboard.readable_until().unwrap();
    assert_eq!(keyboard.readable(now), 1..2);
    assert_eq!(keyboard.readable(until), 0..0);
    // Neither do the cursor and Back make another one readable.
    for key in [Key::Left, Key::Back] {
        let mut keyboard = keyboard.clone();
        keyboard.focus = Focus::Text;
        assert_eq!(keyboard.tap(key).readable(now), 0..0);
    }
    let mut person = Person::new(keyboard, &ARROWS);
    person.choose(Cap::Show);
    assert_eq!(person.keyboard.readable(until), 0..2);
    assert_eq!(person.keyboard.readable_until(), None);
    person.choose(Cap::Show);
    assert_eq!(person.keyboard.readable(until), 0..0);
    assert!(!format!("{:?}", person.keyboard).contains("ab"));
    // Everybody can read a name.
    assert_eq!(name().with("TV").readable(until), 0..2);
}

#[test]
fn a_pin_has_only_digits_and_nobody_reads_it() {
    let now = Instant::now();
    for new in [false, true] {
        let mut keyboard = Keyboard::pin("PIN", new);
        let caps: Vec<Cap> = keyboard.keys().iter().map(|key| key.cap).collect();
        assert_eq!(caps.contains(&Cap::Show), new);
        assert!(!caps.contains(&Cap::Letter('a')) && !caps.contains(&Cap::Shift));
        for row in 0..keyboard.rows() {
            let keys = keyboard.keys().into_iter().filter(|key| key.row == row);
            assert_eq!(keys.map(|key| key.columns.len()).sum::<usize>(), COLUMNS);
        }
        // From a phone, and with the digits of a remote control.
        keyboard.take("4a 7", now);
        keyboard.tap(Key::Menu).tap(Key::Digit(1));
        assert_eq!(keyboard.readable(now), if new { 2..3 } else { 0..0 });
        assert_eq!(keyboard.press(Key::Ok, None, now), None, "it is too short");
        keyboard.tap(Key::Digit(1));
        assert!(keyboard.is_secret());
        let typed = keyboard.press(Key::Ok, None, now);
        assert_eq!(typed, Some(Typed::Done("4711".into())));
    }
    // The arrows and the three buttons on the TV are enough as well.
    for way in [&ARROWS[..], &BUTTONS[..]] {
        let mut person = Person::new(Keyboard::pin("PIN", false), way);
        person.write("0592");
        assert_eq!(person.choose(Cap::Done), Some(Typed::Done("0592".into())));
    }
}

#[test]
fn a_mistake_in_the_middle_can_be_corrected() {
    let mut keyboard = name();
    // Without a text there is no way into it.
    for _ in 0..3 {
        keyboard.tap(Key::Up);
    }
    assert_eq!(keyboard.focus(), Focus::Title);
    let mut keyboard = name().with("Livung Room");
    for _ in 0..3 {
        keyboard.tap(Key::Up);
    }
    assert_eq!(keyboard.focus(), Focus::Text);
    for _ in 0..7 {
        keyboard.tap(Key::Left);
    }
    keyboard.tap(Key::Back);
    let mut person = Person::new(keyboard, &ARROWS);
    person.write("i");
    assert_eq!(person.keyboard.written(), "Living Room");
    assert_eq!(person.keyboard.cursor(), 4);
    // The cursor does not go beyond the text.
    let mut keyboard = name().with("TV");
    keyboard.focus = Focus::Text;
    for (key, cursor) in [
        (Key::Right, 2),
        (Key::Left, 1),
        (Key::Left, 0),
        (Key::Left, 0),
    ] {
        assert_eq!(keyboard.tap(key).cursor(), cursor);
    }
    // There is nothing before it now, but there still is a text.
    assert_eq!(keyboard.tap(Key::Back).written(), "TV");
    // OK, Down and the buttons on the TV lead back to the keys.
    for (key, letter) in [(Key::Ok, '6'), (Key::Down, '6'), (LOUDER, '5')] {
        (keyboard.focus, keyboard.column) = (Focus::Text, 5);
        let there = Cap::Letter(letter);
        assert_eq!(keyboard.tap(key).spot().unwrap().cap, there, "{key:?}");
    }
}

#[test]
fn clear_is_only_for_a_prefilled_address_and_changes_no_other_keyboards() {
    for mut other in [
        name(),
        password().with("a password"),
        Keyboard::pin("Code", false).with("1234"),
        Keyboard::pin("PIN", true).with("1234"),
    ] {
        let original = other.clone();
        other.review_address();
        assert_eq!(other, original);
        assert!(!other.has(Cap::Clear));
    }
    let mut address = name().with("cinema.invalid:8096");
    assert!(!address.has(Cap::Clear));
    address.review_address();
    assert!(address.reviews_address());
    assert_eq!(address.spot().unwrap().cap, Cap::Done);
    assert!(!address.has(Cap::Show));
    address.tap(Key::Left);
    assert_eq!(address.spot().unwrap().cap, Cap::Clear);
    address.tap(Key::Ok);
    assert_eq!(address.written(), "");
    assert_eq!(address.cursor(), 0);
    assert!(address.has(Cap::Clear));
    assert!(!address.is_enough());
    address.take("films.invalid", Instant::now());
    assert_eq!(address.spot().unwrap().cap, Cap::Done);
    assert_eq!(
        address.press(Key::Ok, None, Instant::now()),
        Some(Typed::Done("films.invalid".into()))
    );
}
