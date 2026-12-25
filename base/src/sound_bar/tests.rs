// SPDX-License-Identifier: GPL-2.0-or-later
//! Talks with sound bars that answer, that answer late or never, and that go away.
//!
//! The messages are those that the emulator's test sound bar sends. The ways in which other
//! sound bars differ from it follow the standard.
use super::*;
use crate::format::Format;

const PLACE: [u8; 5] = [0x5f, 0x84, 0x10, 0, 5];
const OPEN: [u8; 2] = [0x50, 0xc0];
const CLOSE: [u8; 2] = [0x50, 0xc5];
const AMPLIFIES: [u8; 3] = [0x5f, 0x72, 1];
const IS_ON: [u8; 3] = [0x50, 0x90, 0];
const IS_OFF: [u8; 3] = [0x50, 0x90, 1];
const GOES_OFF: [u8; 2] = [0x5f, 0x36];
/// Stereo and Dolby Digital.
const FORMATS: [u8; 8] = [0x50, 0xa3, 0x09, 7, 7, 0x15, 7, 80];
const FOUND: u16 = 1 << 4;
const SECOND: Duration = Duration::from_secs(1);

fn level(volume: u8, muted: bool) -> [u8; 3] {
    [0x50, 0x7a, volume | u8::from(muted) << 7]
}

fn dolby() -> Option<Formats> {
    Some(Formats::from_iter([Format::DolbyDigital]))
}

/// What the TV says once the chips have opened the channel.
const IS_OPEN: [Order; 2] = [
    Order::Say(Say::IsOpen),
    Order::Say(Say::Amplify(Some(Place::TV))),
];
const IS_CLOSED: [Order; 1] = [Order::Say(Say::IsClosed)];

fn says(orders: &[Order]) -> Vec<Say> {
    let say = |order: &Order| match order {
        Order::Say(say) => Some(*say),
        _ => None,
    };
    orders.iter().filter_map(say).collect()
}

/// The next report of the controller about the addresses on the wire.
fn round(bar: &mut SoundBar, now: &mut Instant, found: u16) -> Vec<Order> {
    *now += 5 * SECOND;
    let orders = bar.devices(found, *now);
    if !says(&orders).is_empty() {
        // The controller repeats itself then.
        assert_eq!(bar.devices(found, *now), []);
    }
    orders
}

/// A TV whose sound bar wants to open the channel while the chips are busy, and the time.
fn joining() -> (SoundBar, Instant) {
    let (mut bar, now) = (SoundBar::default(), Instant::now());
    bar.set(Talk::Everybody, true, now);
    bar.hear(&PLACE, now);
    assert_eq!(bar.hear(&OPEN, now), [Order::Channel(true)]);
    (bar, now)
}

/// A TV whose sound bar plays, at a volume of 20, and the time.
fn playing() -> (SoundBar, Instant) {
    let (mut bar, now) = joining();
    assert_eq!(bar.channel(true, now), IS_OPEN);
    bar.hear(&AMPLIFIES, now);
    bar.hear(&FORMATS, now);
    bar.hear(&level(20, false), now);
    assert!(bar.plays());
    assert_eq!(bar.next(), None);
    (bar, now)
}

#[test]
fn the_sound_bar_takes_over_step_by_step() {
    let (mut bar, now) = (SoundBar::default(), Instant::now());
    let input = Input::hdmi(2).unwrap();
    bar.show(Some(input), now);
    assert_eq!(
        bar.set(Talk::SoundBar, true, now),
        [Order::Talk(Talk::SoundBar), Order::Say(Say::AskPlace)]
    );
    let on = [Say::Press(Button::On), Say::Release, Say::AskOpen];
    assert_eq!(bar.hear(&PLACE, now), on.map(Order::Say));
    let source = Some(Place::on(input));
    assert_eq!(bar.hear(&OPEN, now), [Order::Channel(true)]);
    assert_eq!(
        bar.channel(true, now),
        [IS_OPEN[0], Order::Say(Say::Amplify(source))]
    );
    assert!(!bar.plays());
    assert_eq!(
        bar.hear(&AMPLIFIES, now),
        [
            Order::Say(Say::AskFormats),
            Order::Say(Say::AskLevel),
            Order::Plays(true, None)
        ]
    );
    assert_eq!(bar.hear(&FORMATS, now), [Order::Plays(true, dolby())]);
    let quiet = Level {
        volume: Some(20),
        muted: false,
    };
    assert_eq!(bar.hear(&level(20, false), now), [Order::Level(quiet)]);
    assert_eq!(bar.hear(&level(20, false), now), []);
}

