// SPDX-License-Identifier: GPL-2.0-or-later
//! The rules that all elements together keep: where they are, how long they move, and
//! that drawing a part of them gives the same picture as drawing everything.
use super::part::Element;
use super::*;
use crate::area::Area;
use crate::signal::{Hdr, Purpose};
use crate::text::{BODY, NAME, SMALL};
use std::time::Duration;

mod boards;
mod films;
mod hub;
mod languages;
mod pages;
mod posters;
#[cfg(feature = "menu-gpu")]
mod slide;
mod songs;
mod web_apps;
mod whole;

/// What a TV may cut off at its edges: a twentieth.
const SAFE: Area = Area::new(90, 54, 1740, 972);
const LONG: &str = "This sentence is much longer than anything that a person wants to read on a \
    TV, but it still has to stay in its place, however many words are in it, and even if they \
    go on and on.";

fn socket(number: u8, name: Option<&str>, state: State) -> Socket {
    Socket {
        input: Input::hdmi(number).unwrap(),
        name: name.map(Into::into),
        state,
        purpose: None,
    }
}

fn picture(width: u16, height: u16, rate: u16) -> State {
    State::Picture(Signal {
        width,
        height,
        interlaced: false,
        rate,
        hdr: None,
    })
}

/// The five inputs with the focus on one of them, or on the menu with a 6.
fn choice(name: Option<&str>, chosen: u8, focus: u8) -> Scene {
    let wide = picture(3840, 1600, 144);
    let states = [
        picture(1920, 1080, 60),
        State::Asleep,
        State::Empty,
        State::Connected,
        wide,
    ];
    Scene {
        choice: Some(Choice {
            sockets: (0..5)
                .map(|i| socket(i as u8 + 1, name, states[i]))
                .collect(),
            chosen: Input::hdmi(chosen).unwrap(),
            focus: Input::hdmi(focus).map_or(crate::input::Card::Menu, crate::input::Card::Socket),
            hub: None,
            has_cast: false,
        }),
        ..Scene::default()
    }
}

fn volume(level: u8, muted: bool) -> Scene {
    Scene {
        volume: Some(Volume { level, muted }),
        ..Scene::default()
    }
}

fn label(socket: Socket) -> Scene {
    Scene {
        label: Some(socket),
        ..Scene::default()
    }
}

fn notice(sentence: &str) -> Scene {
    Scene {
        notice: Some(sentence.into()),
        ..Scene::default()
    }
}

fn trouble(state: State) -> Scene {
    Scene {
        trouble: Some(socket(5, Some(LONG), state)),
        ..Scene::default()
    }
}

fn welcome() -> Scene {
    Scene {
        welcome: true,
        ..Scene::default()
    }
}

fn pin(number: &str) -> Scene {
    Scene {
        pin: Some(number.into()),
        ..Scene::default()
    }
}

/// Every element with as much in it as there can be. The choice is there twice, with the
/// focus at both ends.
fn full() -> [Scene; 8] {
    [
        welcome(),
        trouble(picture(3840, 1600, 144)),
        label(socket(5, Some(LONG), picture(3840, 1600, 144))),
        notice(LONG),
        volume(100, false),
        choice(Some(LONG), 1, 1),
        choice(Some(LONG), 1, 6),
        pin("8888"),
    ]
}

/// A view with its canvas, as the main loop has it.
struct Tv {
    view: View,
    canvas: Canvas,
    keyboard: Option<Keyboard>,
    now: Instant,
}

impl Tv {
    fn new() -> Self {
        Self {
            view: View::new(),
            canvas: Canvas::new(),
            keyboard: None,
            now: Instant::now(),
        }
    }

    fn draw(&mut self, scene: &Scene) -> Option<Instant> {
        let keyboard = self.keyboard.as_ref();
        self.view
            .draw_with(&mut self.canvas, scene, keyboard, self.now)
    }

    /// Draw until nothing moves, or only the slow words do. Returns how long it took.
    fn rest(&mut self, scene: &Scene) -> Duration {
        let start = self.now;
        while let Some(next) = self.draw(scene) {
            if next > self.now + PICTURE {
                break;
            }
            self.now += PICTURE;
            assert!(self.now - start < Duration::from_secs(1), "it never rests");
        }
        self.now - start
    }

