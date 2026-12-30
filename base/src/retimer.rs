// SPDX-License-Identifier: GPL-2.0-or-later
//! The chip behind the HDMI-1 socket that refreshes its signal.
//!
//! It can get into a state in which a device sends but no picture arrives. `help` finds
//! that out: the chip sees a steady clock, but the picture processor has nothing for some
//! time. It restarts the chip first, because the device does not notice that. If this was
//! not enough, it makes the device believe that somebody pulled the cable and put it
//! back. A device can also send something that the TV cannot show at all, and then neither
//! helps. So the attempts come after longer and longer pauses.
//!
//! Each attempt takes something away for a while: the chip from its socket, or the TV from
//! the device. Nothing waits until that is over. `help` gives it back when its time has come,
//! `rest` at once. If one of them fails, the next `help` or `finish` tries again. Otherwise the
//! socket would be dead until somebody chooses it again.
use crate::bus::Bus;
use crate::controller::Controller;
use crate::input::Input;
use crate::note;
use std::io::Result;
use std::sync::Arc;
use std::time::{Duration, Instant};

const CHIP: u8 = 0x4c;
const POWER: u8 = 0x02;
const SLEEP: u8 = 0x04;
const AWAKE: u8 = 0;
const STATE: u8 = 0x90;
const STEADY_CLOCK: u8 = 0x04;
/// What makes the chip forget the card that it has read along, and the fast signal.
const FORGET: [(u8, u8); 5] = [
    (0xd0, 0x20),
    (0xd1, 0),
    (0xd3, 1),
    (POWER, 0xc0),
    (POWER, AWAKE),
];

/// How long to wait before the first attempt. A picture comes about a second after the
/// clock if everything works.
const PATIENCE: Duration = Duration::from_secs(3);
/// How often to look at the chip. Ten looks show whether its clock stays for `PATIENCE`.
const PAUSE: Duration = Duration::from_millis(300);
/// How long to hide the TV from the device. The controller adds half a second of its own, so the
/// cable seems to be pulled for two. A tenth of a second is enough for the rules of HDMI, but
/// some computers ignore a cable that is back within one and a half.
const UNPLUGGED: Duration = Duration::from_millis(1500);
/// The longest pause between two attempts.
const LONGEST: Duration = Duration::from_secs(60);
/// A device that starts again after an attempt has its clock back within this time. After
/// a longer pause it is another device, or somebody has just turned it on.
const COME_BACK: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Remedy {
    Restart,
    Replug,
}

impl Remedy {
    /// How long something is away at least. The chip comes back at the next look.
    fn takes(self) -> Duration {
        match self {
            Self::Restart => Duration::ZERO,
            Self::Replug => UNPLUGGED,
        }
    }
}

/// How long to wait for this attempt, and what to do then.
fn remedy(attempt: u32) -> (Duration, Remedy) {
    let wait = (PATIENCE * 2_u32.pow(attempt.min(8))).min(LONGEST);
    let kind = if attempt.is_multiple_of(2) {
        Remedy::Restart
    } else {
        Remedy::Replug
    };
    (wait, kind)
}

/// Decides from one look at the clock to the next whether something has to be done.
#[derive(Default)]
struct Watch {
    /// Since when there has been a clock and no attempt.
    since: Option<Instant>,
    /// When there was a clock for the last time.
    seen: Option<Instant>,
    attempts: u32,
}

impl Watch {
    fn look(&mut self, clock: bool, now: Instant) -> Option<Remedy> {
        if !clock {
            self.since = None;
            if self.seen.is_some_and(|seen| now - seen > COME_BACK) {
                self.attempts = 0;
            }
            return None;
        }
        self.seen = Some(now);
        let since = *self.since.get_or_insert(now);
        let (wait, remedy) = remedy(self.attempts);
        if now - since < wait {
            return None;
        }
        self.since = None;
        self.attempts += 1;
        Some(remedy)
    }

    fn has_failed(&self, now: Instant) -> bool {
        self.attempts > 0 && self.since.is_some_and(|since| now - since >= PATIENCE)
    }
}

/// What the attempts need from the TV. The tests have their own.
trait Board {
    /// Whether the chip sees a steady clock.
    fn clock(&mut self) -> Result<bool>;
    /// Take away what belongs to this remedy, or give it back.
    fn take(&mut self, remedy: Remedy, away: bool) -> Result<()>;
}

/// The attempts to get a picture.
#[derive(Default)]
struct Attempts {
    watch: Watch,
    /// What is away now, and until when.
    away: Option<(Remedy, Instant)>,
}