#[test]
fn the_speakers_go_on_while_the_sound_bar_gives_no_answer() {
    let (mut bar, mut now) = (SoundBar::default(), Instant::now());
    bar.set(Talk::Everybody, true, now);
    bar.hear(&PLACE, now);
    let mut asked = 1;
    while let Some(next) = bar.next() {
        assert!(next > now, "it would never rest");
        assert_eq!(bar.pass(now), []);
        now = next;
        let orders = bar.pass(now);
        asked += says(&orders)
            .iter()
            .filter(|say| **say == Say::AskOpen)
            .count();
        assert!(!orders.contains(&Order::Plays(true, None)));
    }
    assert_eq!(asked, 5);
    // It was only slow. The TV finds that out and tries it once more, not forever.
    assert_eq!(
        round(&mut bar, &mut now, FOUND),
        [Order::Say(Say::AskPower)]
    );
    assert_eq!(bar.hear(&IS_ON, now), [Order::Say(Say::AskOpen)]);
    while let Some(next) = bar.next() {
        now = next;
        bar.pass(now);
    }
    assert_eq!(bar.hear(&IS_ON, now), []);
    // It opens the channel later, but does not want to amplify.
    assert_eq!(bar.hear(&OPEN, now), [Order::Channel(true)]);
    assert_eq!(bar.channel(true, now), IS_OPEN);
    while let Some(next) = bar.next() {
        now = next;
        bar.pass(now);
    }
    assert!(!bar.plays());
}

#[test]
fn it_hears_that_the_channel_is_open_once_it_is() {
    // It asks a second time while the chips are busy, and once more after that.
    let (mut bar, now) = joining();
    assert_eq!(bar.hear(&OPEN, now), []);
    assert_eq!(bar.channel(true, now), IS_OPEN);
    assert_eq!(bar.hear(&OPEN, now), IS_OPEN[..1]);
}

#[test]
fn only_the_last_word_about_the_channel_gets_an_answer() {
    // It closes the channel again before the chips have opened it.
    let (mut bar, now) = joining();
    assert_eq!(bar.hear(&CLOSE, now), []);
    assert_eq!(bar.channel(true, now), [Order::Channel(false)]);
    assert_eq!(bar.channel(false, now), IS_CLOSED);

    // And then it wants it after all. The channel never has to close for that.
    let (mut bar, now) = joining();
    bar.hear(&CLOSE, now);
    assert_eq!(bar.hear(&OPEN, now), []);
    assert_eq!(bar.channel(true, now), IS_OPEN);

    // It opens the channel again before the chips have closed it.
    let (mut bar, now) = playing();
    let ended = [Order::Channel(false), Order::Plays(false, None)];
    assert_eq!(bar.hear(&CLOSE, now), ended);
    assert_eq!(bar.hear(&OPEN, now), []);
    assert_eq!(bar.channel(false, now), [Order::Channel(true)]);
    assert_eq!(bar.channel(true, now), IS_OPEN);

    // It wants to open it although the TV has asked it to close it.
    let (mut bar, now) = playing();
    bar.set(Talk::Everybody, false, now);
    assert_eq!(bar.hear(&OPEN, now), []);
    assert_eq!(bar.pass(now + SECOND), [Order::Channel(false)]);
    assert_eq!(bar.channel(false, now + SECOND), IS_CLOSED);
}

#[test]
fn a_sound_bar_that_closes_the_channel_hears_so_whatever_else_happens() {
    let change = |bar: &mut SoundBar, now| bar.set(Talk::Everybody, false, now);
    let leave = |bar: &mut SoundBar, _| bar.leave();
    for then in [change, leave] {
        let (mut bar, now) = playing();
        bar.hear(&CLOSE, now);
        assert_eq!(then(&mut bar, now), []);
        assert_eq!(bar.channel(false, now), IS_CLOSED);
    }
}