    /// How many pixels get another value until nothing moves, one after another.
    fn written(&mut self, scene: &Scene) -> usize {
        let mut before = self.canvas.pixels();
        let mut written = 0;
        for _ in 0..24 {
            self.draw(scene);
            self.now += PICTURE;
            let pixels = self.canvas.pixels();
            let pixels = pixels.iter().zip(&mut before);
            for (new, old) in pixels.filter(|(new, old)| new != old) {
                written += 1;
                *old = *new;
            }
        }
        written
    }

    /// Whether the canvas is what all elements together look like now.
    fn is_complete(&self) -> bool {
        let mut whole = Canvas::new();
        self.view.draw_elements(&mut whole);
        self.canvas.pixels() == whole.pixels()
    }

    /// What is in an area.
    fn part(&self, area: Area) -> Vec<u32> {
        let pixels = self.canvas.pixels();
        let rows = pixels.chunks(crate::WIDTH);
        let rows = rows.skip(area.y as usize).take(area.height as usize);
        let columns = area.x as usize..area.right() as usize;
        rows.flat_map(|row| row[columns.clone()].to_vec()).collect()
    }

    fn is_clear(&self) -> bool {
        self.canvas.pixels().iter().all(|pixel| *pixel == 0)
    }

    /// The area around everything that is not clear.
    fn visible(&self) -> Area {
        let pixels = self.canvas.pixels();
        let rows = pixels.chunks(crate::WIDTH).zip(0..);
        let rows = rows.filter_map(|(row, y)| {
            let first = row.iter().position(|pixel| *pixel != 0)? as i32;
            let last = row.iter().rposition(|pixel| *pixel != 0)? as i32;
            Some(Area::new(first, y, last - first + 1, 1))
        });
        rows.fold(Area::default(), Area::around)
    }

    /// What has changed since the last call.
    fn changed(&mut self) -> Area {
        let changes = self.canvas.take_changes();
        let rows = changes.each().map(|(y, columns)| {
            let width = (columns.end - columns.start) as i32;
            Area::new(columns.start as i32, y as i32, width, 1)
        });
        rows.fold(Area::default(), Area::around)
    }
}

#[test]
fn every_element_has_a_place_of_its_own() {
    let places = full().map(|scene| {
        let mut tv = Tv::new();
        tv.rest(&scene);
        let coming = tv.changed();
        // Long enough for the wandering words to come around.
        let mut resting = tv.visible();
        for _ in 0..50 {
            tv.now += Duration::from_secs(5);
            tv.view.draw(&mut tv.canvas, &scene, tv.now);
            resting = resting.around(tv.changed());
        }
        assert_eq!(resting.around(SAFE), SAFE, "{resting:?} {scene:?}");
        tv.rest(&Scene::default());
        resting.around(coming).around(tv.changed())
    });
    for (i, a) in places.iter().enumerate() {
        for (j, b) in places.iter().enumerate().skip(i + 1) {
            // Lumo's name and the words about a missing picture take turns. The choice is
            // there twice, and a notice goes below the number.
            let take_turns = [(0, 1), (5, 6), (3, 7)].contains(&(i, j));
            assert!(a.common(*b).is_empty() || take_turns, "{a:?} {b:?}");
        }
    }
}

#[test]
fn an_element_draws_only_in_its_area() {
    fn check<T: Element>(state: &T::State) {
        let now = Instant::now();
        let mut element = T::new(state, now);
        for ms in [0, 40, 400, 1000] {
            element.follow(Some(state), now + Duration::from_millis(ms));
            let mut tv = Tv::new();
            element.draw(&mut tv.canvas);
            let (area, drawn) = (element.area(), tv.changed());
            assert_eq!(area.around(drawn), area);
        }
    }
    let [_, trouble, label, notice, volume, first, last, pin] = full();
    check::<welcome::Logo>(&());
    check::<words::Trouble>(&trouble.trouble.unwrap());
    check::<words::Label>(&label.label.unwrap());
    for is_below in [false, true] {
        let sentence = notice.notice.clone().unwrap();
        check::<words::Notice>(&words::Note { sentence, is_below });
    }
    check::<pin::Pin>(&pin.pin.unwrap());
    check::<volume::Pill>(&volume.volume.unwrap());
    check::<choice::Dock>(&first.choice.unwrap());
    check::<choice::Dock>(&last.choice.unwrap());
}