impl Attempts {
    fn go_on(&mut self, board: &mut impl Board, now: Instant) -> Result<()> {
        match self.away {
            Some((_, until)) if now < until => return Ok(()),
            Some(_) => return self.end(board),
            None => {}
        }
        let clock = board.clock()?;
        if let Some(remedy) = self.watch.look(clock, now) {
            // This counts even after an error, because the order can have arrived.
            self.away = Some((remedy, now + remedy.takes()));
            board.take(remedy, true)?;
        }
        Ok(())
    }

    /// Give back what is away. After an error, the next call does it.
    fn end(&mut self, board: &mut impl Board) -> Result<()> {
        if let Some((remedy, _)) = self.away {
            board.take(remedy, false)?;
            self.away = None;
        }
        Ok(())
    }
}

struct Hdmi1 {
    bus: Arc<Bus>,
    controller: Arc<Controller>,
}

impl Board for Hdmi1 {
    fn clock(&mut self) -> Result<bool> {
        let mut state = [0];
        self.bus.read(CHIP, STATE, &mut state)?;
        Ok(state[0] & STEADY_CLOCK != 0)
    }

    fn take(&mut self, remedy: Remedy, away: bool) -> Result<()> {
        match remedy {
            Remedy::Restart => {
                let power = if away { SLEEP } else { AWAKE };
                self.bus.write(CHIP, POWER, &[power])
            }
            Remedy::Replug => self.controller.present(Input::HDMI_1, !away),
        }
    }
}

pub struct Retimer {
    board: Hdmi1,
    next: Instant,
    attempts: Attempts,
}

impl Retimer {
    /// The program before this one can have ended in the middle of an attempt. This gives the
    /// chip back. The TV is back already, because every start gives the controller its cards,
    /// see `Controller::give_cards`.
    pub fn new(bus: Arc<Bus>, controller: Arc<Controller>) -> Self {
        let mut board = Hdmi1 { bus, controller };
        note_error(board.take(Remedy::Restart, false));
        Self {
            board,
            next: Instant::now(),
            attempts: Attempts::default(),
        }
    }

    /// Call this while HDMI-1 is chosen and has no picture, and in any case while it
    /// `is_at_work`. The answer is whether it has just interrupted the signal or ended that.
    /// At all other times, call `finish`.
    pub fn help(&mut self) -> bool {
        let now = Instant::now();
        if now < self.next {
            return false;
        }
        self.next = now + PAUSE;
        let before = self.is_at_work();
        let done = self.attempts.go_on(&mut self.board, now);
        match self.attempts.away {
            Some((Remedy::Restart, _)) if !before => {
                note!("HDMI-1: a clock but no picture, the chip behind it starts again");
            }
            Some((Remedy::Replug, _)) if !before => {
                note!("HDMI-1: still no picture, the device has to start again");
            }
            _ => {}
        }
        note_error(done);
        before != self.is_at_work()
    }

    /// Start the chip again for a device that sends nothing, see `silent`. The next `help` or
    /// `finish` ends that.
    pub fn restart(&mut self) {
        if !self.is_at_work() {
            let remedy = Remedy::Restart;
            self.attempts.away = Some((remedy, Instant::now() + remedy.takes()));
            note_error(self.board.take(remedy, true));
        }
    }

    /// Whether something is away and has to come back.
    pub fn is_at_work(&self) -> bool {
        self.attempts.away.is_some()
    }

    /// Whether the chip has a steady clock while nothing is away. Only `help` looks at it.
    pub fn has_clock(&self) -> bool {
        self.attempts.watch.since.is_some()
    }

    /// Whether it has had one for as long as a picture needs, and has started again before.
    pub fn has_failed(&self, now: Instant) -> bool {
        self.attempts.watch.has_failed(now)
    }

    /// The socket has another card that promises less than before.
    pub fn forget(&self) {
        note_error(
            FORGET
                .iter()
                .try_for_each(|(register, value)| self.board.bus.write(CHIP, *register, &[*value])),
        );
    }

    /// There is a picture, or another socket is chosen.
    pub fn rest(&mut self) {
        self.attempts.watch = Watch::default();
        note_error(self.attempts.end(&mut self.board));
    }

    /// Give back what `rest` could not. Call this while nobody needs `help`.
    pub fn finish(&mut self) {
        let now = Instant::now();
        if self.is_at_work() && now >= self.next {
            self.next = now + PAUSE;
            note_error(self.attempts.end(&mut self.board));
        }
    }
}