#[test]
fn it_is_asked_at_most_twice_what_it_can_play() {
    let (mut bar, now) = joining();
    let question = Order::Say(Say::AskFormats);
    bar.channel(true, now);
    assert!(bar.hear(&AMPLIFIES, now).contains(&question));
    // This answers the question after it, so the first one got lost.
    assert!(bar.hear(&level(20, false), now).contains(&question));
    assert!(!bar.hear(&level(21, false), now).contains(&question));
    assert_eq!(bar.hear(&FORMATS, now), [Order::Plays(true, dolby())]);
    assert!(!bar.hear(&AMPLIFIES, now).contains(&question));
    // Somebody can change the settings of a sound bar while it does not play for the TV.
    let ended = [Order::Channel(false), Order::Plays(false, None)];
    assert_eq!(bar.hear(&CLOSE, now), ended);
    bar.channel(false, now);
    bar.hear(&OPEN, now);
    bar.channel(true, now);
    assert!(bar.hear(&AMPLIFIES, now).contains(&question));
}

#[test]
fn chips_that_do_not_answer_leave_the_sound_to_the_speakers() {
    let (mut bar, now) = joining();
    // It would amplify already, but nothing arrives there.
    let questions = [Order::Say(Say::AskFormats), Order::Say(Say::AskLevel)];
    assert_eq!(bar.hear(&AMPLIFIES, now), questions);
    assert!(!bar.plays());
    // Nothing to do, however long it takes, and no word that could be wrong.
    assert_eq!(bar.next(), None);
    let late = now + 10 * SECOND;
    assert_eq!(bar.pass(late), []);
    // They were only slow.
    let orders = [IS_OPEN[0], IS_OPEN[1], Order::Plays(true, None)];
    assert_eq!(bar.channel(true, late), orders);
}

#[test]
fn chips_that_refuse_the_channel_leave_the_sound_to_the_speakers() {
    let (mut bar, now) = joining();
    assert_eq!(bar.channel(false, now), IS_CLOSED);
    assert!(!bar.plays());
    // The TV does not ask again. The sound bar can.
    let later = now + 60 * SECOND;
    assert_eq!(bar.pass(later), []);
    assert_eq!(bar.hear(&OPEN, later), [Order::Channel(true)]);
    assert_eq!(bar.channel(true, later), IS_OPEN);

    // The word that it is closed can also belong to an order from before. Then the next
    // order is the one that counts.
    assert_eq!(bar.hear(&CLOSE, later), [Order::Channel(false)]);
    assert_eq!(bar.hear(&OPEN, later), []);
    assert_eq!(bar.channel(false, later), [Order::Channel(true)]);
    assert_eq!(bar.channel(true, later), IS_OPEN);
}

#[test]
fn a_channel_that_nobody_needs_any_more_is_closed_as_soon_as_it_is_open() {
    // The TV looks switched off. In standby, the program ends before the chips answer.
    let (mut bar, now) = joining();
    assert_eq!(bar.leave(), []);
    assert_eq!(bar.channel(true, now), [Order::Channel(false)]);
    assert_eq!(bar.channel(false, now), IS_CLOSED);

    // Both are switched on again before the chips have closed the channel.
    let (mut bar, now) = playing();
    bar.leave();
    bar.set(Talk::Everybody, true, now);
    assert_eq!(bar.hear(&OPEN, now), []);
    assert_eq!(bar.channel(false, now), [Order::Channel(true)]);
    assert_eq!(bar.channel(true, now), IS_OPEN);

    // It goes off, or somebody pulls the cable. Nobody is left who could hear a word.
    for off in [true, false] {
        let (mut bar, now) = joining();
        let orders = if off {
            bar.hear(&GOES_OFF, now)
        } else {
            bar.plugged(true, now);
            bar.plugged(false, now)
        };
        assert_eq!(orders, []);
        assert_eq!(bar.channel(true, now), [Order::Channel(false)]);
        assert_eq!(bar.channel(false, now), []);
    }

    // The settings change. The wire stays on until the sound bar has its answer.
    let (mut bar, now) = joining();
    assert_eq!(bar.set(Talk::Nobody, true, now), []);
    let late = now + 10 * SECOND;
    assert_eq!(bar.pass(late), []);
    assert_eq!(bar.next(), None);
    assert_eq!(bar.channel(true, late), [Order::Channel(false)]);
    assert_eq!(bar.channel(false, late), IS_CLOSED);
    assert_eq!(bar.next(), Some(late + SECOND));
    assert_eq!(bar.pass(late + SECOND), [Order::Talk(Talk::Nobody)]);
}