#[test]
fn the_words_about_an_hdr_picture_are_never_cut() {
    let now = Instant::now();
    let note = words::Note {
        sentence: LONG.into(),
        is_below: false,
    };
    let notice = words::Notice::new(&note, now).area();
    let number = pin::Pin::new(&"88888888".into(), now).area();
    let free = notice.x.min(number.x);
    for hdr in [Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision] {
        let state = State::Picture(Signal {
            width: 1920,
            height: 1080,
            interlaced: false,
            rate: 120,
            hdr: Some(hdr),
        });
        let label = |name| {
            let socket = Socket {
                purpose: Some(Purpose::Computer),
                ..socket(1, name, state)
            };
            words::Label::new(&socket, now).area()
        };
        let words = format!("1080p 120 {}", hdr.name());
        let both = NAME.width("HDMI-1") + BODY.width(&words);
        assert!(label(None).width > both, "{words}");
        // A long name gives way instead.
        assert!(label(Some(LONG)).right() < free, "{words}");
        let card = choice::words(&socket(1, None, state));
        assert_eq!(card, "1080p 120 HDR");
        assert!(SMALL.width(&card) <= choice::ROOM);
    }
}

#[test]
fn the_label_says_what_lumo_chose_the_mode_for_if_there_is_room() {
    let width = |name, rate, purpose| {
        let socket = Socket {
            purpose,
            ..socket(1, name, picture(1920, 1080, rate))
        };
        words::Label::new(&socket, Instant::now()).area().width
    };
    for (rate, purpose, word, name) in [
        (24, Purpose::Film, " \u{b7} Film", "Blu-ray-Spieler"),
        (120, Purpose::Game, " \u{b7} Game", "PlayStation 5"),
        (60, Purpose::Computer, " \u{b7} Computer", "Büro-PC"),
        (60, Purpose::Any, "", "Nintendo Switch"),
    ] {
        for name in [None, Some(name)] {
            let more = width(name, rate, Some(purpose)) - width(name, rate, None);
            assert!((more - BODY.width(word)).abs() <= 1, "{word}: {more}");
        }
        assert_eq!(
            width(Some(LONG), rate, Some(purpose)),
            width(Some(LONG), rate, None)
        );
    }
}

#[test]
fn everything_comes_fast_and_leaves_nothing_behind() {
    for (i, scene) in full().iter().enumerate() {
        let mut tv = Tv::new();
        let came = tv.rest(scene);
        assert!(!tv.is_clear());
        // Only the name at the start may take longer.
        let longest = if i == 0 { 520 } else { 200 };
        assert!(came <= Duration::from_millis(longest), "{came:?} {scene:?}");
        let went = tv.rest(&Scene::default());
        assert!(tv.is_clear());
        // The choice of the input goes with the whole screen, see `View::next_choice`.
        let fades = if scene.choice.is_some() { 0 } else { 150 };
        assert!((fades..=200).contains(&went.as_millis()), "{went:?}");
        // Then there is nothing to do.
        tv.changed();
        assert_eq!(
            tv.view.draw(&mut tv.canvas, &Scene::default(), tv.now),
            None
        );
        assert!(tv.changed().is_empty());
    }
}

