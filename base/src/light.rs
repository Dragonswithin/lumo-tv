// SPDX-License-Identifier: GPL-2.0-or-later
//! How bright the room is.
//!
//! A sensor behind the front glass counts the light. `Light` makes a number from it, from 0
//! for a dark room to 100 for one by day, and `Look::lamps` lowers the backlight with that.
//! The number follows the room slowly. A shadow or a lamp that passes the TV moves nothing,
//! and nobody sees the backlight change.
//!
//! The converter could lower the backlight with a sensor by itself. But then it leaves out
//! what the person has chosen as the backlight, so nobody tells it about the light.
//!
//! `follow` blocks for a few transfers on the bus. If the sensor fails, the last number
//! stays, or 100 if there was none, and `Light` starts the sensor again until it works.
use crate::bus::Bus;
use crate::note;
use std::cmp::Ordering;
use std::io::Result;
use std::sync::Arc;
use std::time::{Duration, Instant};

const CHIP: u8 = 0x44;
/// The registers for a start: measure all the time and forget an old alarm. The last three are
/// the limits for a new one, the lowest and the highest count that there is, because nobody
/// here waits for an alarm.
const START: [(u8, u8); 5] = [(1, 0x42), (2, 0), (3, 0), (4, 0xf0), (5, 0xff)];
/// The lower and the upper byte of what the sensor counts, up to 4095.
const COUNT: [u8; 2] = [6, 7];
/// The time between two looks at the sensor.
const PAUSE: Duration = Duration::from_millis(900);

/// What the sensor counts in a room by day. In a living room in winter it was 20 at eight
/// in the morning, 58 at noon and 10 late in the evening. Sunlight can bring far more, but
/// then no backlight helps.
const DAY: u16 = 64;
/// The sensor's last digit is never still, and nobody notices an eighth more light.
const NOISE: u16 = 1;
const UNNOTICED: u16 = 8;
/// How many looks count together, about fourteen seconds. The middle one of them is the light
/// of the room, so whatever is gone after seven seconds moves nothing: somebody who passes, a
/// hand, the lamp of a phone.
const LOOKS: usize = 15;
/// The time for one step of 100. Eyes get used to more light within seconds and to less only
/// within minutes. So the backlight goes up faster than down, but never so fast that somebody
/// sees it move: on the TV a step in 0.1 seconds looked like a flash.
const UP: Duration = Duration::from_millis(400);
const DOWN: Duration = Duration::from_millis(1000);
/// After such a break nobody has seen the screen for a while, so it needs no steps.
const BREAK: Duration = Duration::from_secs(10);

pub struct Light {
    bus: Arc<Bus>,
    /// When to look at the sensor again.
    next: Instant,
    /// Whether the sensor measures.
    measures: bool,
    /// Whether the log already says that something is wrong.
    noted: bool,
    eye: Eye,
}

impl Light {
    /// Start the sensor. Its first measurement is over long before the first picture.
    pub fn new(bus: Arc<Bus>) -> Self {
        let mut light = Self {
            bus,
            next: Instant::now(),
            measures: false,
            noted: false,
            eye: Eye::default(),
        };
        light.look();
        light
    }

    /// Follow the light in the room. Call this a few times per second while somebody can see
    /// the screen.
    pub fn follow(&mut self) {
        if Instant::now() >= self.next {
            self.look();
        }
        self.eye.follow(Instant::now());
    }

    /// How bright the room is for somebody who watches, 0 to 100.
    pub fn now(&self) -> u8 {
        self.eye.light
    }

    fn look(&mut self) {
        self.next = Instant::now() + PAUSE;
        let done = if self.measures {
            self.count()
                .map(|count| self.eye.see(count, Instant::now()))
        } else {
            self.start()
        };
        self.measures = done.is_ok();
        if let Err(error) = &done
            && !self.noted
        {
            note!("the light sensor: {error}");
        }
        self.noted = done.is_err();
    }

    fn start(&self) -> Result<()> {
        START
            .iter()
            .try_for_each(|(register, value)| self.bus.write(CHIP, *register, &[*value]))
    }

    fn count(&self) -> Result<u16> {
        let [low, high] = COUNT;
        let byte = |register| {
            let mut byte = [0];
            self.bus.read(CHIP, register, &mut byte).map(|()| byte[0])
        };
        // The upper byte comes first, because the sensor in the emulator wants it so.
        let high = byte(high)?;
        Ok(u16::from_le_bytes([byte(low)?, high]))
    }
}

/// The light that somebody's eyes are used to.
struct Eye {
    /// How bright the room is for them, 0 to 100.
    light: u8,
    /// The last time when `light` moved or could have.
    moved: Instant,
    /// What the sensor counted when they began to get used to the present light.
    count: u16,
    /// Its last counts, the newest one at the end.
    counts: [u16; LOOKS],
    /// When it counted the last time.
    seen: Option<Instant>,
}

impl Default for Eye {
    /// Nobody knows the room yet, so the backlight is what the person wants by day.
    fn default() -> Self {
        Self {
            light: 100,
            moved: Instant::now(),
            count: DAY,
            counts: [DAY; LOOKS],
            seen: None,
        }
    }
}

impl Eye {
    fn see(&mut self, count: u16, now: Instant) {
        let seen = self.seen.replace(now);
        if seen.is_none_or(|seen| now - seen > BREAK) {
            (self.count, self.counts) = (count, [count; LOOKS]);
            (self.light, self.moved) = (brightness(count), now);
            return;
        }
        self.counts.rotate_left(1);
        self.counts[LOOKS - 1] = count;
        let mut counts = self.counts;
        counts.sort_unstable();
        let middle = counts[LOOKS / 2];
        if middle.abs_diff(self.count) > NOISE.max(self.count / UNNOTICED) {
            self.count = middle;
        }
    }