#[test]
fn only_a_sound_bar_on_hdmi_1_itself_is_used() {
    let (mut bar, mut now) = (SoundBar::default(), Instant::now());
    bar.set(Talk::Everybody, true, now);
    for place in [[0x20, 0], [0x11, 0]] {
        let place = [0x5f, 0x84, place[0], place[1], 5];
        assert_eq!(bar.hear(&place, now), []);
        assert_eq!(bar.hear(&OPEN, now), [Order::Say(Say::IsClosed)]);
        assert_eq!(round(&mut bar, &mut now, FOUND), []);
    }
    // It moves to HDMI-1.
    assert!(says(&bar.hear(&PLACE, now)).contains(&Say::AskOpen));
}

#[test]
fn a_pulled_cable_brings_the_speakers_back_at_once() {
    let (mut bar, now) = playing();
    let ended = [Order::Channel(false), Order::Plays(false, None)];
    // This one never gave power to the socket, and still plays.
    assert_eq!(bar.plugged(false, now), []);
    assert_eq!(bar.plugged(true, now), []);
    assert_eq!(bar.plugged(false, now), ended);
    assert_eq!(bar.plugged(false, now), []);
    // The keys are for the speakers again.
    assert_eq!(bar.wish(Wish::Step(Direction::Louder), now), []);
    // It is there again before the controller has missed it.
    assert_eq!(bar.hear(&PLACE, now), [Order::Say(Say::AskPower)]);
    assert_eq!(bar.hear(&IS_ON, now), [Order::Say(Say::AskOpen)]);

    // Out and in again before the TV has looked at the socket.
    let (mut bar, mut now) = playing();
    let still = [Order::Say(Say::AskAmplifies)];
    // The controller asks for the place after each message of the TV, so only every second
    // answer is news.
    for question in [&[][..], &still, &[], &still] {
        now += 3 * SECOND;
        assert_eq!(bar.hear(&PLACE, now), question);
        assert_eq!(bar.hear(&[0x50, 0x7e, 1], now), []);
    }
    let orders = bar.hear(&[0x50, 0x7e, 0], now);
    let ask = Order::Say(Say::AskPower);
    assert_eq!(orders, [ended[0], ask, ended[1]]);
    assert_eq!(bar.hear(&IS_ON, now), [Order::Say(Say::AskOpen)]);

    // One round without an answer can be a disturbance.
    let (mut bar, mut now) = playing();
    assert_eq!(round(&mut bar, &mut now, 0), []);
    assert_eq!(round(&mut bar, &mut now, FOUND), []);
    assert_eq!(round(&mut bar, &mut now, 0), []);
    assert_eq!(round(&mut bar, &mut now, 0), ended);
    assert_eq!(round(&mut bar, &mut now, 0), []);
    assert_eq!(
        round(&mut bar, &mut now, FOUND),
        [Order::Say(Say::AskPlace)]
    );
}

#[test]
fn a_sound_bar_that_was_switched_off_is_not_switched_on_again() {
    let (mut bar, mut now) = playing();
    let ended = [Order::Channel(false), Order::Plays(false, None)];
    assert_eq!(bar.hear(&GOES_OFF, now), ended);
    for _ in 0..3 {
        assert_eq!(
            round(&mut bar, &mut now, FOUND),
            [Order::Say(Say::AskPower)]
        );
        assert_eq!(bar.hear(&IS_OFF, now), []);
    }
    // Not even after it did not answer for a while.
    round(&mut bar, &mut now, 0);
    round(&mut bar, &mut now, 0);
    round(&mut bar, &mut now, FOUND);
    assert_eq!(bar.hear(&PLACE, now), [Order::Say(Say::AskPower)]);
    assert_eq!(bar.hear(&IS_OFF, now), []);
    // A person switches it on.
    assert_eq!(bar.hear(&IS_ON, now), [Order::Say(Say::AskOpen)]);

    // The TV was off in the meantime, so both come on together.
    let (mut bar, now) = playing();
    bar.hear(&GOES_OFF, now);
    bar.leave();
    let orders = bar.set(Talk::Everybody, true, now);
    assert!(says(&orders).contains(&Say::Press(Button::On)));
}