#[test]
fn a_part_drawn_again_gives_the_same_picture_as_everything_new() {
    let mut woken = choice(None, 1, 4);
    woken.choice.as_mut().unwrap().sockets[1].state = picture(1280, 720, 50);
    let scenes = [
        volume(20, false),
        volume(21, false),
        volume(93, false),
        volume(93, true),
        volume(0, false),
        choice(None, 1, 1),
        choice(None, 1, 2),
        choice(None, 1, 5),
        choice(None, 1, 6),
        choice(None, 1, 1),
        choice(None, 4, 1),
        woken,
        choice(Some("PlayStation 5"), 4, 2),
        label(socket(1, None, State::Connected)),
        label(socket(1, None, picture(1920, 1080, 60))),
        // The same picture, but now Lumo has chosen a mode for it.
        label(Socket {
            purpose: Some(Purpose::Film),
            ..socket(1, None, picture(1920, 1080, 60))
        }),
        label(socket(2, Some("Xbox"), State::Empty)),
        notice("Short."),
        notice(LONG),
        notice("Short."),
        pin("1234"),
        pin("12345678"),
        pin("77"),
    ];
    let mut tv = Tv::new();
    for scene in &scenes {
        tv.rest(scene);
        let mut new = Tv::new();
        new.rest(scene);
        assert!(tv.canvas.pixels() == new.canvas.pixels(), "{scene:?}");
    }
}

#[test]
fn nothing_covers_the_number_for_a_phone() {
    let page = Page {
        title: LONG.into(),
        ..Page::default()
    };
    let menu = Scene {
        page: Some(page),
        ..Scene::default()
    };
    let keyboard = Keyboard::new(LONG, true, 8..=63);
    let others = full().map(|scene| (scene, None));
    let others = others.into_iter().chain([(menu, Some(keyboard))]);
    for number in ["1111", "8888", "88888888"] {
        let mut alone = Tv::new();
        alone.rest(&pin(number));
        let place = alone.visible();
        assert_eq!(place.around(SAFE), SAFE);
        let expected = alone.part(place);
        for (mut scene, keyboard) in others.clone() {
            scene.pin = Some(number.into());
            let mut tv = Tv::new();
            tv.keyboard = keyboard;
            // Long enough for the wandering words to come around.
            for _ in 0..40 {
                tv.rest(&scene);
                assert!(tv.part(place) == expected, "{number} {scene:?}");
                tv.now += Duration::from_secs(5);
            }
        }
    }
}

#[test]
fn a_notice_goes_below_the_number_for_a_phone() {
    let both = Scene {
        notice: Some("The TV stays on.".into()),
        ..pin("1234")
    };
    let mut tv = Tv::new();
    for scene in [&pin("1234"), &both, &notice("Short."), &both, &notice(LONG)] {
        for _ in 0..14 {
            tv.draw(scene);
            assert!(tv.is_complete());
            tv.now += PICTURE;
        }
    }
    let two_lines = "This sentence needs two lines on the screen of the TV.";
    for (sentence, bottom) in [("The TV stays on.", 340), (two_lines, 392)] {
        let note = words::Note {
            sentence: sentence.into(),
            is_below: true,
        };
        let place = words::Notice::new(&note, tv.now).area();
        // Above the keyboard and left of the volume.
        assert_eq!(
            (place.y, place.right(), place.bottom()),
            (244, 1660, bottom)
        );
        assert!(place.x >= 836);
    }
}

#[test]
fn turning_back_halfway_ends_well() {
    let mut tv = Tv::new();
    for _ in 0..4 {
        for scene in [volume(40, false), Scene::default()] {
            for _ in 0..4 {
                tv.view.draw(&mut tv.canvas, &scene, tv.now);
                tv.now += PICTURE;
            }
        }
    }
    tv.rest(&Scene::default());
    assert!(tv.is_clear());
}

#[test]
fn a_resting_screen_is_not_drawn() {
    for scene in &full()[2..] {
        let mut tv = Tv::new();
        tv.rest(scene);
        tv.changed();
        assert_eq!(tv.view.draw(&mut tv.canvas, scene, tv.now), None);
        assert!(tv.changed().is_empty());
    }
}

#[test]
fn a_picture_without_a_change_gives_time_until_the_next_one() {
    let mut tv = Tv::new();
    tv.rest(&volume(20, false));
    tv.changed();
    let mut waits = 0;
    while let Some(next) = tv.view.draw(&mut tv.canvas, &volume(21, false), tv.now) {
        let is_same = tv.changed().is_empty();
        assert_eq!(next, if is_same { tv.now + PICTURE } else { tv.now });
        waits += u32::from(is_same);
        tv.now += PICTURE;
    }
    assert!(waits > 0, "a movement ends slowly");
}