    fn follow(&mut self, now: Instant) {
        let goal = brightness(self.count);
        let step = match goal.cmp(&self.light) {
            Ordering::Equal => {
                self.moved = now;
                return;
            }
            Ordering::Greater => UP,
            Ordering::Less => DOWN,
        };
        let steps = (now - self.moved).as_millis() / step.as_millis();
        let steps = steps.min(100) as u8;
        self.moved += step * u32::from(steps);
        self.light = if self.light < goal {
            goal.min(self.light + steps)
        } else {
            goal.max(self.light.saturating_sub(steps))
        };
    }
}

/// How bright a room is in which the sensor counts this much. An eye compares, so each time
/// that the light doubles it is the same step.
fn brightness(count: u16) -> u8 {
    let doublings = f32::from(count.max(1)).log2();
    (100.0 * doublings / f32::from(DAY).log2())
        .min(100.0)
        .round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    /// Somebody who has been in a room with this light, and the time.
    fn used_to(count: u16) -> (Eye, Instant) {
        let (mut eye, now) = (Eye::default(), Instant::now());
        eye.see(count, now);
        (eye, now)
    }

    /// The light after so many seconds, in which the sensor counts this.
    fn after(eye: &mut Eye, now: &mut Instant, seconds: u32, count: u16) -> u8 {
        for step in 0..seconds * 10 {
            if step % 10 == 0 {
                eye.see(count, *now);
            }
            *now += SECOND / 10;
            eye.follow(*now);
        }
        eye.light
    }

    #[test]
    fn each_doubling_of_the_light_is_the_same_step() {
        let counts = [0, 1, 2, 4, 8, 16, 32, 64, 65, 0xffff];
        let expected = [0, 0, 17, 33, 50, 67, 83, 100, 100, 100];
        assert_eq!(counts.map(brightness), expected);
        // The two rooms in which a TV has counted.
        assert_eq!([20, 58].map(brightness), [72, 98]);
    }

    #[test]
    fn the_first_light_counts_at_once_and_so_does_that_after_a_break() {
        assert_eq!(Eye::default().light, 100);
        let (mut eye, now) = used_to(8);
        assert_eq!(eye.light, 50);
        eye.see(1, now + BREAK + SECOND);
        assert_eq!(eye.light, 0);
    }

    #[test]
    fn the_backlight_follows_after_a_while_and_slowly() {
        let (mut eye, mut now) = used_to(64);
        assert_eq!(after(&mut eye, &mut now, 7, 1), 100);
        let began = after(&mut eye, &mut now, 10, 1);
        assert!((89..=91).contains(&began), "{began}");
        assert_eq!(after(&mut eye, &mut now, 91, 1), 0);
        // Somebody switches a lamp on.
        assert_eq!(after(&mut eye, &mut now, 7, 64), 0);
        assert_eq!(after(&mut eye, &mut now, 41, 64), 100);
    }

    #[test]
    fn a_long_round_does_not_lose_time() {
        let (mut eye, now) = used_to(64);
        for second in 0..10 {
            eye.see(1, now + SECOND * second);
            eye.follow(now + SECOND * second);
        }
        let before = eye.light;
        eye.follow(now + SECOND * 9 + DOWN / 2);
        assert_eq!(eye.light, before);
        eye.follow(now + SECOND * 9 + DOWN);
        assert_eq!(eye.light, before - 1);
        eye.follow(now + SECOND * 120);
        assert_eq!(eye.light, 0);
    }

    #[test]
    fn a_shadow_and_the_noise_of_the_sensor_move_nothing() {
        let (mut eye, mut now) = used_to(58);
        for count in [57, 59, 60, 58, 3, 2, 58, 2, 1, 57, 64, 52] {
            assert_eq!(after(&mut eye, &mut now, 1, count), 98, "{count}");
        }
        let (mut eye, mut now) = used_to(1);
        assert_eq!(after(&mut eye, &mut now, 20, 2), 0);
        assert!(after(&mut eye, &mut now, 20, 3) > 0);
    }

    /// Somebody looks for the sensor with a phone's lamp and holds a hand in front of it.
    #[test]
    fn a_lamp_and_a_hand_in_the_evening_do_not_flicker() {
        let (mut eye, mut now) = used_to(10);
        let counts = [
            11, 9, 10, 18, 22, 767, 3879, 32, 30, 33, 52, 16, 12, 13, 6, 5, 8, 9, 10, 11, 10, 9,
            14, 48, 12, 12, 10, 13, 23, 10, 6, 7, 6, 7, 3, 3, 9, 7, 4, 6, 6, 8, 8, 9, 10,
        ];
        let lights = counts.map(|count| after(&mut eye, &mut now, 1, count));
        let steps = lights
            .windows(2)
            .map(|two| i16::from(two[1]) - i16::from(two[0]));
        let mut steps: Vec<_> = steps.filter(|step| *step != 0).collect();
        assert!(
            steps.iter().all(|step| (-1..=3).contains(step)),
            "{lights:?}"
        );
        // Once up for the lamp and once down for the hand, not to and fro.
        steps.dedup_by_key(|step| step.signum());
        assert!(steps.len() <= 2, "{lights:?}");
    }
}