#[test]
fn a_sound_bar_that_plays_something_else_is_not_called_back() {
    let (mut bar, mut now) = playing();
    let ended = [Order::Channel(false), Order::Plays(false, None)];
    assert_eq!(bar.hear(&CLOSE, now), ended);
    assert_eq!(bar.channel(false, now), IS_CLOSED);
    assert_eq!(
        round(&mut bar, &mut now, FOUND),
        [Order::Say(Say::AskPower)]
    );
    assert_eq!(bar.hear(&IS_ON, now), []);
    assert_eq!(bar.hear(&PLACE, now), []);
    // It wants to play for the TV again.
    assert_eq!(bar.hear(&OPEN, now), [Order::Channel(true)]);
    bar.channel(true, now);
    assert!(
        bar.hear(&AMPLIFIES, now)
            .contains(&Order::Plays(true, None))
    );

    // It stops to amplify, but the channel stays open.
    assert_eq!(bar.hear(&[0x5f, 0x72, 0], now), [Order::Plays(false, None)]);
    assert_eq!(bar.next(), None);
    assert!(
        bar.hear(&AMPLIFIES, now)
            .contains(&Order::Plays(true, None))
    );
}

#[test]
fn the_settings_end_it_with_or_without_an_answer() {
    let (mut bar, mut now) = playing();
    let last_words = [
        Order::Say(Say::Amplify(None)),
        Order::Say(Say::AskClose),
        Order::Plays(false, None),
    ];
    assert_eq!(bar.set(Talk::Everybody, false, now), last_words);
    assert_eq!(bar.hear(&CLOSE, now), [Order::Channel(false)]);
    assert_eq!(bar.channel(false, now), IS_CLOSED);
    // It is not wanted, whatever it says.
    assert_eq!(bar.hear(&OPEN, now), [Order::Say(Say::IsClosed)]);
    assert_eq!(bar.hear(&AMPLIFIES, now), [Order::Say(Say::Amplify(None))]);
    assert_eq!(round(&mut bar, &mut now, FOUND), []);

    // The wire stays on until the last words are out.
    let (mut bar, now) = playing();
    assert_eq!(bar.set(Talk::Nobody, true, now), last_words);
    assert_eq!(bar.pass(now), []);
    assert_eq!(bar.next(), Some(now + SECOND));
    assert_eq!(bar.pass(now + SECOND), [Order::Channel(false)]);
    assert_eq!(bar.next(), None);
    assert_eq!(bar.channel(false, now + SECOND), IS_CLOSED);
    assert_eq!(bar.next(), Some(now + 2 * SECOND));
    let ended = [Order::Talk(Talk::Nobody)];
    assert_eq!(bar.pass(now + 2 * SECOND), ended);
    assert_eq!(bar.next(), None);
    // And it is on before the first ones.
    let orders = bar.set(Talk::SoundBar, true, now);
    assert_eq!(orders[0], Order::Talk(Talk::SoundBar));
    assert!(says(&orders).contains(&Say::AskOpen));

    // The person changes the setting back at once.
    let (mut bar, now) = playing();
    bar.set(Talk::Everybody, false, now);
    let orders = bar.set(Talk::Everybody, true, now);
    assert!(says(&orders).contains(&Say::AskOpen));
}

#[test]
fn a_sound_bar_that_plays_goes_off_with_the_tv() {
    let (mut bar, now) = playing();
    // The speakers must not begin to play now.
    let ended = [Order::Say(Say::Off), Order::Channel(false)];
    assert_eq!(bar.leave(), ended);
    assert_eq!(bar.leave(), []);
    let orders = bar.set(Talk::Everybody, true, now);
    assert!(orders.contains(&Order::Plays(false, None)));

    // One that plays something else stays on.
    let (mut bar, now) = playing();
    bar.hear(&CLOSE, now);
    assert_eq!(bar.leave(), []);
}

#[test]
fn it_hears_which_socket_is_shown_while_the_channel_is_open() {
    let (mut bar, now) = (SoundBar::default(), Instant::now());
    let [one, two] = [1, 2].map(|n| Input::hdmi(n).unwrap());
    assert_eq!(bar.show(Some(one), now), []);
    let (mut bar, now) = playing();
    let route = |from, to| [Order::Say(Say::Route(from, to))];
    bar.set(Talk::SoundBar, true, now);
    assert_eq!(bar.show(Some(two), now), route(Place::TV, Place::on(two)));
    assert_eq!(bar.show(Some(two), now), []);
    assert_eq!(bar.show(None, now), route(Place::on(two), Place::TV));
    // The news for everybody comes from `player`.
    bar.set(Talk::Everybody, true, now);
    assert_eq!(bar.show(Some(two), now), []);
}