#[test]
fn another_focus_draws_only_the_cards_on_its_way() {
    let mut tv = Tv::new();
    tv.rest(&choice(None, 1, 2));
    tv.changed();
    let took = tv.rest(&choice(None, 1, 3));
    assert!((130..=200).contains(&took.as_millis()));
    let changed = tv.changed();
    // The second and the third card with their brighter edges.
    assert_eq!(
        (changed.x, changed.right()),
        (96 + 322 - 6, 96 + 3 * 322 - 12 + 6)
    );
    // The last input and the menu.
    tv.rest(&choice(None, 1, 5));
    tv.changed();
    tv.rest(&choice(None, 1, 6));
    let changed = tv.changed();
    assert_eq!((changed.x, changed.right()), (96 + 4 * 322 - 6, 1824 + 6));
}

#[test]
fn the_focus_glides_from_one_row_to_the_other() {
    use crate::input::Card;
    let at = |focus| {
        let mut scene = choice(None, 1, 5);
        let choice = scene.choice.as_mut().unwrap();
        (choice.hub, choice.has_cast, choice.focus) = (Some(false), true, focus);
        scene
    };
    let mut tv = Tv::new();
    tv.rest(&at(Card::Hub));
    let hdmi3 = Card::Socket(Input::hdmi(3).unwrap());
    for focus in [hdmi3, Card::Hub, Card::Menu, Card::Socket(Input::CAST)] {
        let took = tv.rest(&at(focus));
        assert!(
            (130..=200).contains(&took.as_millis()),
            "{focus:?} {took:?}"
        );
        assert!(tv.is_complete());
    }
}

#[test]
fn only_the_rows_of_the_choice_move_if_there_is_nothing_else() {
    use crate::slide::Side;
    let still = |scene: &Scene| {
        let mut tv = Tv::new();
        tv.rest(scene);
        tv
    };
    let (open, nothing) = (choice(Some("Xbox"), 1, 2), Scene::default());
    let height = crate::HEIGHT - still(&open).visible().y as usize;
    let mut tv = Tv::new();
    for (scene, side) in [
        (&open, Some(Side::Below)),
        (&choice(Some("Xbox"), 1, 3), None),
        (&nothing, Some(Side::Above)),
        (&open, Some(Side::Below)),
        (&nothing, Some(Side::Above)),
    ] {
        tv.draw(scene);
        assert_eq!(tv.view.turn(), side, "{scene:?}");
        if side.is_some() {
            assert_eq!(tv.view.rows(), height);
            assert!(tv.canvas.pixels() == still(scene).canvas.pixels());
            assert!(tv.rest(scene) < PICTURE);
        }
        tv.rest(scene);
        assert_eq!(tv.view.turn(), None);
    }
    // What is beside it stays where it is, also while it goes.
    for beside in [
        label(socket(1, None, State::Connected)),
        volume(20, false),
        notice("A sentence."),
        pin("4827"),
        trouble(State::Empty),
        welcome(),
    ] {
        let both = Scene {
            choice: open.choice.clone(),
            ..beside.clone()
        };
        let mut tv = still(&beside);
        for scene in [&both, &beside, &open] {
            tv.draw(scene);
            assert_eq!(tv.view.turn(), None, "{scene:?}");
            tv.rest(scene);
        }
    }
}

#[test]
fn hidden_inputs_leave_no_gap() {
    let mut few = choice(None, 1, 5);
    let sockets = &mut few.choice.as_mut().unwrap().sockets;
    sockets.retain(|socket| [1, 3, 5].contains(&socket.input.number()));
    let mut tv = Tv::new();
    tv.rest(&few);
    // The third card has the focus. Behind it is the menu.
    let visible = tv.visible();
    assert_eq!((visible.x, visible.right()), (96, 96 + 3 * 322 + 118));
    // One more or one less while the choice is open.
    for scene in [choice(None, 1, 5), few.clone(), choice(None, 1, 2), few] {
        for _ in 0..30 {
            tv.view.draw(&mut tv.canvas, &scene, tv.now);
            assert!(tv.is_complete());
            tv.now += PICTURE;
        }
        let mut new = Tv::new();
        new.rest(&scene);
        assert!(tv.canvas.pixels() == new.canvas.pixels());
    }
}

