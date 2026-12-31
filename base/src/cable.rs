// SPDX-License-Identifier: GPL-2.0-or-later
//! Whether the cable of the chosen socket carries what its card promises.
//!
//! With full color, see `edid`, a device may send more in the same time, on HDMI-1 twice as much.
//! An old or long cable can be too bad for that: the device sends, and no picture comes of it. The
//! menu can turn full color off, but nobody looks for that in front of a black screen. So the TV
//! finds it out by itself:
//! 1. The device has to start again, with the same card. That helps against everything that has
//!    nothing to do with the cable, and full color stays.
//! 2. If there is still no picture, the device gets the careful card. If one comes now, the cable
//!    was the reason. `News::Fails` says so, and the main program turns the setting off.
//! 3. If none comes, it was something else. The full card comes back, and nothing more happens
//!    until there is a picture or another device.
//!
//! Somebody who has turned full color on wants it, perhaps for a device that only takes long. Then
//! the TV never tries the careful card. After the first step it only says what can help, see
//! `News::Doubt`.
//!
//! Whatever helps without a new start of the device has its turn before that, see `arrival` and
//! `retimer`. A device that sends nothing at all, or that has just got its power, is no reason for
//! anything, see `silent`. This does not find a cable that only makes single mistakes: there is a
//! picture then.
//!
//! `Cable` only keeps count and decides which socket is hidden and which one has the careful card.
//! `picture::cards` tells it what the socket does and brings the chips to that state.
use crate::input::Input;
use std::time::{Duration, Instant};

/// How long to hide the TV from the device, for the same reason as in `retimer`: some computers
/// ignore a cable that is back within one and a half seconds.
const UNPLUGGED: Duration = Duration::from_millis(1500);
/// How long a device has after its new start before its signal counts again. On a TV, a computer
/// needed 4 seconds until something arrived, and other devices about 3 until their picture. The
/// time in which that signal is unknown comes on top of it, see `Sight::Stuck`.
const NEW_START: Duration = Duration::from_secs(5);
/// How long the careful card has for its picture: twice the longest way that is known, that of an
/// unknown signal that needs a new start of the processor.
const LAST_CHANCE: Duration = Duration::from_secs(20);
/// A device that has sent nothing for so long has gone. What comes next is something else.
const COME_BACK: Duration = Duration::from_secs(10);

/// What the chosen socket does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    Nothing,
    /// The device sends, and a picture can still come of it.
    Something,
    /// The device sends, and nothing else has helped.
    Stuck,
    /// There is a picture on the screen.
    Picture,
}

/// What the main program has to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// The device starts again, so a picture can take as long as after a change of the input.
    Again,
    /// Full color is too much for this socket's cable. The socket has the careful card until the
    /// setting says the same.
    Fails(Input),
    /// It can be too much for the cable, but somebody has turned it on for this socket.
    Doubt(Input),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    /// Nothing speaks against the full card.
    #[default]
    Fine,
    /// The device does not see the TV, for the first or for the second time.
    Hidden { since: Instant, is_second: bool },
    /// It has started again with the full card.
    Again(Instant),
    /// It has the careful card.
    Careful(Instant),
    /// It has a picture with that one.
    Fails,
    /// It had none with that one either, or nobody may try it. It has the full card since then.
    Hopeless(Instant),
}

fn hide(since: Instant, is_second: bool) -> State {
    State::Hidden { since, is_second }
}

#[derive(Debug, Default)]
pub struct Cable {
    /// The chosen socket, if its setting asks for full color, and whether that is somebody's choice.
    input: Option<Input>,
    by_hand: bool,
    state: State,
    /// When something arrived for the last time.
    seen: Option<Instant>,
}

impl Cable {
    /// Take the next look at the chosen socket, or at none if its setting does not ask for full
    /// color. `by_hand` says that somebody has turned that on. Another socket ends everything that has
    /// begun with the one before, and so does such a choice.
    pub fn look(
        &mut self,
        input: Option<Input>,
        by_hand: bool,
        sight: Sight,
        now: Instant,
    ) -> Option<News> {
        if (input, by_hand) != (self.input, self.by_hand) {
            *self = Self {
                input,
                by_hand,
                ..Self::default()
            };
        }
        let input = input?;
        if sight != Sight::Nothing {
            self.seen = Some(now);
        }
        let is_gone = self.seen.is_none_or(|seen| now - seen >= COME_BACK);
        let (state, news) = match (self.state, sight) {
            (State::Fine, Sight::Stuck) => (hide(now, false), None),
            // It came with the full card at the last moment.
            (State::Hidden { .. } | State::Again(_) | State::Hopeless(_), Sight::Picture) => {
                (State::Fine, None)
            }
            (State::Hidden { since, is_second }, _) if now - since >= UNPLUGGED => {
                let state = match is_second {
                    false => State::Again(now),
                    true => State::Careful(now),
                };
                (state, Some(News::Again))
            }
            (State::Again(since), Sight::Stuck) if now - since >= NEW_START => match by_hand {
                true => (State::Hopeless(now), Some(News::Doubt(input))),
                false => (hide(now, true), None),
            },
            (State::Again(since) | State::Hopeless(since), _)
                if is_gone && now - since >= COME_BACK =>
            {
                (State::Fine, None)
            }
            (State::Careful(_), Sight::Picture) => (State::Fails, Some(News::Fails(input))),
            (State::Careful(since), _) if now - since >= LAST_CHANCE => {
                (State::Hopeless(now), None)
            }
            (state, _) => (state, None),
        };
        self.state = state;
        news
    }