fn note_error(done: Result<()>) {
    if let Err(error) = done {
        note!("HDMI-1: the chip behind the socket: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The seconds at which something is done, when the clock is there or not as `clock`
    /// says for each second.
    fn attempts(seconds: u64, clock: impl Fn(u64) -> bool) -> Vec<(u64, Remedy)> {
        let start = Instant::now();
        let mut watch = Watch::default();
        let looks = (0..seconds).filter_map(|second| {
            let now = start + Duration::from_secs(second);
            Some((second, watch.look(clock(second), now)?))
        });
        looks.collect()
    }

    #[test]
    fn the_device_is_only_disturbed_if_a_restart_of_the_chip_was_not_enough() {
        let done = attempts(12, |_| true);
        assert_eq!(done, [(3, Remedy::Restart), (10, Remedy::Replug)]);
    }

    #[test]
    fn others_may_help_when_a_restart_of_the_chip_was_not_enough() {
        let start = Instant::now();
        let mut watch = Watch::default();
        let failed = (0..30).filter(|second| {
            let now = start + Duration::from_secs(*second);
            // The clock is away for 2 seconds after each attempt.
            watch.look(!matches!(second, 4 | 5 | 13 | 14), now);
            watch.has_failed(now)
        });
        // The restart comes after 3 seconds, and the second attempt after 12.
        assert_eq!(
            failed.collect::<Vec<_>>(),
            [9, 10, 11, 18, 19, 20, 21, 22, 23, 24, 25, 26]
        );
    }

    #[test]
    fn the_pauses_grow_up_to_a_minute() {
        let done: Vec<_> = attempts(300, |_| true).iter().map(|(s, _)| *s).collect();
        assert_eq!(done, [3, 10, 23, 48, 97, 158, 219, 280]);
        assert_eq!(remedy(1000).0, LONGEST);
    }

    /// A device whose clock is always there, and a board that does the first orders not.
    #[derive(Default)]
    struct Stubborn {
        failures: u32,
        away: [bool; 2],
    }

    impl Board for Stubborn {
        fn clock(&mut self) -> Result<bool> {
            Ok(true)
        }

        fn take(&mut self, remedy: Remedy, away: bool) -> Result<()> {
            if self.failures > 0 {
                self.failures -= 1;
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            self.away[remedy as usize] = away;
            Ok(())
        }
    }

    /// The looks, counted from 0, after which something else is away than before.
    fn changes(board: &mut Stubborn, looks: u32) -> Vec<(u32, [bool; 2])> {
        let start = Instant::now();
        let mut attempts = Attempts::default();
        let mut done = Vec::new();
        for look in 0..looks {
            let before = board.away;
            let _ = attempts.go_on(board, start + look * PAUSE);
            if board.away != before {
                done.push((look, board.away));
            }
        }
        done
    }

    #[test]
    fn what_an_attempt_takes_away_comes_back() {
        let expected = [
            (10, [true, false]),
            (11, [false, false]),
            // Six seconds later, and then for one and a half.
            (32, [false, true]),
            (37, [false, false]),
        ];
        assert_eq!(changes(&mut Stubborn::default(), 60), expected);
    }

    #[test]
    fn the_end_of_an_attempt_is_tried_until_it_works() {
        let mut board = Stubborn {
            away: [false, true],
            failures: 2,
        };
        let now = Instant::now();
        let mut attempts = Attempts {
            away: Some((Remedy::Replug, now)),
            ..Attempts::default()
        };
        assert!(attempts.go_on(&mut board, now).is_err());
        assert!(attempts.end(&mut board).is_err());
        assert!(attempts.end(&mut board).is_ok());
        assert_eq!((board.away, attempts.away), ([false, false], None));
    }

    #[test]
    fn a_clock_that_comes_and_goes_is_no_fault_of_the_chip() {
        assert_eq!(attempts(60, |second| second % 3 != 0), []);
        assert_eq!(attempts(60, |_| false), []);
    }

    #[test]
    fn another_device_gets_the_first_attempt_again() {
        // The clock is away for 2 seconds after the second attempt, and later for 20.
        let clock = |second| !(11..13).contains(&second) && !(40..60).contains(&second);
        let done = attempts(70, clock);
        let expected = [
            (3, Remedy::Restart),
            (10, Remedy::Replug),
            (25, Remedy::Restart),
            (63, Remedy::Restart),
        ];
        assert_eq!(done, expected);
    }
}