#[test]
fn every_choice_fits_on_the_screen() {
    for count in 1..=5 {
        // The last place is the one of the menu.
        for place in 0..=count {
            let mut scene = choice(Some(LONG), 5, 6);
            let choice = scene.choice.as_mut().unwrap();
            choice.sockets.drain(..5 - count);
            choice.focus = choice
                .sockets
                .get(place)
                .map_or(crate::input::Card::Menu, |socket| {
                    crate::input::Card::Socket(socket.input)
                });
            let mut tv = Tv::new();
            tv.rest(&scene);
            let cards = tv.visible();
            assert_eq!(cards.around(SAFE), SAFE, "{count} {place}");
            // On all pictures of the way back, too.
            while tv.draw(&Scene::default()).is_some() {
                assert!(tv.is_complete());
                tv.now += PICTURE;
            }
            assert!(tv.is_clear());
        }
    }
}

#[test]
fn chromecast_has_a_card_above_the_sockets_beside_the_hub() {
    use crate::input::Card;
    let sockets = {
        let mut tv = Tv::new();
        tv.rest(&choice(None, 1, 5));
        tv.visible()
    };
    let mut tv = Tv::new();
    let hdmi2 = Card::Socket(Input::hdmi(2).unwrap());
    let cast = Card::Socket(Input::CAST);
    // Every way between the two rows, with and without the Hub.
    for (hub, focus) in [
        (None, hdmi2),
        (None, cast),
        (None, Card::Menu),
        (None, cast),
        (Some(false), Card::Hub),
        (Some(false), cast),
        (Some(false), hdmi2),
    ] {
        let mut scene = choice(None, 1, 5);
        let choice = scene.choice.as_mut().unwrap();
        (choice.hub, choice.has_cast, choice.focus) = (hub, true, focus);
        for _ in 0..30 {
            tv.view.draw(&mut tv.canvas, &scene, tv.now);
            assert!(tv.is_complete(), "{hub:?} {focus:?}");
            tv.now += PICTURE;
        }
        let visible = tv.visible();
        assert_eq!(visible.around(SAFE), SAFE);
        assert!(visible.y < sockets.y, "it is above them");
        let mut new = Tv::new();
        new.rest(&scene);
        assert!(
            tv.canvas.pixels() == new.canvas.pixels(),
            "{hub:?} {focus:?}"
        );
    }
}

#[test]
fn the_middle_shows_one_thing_at_a_time() {
    let mut tv = Tv::new();
    let words = trouble(State::Empty);
    let both = Scene {
        welcome: true,
        ..words.clone()
    };
    for scene in [&both, &words, &both, &words] {
        for _ in 0..80 {
            tv.view.draw(&mut tv.canvas, scene, tv.now);
            let visible = [tv.view.welcome.is_visible(), tv.view.trouble.is_visible()];
            assert_ne!(visible, [true, true]);
            tv.now += PICTURE;
        }
        // The name comes first if the scene has both.
        assert_eq!(tv.view.welcome.is_visible(), scene.welcome);
        assert_eq!(tv.view.trouble.is_visible(), !scene.welcome);
    }
}

#[test]
fn the_words_wander_without_a_jump() {
    let socket = socket(1, None, State::Empty);
    let start = Instant::now();
    let mut words = words::Trouble::new(&socket, start);
    let (mut now, mut before, mut everywhere) = (start, words.area(), Area::default());
    while now - start < Duration::from_secs(600) {
        let step = words.follow(Some(&socket), now);
        let area = words.area();
        let (across, down) = (area.x - before.x, area.y - before.y);
        assert!(across.abs() <= 1 && down.abs() <= 1, "{across} {down}");
        assert_eq!(step.again.is_empty(), (across, down) == (0, 0));
        everywhere = everywhere.around(area);
        before = area;
        now = step.next.unwrap();
    }
    assert!(everywhere.width - before.width >= 390 && everywhere.height - before.height >= 200);
}