    /// The socket whose device must not see the TV now.
    pub fn hidden(&self) -> Option<Input> {
        let is_hidden = matches!(self.state, State::Hidden { .. });
        self.input.filter(|_| is_hidden)
    }

    /// The socket that needs the careful card, although its setting asks for the full one.
    pub fn careful(&self) -> Option<Input> {
        let is_careful = matches!(self.state, State::Careful(_) | State::Fails);
        self.input.filter(|_| is_careful)
    }

    /// Whether a picture can still come of what happens here.
    pub fn is_trying(&self) -> bool {
        matches!(
            self.state,
            State::Hidden { .. } | State::Again(_) | State::Careful(_)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HDMI_2: Input = Input::ALL[1];

    /// Tenths of a second.
    fn at(tenth: u64) -> Duration {
        Duration::from_millis(100 * tenth)
    }

    /// What a device is doing: how often it has started again, whether it has the careful card, and
    /// the tenths of a second since its last start.
    struct Now {
        starts: u32,
        is_careful: bool,
        since: u64,
    }

    /// Look at HDMI-2 ten times per second, and write down what happens and when.
    fn follow(tenths: u64, device: impl Fn(&Now) -> Sight) -> Vec<(u64, &'static str)> {
        follow_choice(false, tenths, device)
    }

    /// The same with full color that somebody has turned on, or with the usual one.
    fn follow_choice(
        by_hand: bool,
        tenths: u64,
        device: impl Fn(&Now) -> Sight,
    ) -> Vec<(u64, &'static str)> {
        let begin = Instant::now();
        let mut cable = Cable::default();
        let (mut done, mut before) = (Vec::new(), (false, false));
        let (mut starts, mut start) = (0, 0);
        for tenth in 0..tenths {
            let is_careful = cable.careful().is_some();
            let since = tenth - start;
            let sight = match cable.hidden() {
                Some(_) => Sight::Nothing,
                None => device(&Now {
                    starts,
                    is_careful,
                    since,
                }),
            };
            let news = cable.look(Some(HDMI_2), by_hand, sight, begin + at(tenth));
            let now = (cable.hidden().is_some(), cable.careful().is_some());
            if now != before {
                let what = match now {
                    (true, _) => "hidden",
                    (_, true) => "careful",
                    _ => "full",
                };
                done.push((tenth, what));
                (starts, start) = (starts + 1, tenth);
                before = now;
            }
            match news {
                Some(News::Again) => assert!(cable.is_trying() && cable.hidden().is_none()),
                Some(News::Fails(input)) => {
                    assert_eq!(input, HDMI_2);
                    done.push((tenth, "fails"));
                }
                Some(News::Doubt(input)) => {
                    assert!(input == HDMI_2 && by_hand && !cable.is_trying());
                    done.push((tenth, "doubt"));
                }
                None => {}
            }
        }
        done
    }

    /// Three seconds until something arrives, and three more until nothing else can help.
    fn never(since: u64) -> Sight {
        match since {
            0..30 => Sight::Nothing,
            30..60 => Sight::Something,
            _ => Sight::Stuck,
        }
    }

    /// The same, but there is a picture after another second.
    fn soon(since: u64) -> Sight {
        match since {
            40.. => Sight::Picture,
            _ => never(since),
        }
    }

    #[test]
    fn a_good_cable_and_a_device_that_sleeps_are_left_alone() {
        assert_eq!(follow(3000, |now| soon(now.since)), []);
        assert_eq!(follow(3000, |_| Sight::Nothing), []);
        // It starts again and again, and each time there is hope.
        let restless = |now: &Now| never(now.since % 59);
        assert_eq!(follow(3000, restless), []);
    }

    #[test]
    fn a_second_start_that_helps_leaves_full_color_on() {
        let done = follow(3000, |now| match now.starts {
            0 => never(now.since),
            _ => soon(now.since),
        });
        assert_eq!(done, [(60, "hidden"), (75, "full")]);
    }

    #[test]
    fn a_cable_that_only_carries_the_careful_card_loses_full_color() {
        let done = follow(3000, |now| match now.is_careful {
            false => never(now.since),
            true => soon(now.since),
        });
        let expected = [
            (60, "hidden"),
            (75, "full"),
            (135, "hidden"),
            (150, "careful"),
            (190, "fails"),
        ];
        assert_eq!(done, expected);
    }

    #[test]
    fn full_color_that_somebody_has_turned_on_is_never_taken_away() {
        // Neither with a cable that is too bad for it nor with a device that takes very long.
        let bad = |now: &Now| match now.is_careful {
            false => never(now.since),
            true => soon(now.since),
        };
        let slow = |now: &Now| match now.since {
            200.. => Sight::Picture,
            since => never(since),
        };
        let expected = [(60, "hidden"), (75, "full"), (135, "doubt")];
        assert_eq!(follow_choice(true, 3000, bad), expected);
        assert_eq!(follow_choice(true, 3000, slow), expected);
        // One new start still helps, and nobody has to hear anything about it.
        let done = follow_choice(true, 3000, |now| match now.starts {
            0 => never(now.since),
            _ => soon(now.since),
        });
        assert_eq!(done, [(60, "hidden"), (75, "full")]);
    }

    #[test]
    fn turning_it_on_ends_the_careful_card_at_once() {
        let begin = Instant::now();
        for state in [hide(begin, true), State::Careful(begin), State::Fails] {
            let mut cable = Cable {
                input: Some(HDMI_2),
                state,
                seen: Some(begin),
                ..Cable::default()
            };
            cable.look(Some(HDMI_2), true, Sight::Picture, begin + at(1));
            assert_eq!((cable.hidden(), cable.careful()), (None, None));
        }
    }

    #[test]
    fn a_signal_that_the_tv_never_understands_costs_nothing_but_one_trial() {
        let done = follow(3000, |now| never(now.since));
        let expected = [
            (60, "hidden"),
            (75, "full"),
            (135, "hidden"),
            (150, "careful"),
            (350, "full"),
        ];
        assert_eq!(done, expected);
    }

    #[test]
    fn a_device_that_does_not_care_about_its_card_has_time_too() {
        // It sends all the time, so its signal is stuck from the first moment on.
        let done = follow(300, |_| Sight::Stuck);
        assert_eq!(done[..3], [(0, "hidden"), (15, "full"), (65, "hidden")]);
    }

    #[test]
    fn after_a_trial_without_success_only_another_device_gets_the_next_one() {
        let begin = Instant::now();
        let hopeless = || Cable {
            input: Some(HDMI_2),
            state: State::Hopeless(begin),
            seen: Some(begin),
            ..Cable::default()
        };
        let mut cable = hopeless();
        // It comes and goes. That is still the same one.
        for tenth in (0..900).step_by(90) {
            cable.look(Some(HDMI_2), false, Sight::Stuck, begin + at(tenth));
            cable.look(Some(HDMI_2), false, Sight::Nothing, begin + at(tenth + 45));
            assert_eq!(cable.state, State::Hopeless(begin));
        }
        cable.look(Some(HDMI_2), false, Sight::Nothing, begin + at(1000));
        assert_eq!(cable.state, State::Fine);
        let mut cable = hopeless();
        cable.look(Some(HDMI_2), false, Sight::Picture, begin + at(1));
        assert_eq!(cable.state, State::Fine);
    }

    #[test]
    fn a_picture_at_the_last_moment_saves_full_color() {
        let begin = Instant::now();
        let mut cable = Cable {
            input: Some(HDMI_2),
            state: hide(begin, true),
            seen: Some(begin),
            ..Cable::default()
        };
        assert_eq!(
            cable.look(Some(HDMI_2), false, Sight::Picture, begin + at(20)),
            None
        );
        assert_eq!((cable.hidden(), cable.careful()), (None, None));
    }

    #[test]
    fn a_device_that_goes_away_during_the_trial_ends_it() {
        let gone = |now: &Now| match now.starts {
            0 => never(now.since),
            _ => Sight::Nothing,
        };
        assert_eq!(follow(3000, gone), [(60, "hidden"), (75, "full")]);
        // This one only sends with the full card, and nothing that anybody could use.
        let shy = |now: &Now| match now.is_careful {
            false => never(now.since),
            true => Sight::Nothing,
        };
        assert_eq!(follow(3000, shy).last(), Some(&(350, "full")));
    }

    #[test]
    fn another_input_or_setting_ends_a_trial_and_a_verdict() {
        let begin = Instant::now();
        for state in [hide(begin, false), State::Careful(begin), State::Fails] {
            for next in [None, Some(Input::HDMI_1)] {
                let mut cable = Cable {
                    input: Some(HDMI_2),
                    state,
                    seen: Some(begin),
                    ..Cable::default()
                };
                assert_eq!(cable.look(next, false, Sight::Nothing, begin + at(1)), None);
                assert_eq!((cable.hidden(), cable.careful()), (None, None));
                assert!(!cable.is_trying());
            }
        }
    }

    #[test]
    fn the_careful_card_stays_after_the_verdict_until_the_setting_follows() {
        let begin = Instant::now();
        let mut cable = Cable {
            input: Some(HDMI_2),
            state: State::Careful(begin),
            seen: Some(begin),
            ..Cable::default()
        };
        let news = cable.look(Some(HDMI_2), false, Sight::Picture, begin + at(40));
        assert_eq!(news, Some(News::Fails(HDMI_2)));
        for tenth in [41, 400, 4000] {
            assert_eq!(
                cable.look(Some(HDMI_2), false, Sight::Nothing, begin + at(tenth)),
                None
            );
            assert_eq!(cable.careful(), Some(HDMI_2));
        }
    }
}