/// A sound bar whose volume moves in steps and ends somewhere.
struct Volume {
    now: u8,
    step: u8,
    most: u8,
    /// Whether it says the new volume without a question.
    talks: bool,
    presses: usize,
}

impl Volume {
    /// Answer what the TV says, until it has nothing more to say.
    fn follow(&mut self, bar: &mut SoundBar, orders: Vec<Order>, mut now: Instant) {
        let mut todo = says(&orders);
        loop {
            let mut answers = 0;
            for say in std::mem::take(&mut todo) {
                match say {
                    Say::Press(Button::Louder) => self.now = (self.now + self.step).min(self.most),
                    Say::Press(Button::Quieter) => self.now = self.now.saturating_sub(self.step),
                    _ => {}
                }
                let press = matches!(say, Say::Press(_));
                self.presses += usize::from(press);
                answers += usize::from(say == Say::AskLevel || press && self.talks);
            }
            for _ in 0..answers {
                todo.extend(says(&bar.hear(&level(self.now, false), now)));
            }
            if todo.is_empty() {
                let Some(next) = bar.next() else { return };
                now = next;
                todo = says(&bar.pass(now));
            }
        }
    }
}

#[test]
fn a_volume_becomes_as_many_presses_as_it_takes() {
    // Step, end, whether it talks, goal, and where it ends after how many presses.
    let cases = [
        (2, 100, true, 30, 30, 5),
        (1, 100, true, 5, 5, 15),
        (3, 100, true, 30, 32, 4),
        (2, 100, false, 24, 24, 2),
        (2, 100, true, 20, 20, 0),
        // It ends before the goal, which two more presses find out.
        (5, 60, true, 80, 60, 10),
    ];
    for (step, most, talks, goal, end, presses) in cases {
        let (mut bar, now) = playing();
        let mut volume = Volume {
            now: 20,
            step,
            most,
            talks,
            presses: 0,
        };
        let orders = bar.wish(Wish::Volume(goal), now);
        volume.follow(&mut bar, orders, now);
        assert_eq!(
            (volume.now, volume.presses),
            (end, presses),
            "{step} {goal}"
        );
    }
}

#[test]
fn a_held_key_never_runs_ahead_of_the_sound_bar() {
    let (mut bar, now) = playing();
    let louder = [Say::Press(Button::Louder), Say::Release];
    assert_eq!(says(&bar.wish(Wish::Step(Direction::Louder), now)), louder);
    // The remote control repeats itself faster than the sound bar answers.
    for _ in 0..4 {
        assert_eq!(bar.wish(Wish::Hold(Direction::Louder), now), []);
    }
    assert_eq!(says(&bar.hear(&level(22, false), now)), louder);
    // The person has let go. Nothing is left over.
    assert_eq!(says(&bar.hear(&level(24, false), now)), []);
    assert_eq!(bar.next(), None);

    // Three quick presses are three steps, and the other key takes the rest back.
    for _ in 0..3 {
        bar.wish(Wish::Step(Direction::Louder), now);
    }
    assert_eq!(says(&bar.hear(&level(26, false), now)), louder);
    assert_eq!(bar.wish(Wish::Step(Direction::Quieter), now), []);
    let quieter = [Say::Press(Button::Quieter), Say::Release];
    assert_eq!(says(&bar.hear(&level(28, false), now)), quieter);
}

#[test]
fn mute_is_pressed_only_if_it_changes_something() {
    let (mut bar, now) = playing();
    assert_eq!(bar.wish(Wish::Mute(false), now), []);
    let mute = [Say::Press(Button::Mute), Say::Release];
    assert_eq!(says(&bar.wish(Wish::Mute(true), now)), mute);
    bar.hear(&level(20, true), now);
    assert_eq!(bar.wish(Wish::Mute(true), now), []);
    assert_eq!(says(&bar.wish(Wish::Mute(false), now)), mute);
}

#[test]
fn an_unknown_volume_does_not_keep_the_wire_busy() {
    let (mut bar, now) = playing();
    bar.hear(&level(0x7f, false), now);
    assert_eq!(bar.wish(Wish::Volume(40), now), []);
    assert_eq!(bar.next(), None);
}
