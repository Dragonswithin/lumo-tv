// SPDX-License-Identifier: GPL-2.0-or-later
//! Where the packets of a movie lose their time between the receiver and the queue of the decoder.
//!
//! This is for a person who looks for the reason of a movie that stutters. It says nothing unless
//! root makes the file `WANTED`, and then three lines per second in the kernel log, until the file is
//! gone or the TV starts again:
//!
//! - For the pictures and for the sound, how many came, and then in milliseconds, with the longest
//!   one behind it: how long we waited for the receiver altogether ("idle") and the receiver for room
//!   ("blocked"), and how long a packet took to the player, to this thread and into the queue.
//! - How often this thread looked, how long from one look to the next, and the processor time that
//!   it took, altogether and for the queues of the decoders.
//!
//! Much idle time means that the receiver is late, and much blocked time in a movie that is behind
//! its clock means that we are. A second of the movie in front of the clock is all we take, so in a
//! movie that runs well the receiver is blocked most of the time. A web app tells nothing about its
//! side, so its packets begin their way here.
use crate::note;
use lumo_line::cast::late::{Way, now};
use lumo_line::cast::media::{Kind, Message};

/// The folder belongs to the base, and nobody else can write there.
const WANTED: &str = "/tmp/lumo-base/late";
const SECOND: u32 = 1_000_000;

/// Some times in microseconds, for text in milliseconds.
#[derive(Default)]
struct Part {
    sum: u64,
    most: u32,
}

impl Part {
    fn add(&mut self, time: u32) {
        self.sum += u64::from(time);
        self.most = self.most.max(time);
    }

    fn all(&self) -> String {
        format!("{} ({})", self.sum / 1000, self.most / 1000)
    }

    fn mean(&self, count: u32) -> String {
        let mean = self.sum as f32 / 1000.0 / count.max(1) as f32;
        format!("{mean:.1} ({})", self.most / 1000)
    }
}

#[derive(Default)]
struct Track {
    count: u32,
    bytes: usize,
    idle: Part,
    blocked: Part,
    to_player: Part,
    to_base: Part,
    to_queue: Part,
}

/// The sums of the second that began at `since`.
#[derive(Default)]
pub(super) struct Late {
    is_wanted: bool,
    /// The start of the movie, or of its part after a seek.
    begun: u32,
    since: u32,
    tracks: [Track; 2],
    looks: u32,
    last_look: u32,
    away: Part,
    /// The processor time of this thread when the second began, and for the queues since then.
    used: u32,
    for_queues: u32,
}

/// The processor time of this thread in microseconds. It costs a call of the kernel.
fn used() -> u32 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the kernel writes one timespec.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };
    (time.tv_sec as u64 * 1_000_000 + time.tv_nsec as u64 / 1000) as u32
}

impl Late {
    /// This thread looks after the movie again.
    pub fn look(&mut self) {
        self.look_at(now());
    }

    fn look_at(&mut self, now: u32) {
        self.away.add(now.wrapping_sub(self.last_look));
        self.looks += 1;
        self.last_look = now;
        if now.wrapping_sub(self.since) < SECOND {
            return;
        }
        if self.is_wanted && self.tracks.iter().any(|track| track.count != 0) {
            self.lines().iter().for_each(|line| note!("{line}"));
        }
        *self = Self {
            is_wanted: std::fs::exists(WANTED).unwrap_or(false),
            begun: self.begun,
            since: now,
            last_look: now,
            used: used(),
            ..Self::default()
        };
    }

    fn lines(&self) -> [String; 3] {
        let at = self.last_look.wrapping_sub(self.begun) as f32 / 1e6;
        let [sound, pictures] = ["sound", "pictures"].map(|name| {
            let track = &self.tracks[usize::from(name == "pictures")];
            let n = track.count;
            format!(
                "late {at:.1} s, {name}: {n} with {} KB, idle {} ms, blocked {}, to the player {}, to the base {}, to the queue {}",
                track.bytes / 1000,
                track.idle.all(),
                track.blocked.all(),
                track.to_player.mean(n),
                track.to_base.mean(n),
                track.to_queue.mean(n),
            )
        });
        let (looks, away) = (self.looks, self.away.mean(self.looks));
        let busy = used().wrapping_sub(self.used) / 1000;
        let queues = self.for_queues / 1000;
        [
            sound,
            pictures,
            format!(
                "late {at:.1} s, looks: {looks}, one every {away} ms, busy {busy}, {queues} of it for the queues"
            ),
        ]
    }

    fn track(&mut self, kind: Kind) -> Option<&mut Track> {
        match kind {
            Kind::Sound | Kind::Frame => Some(&mut self.tracks[0]),
            Kind::Picture => Some(&mut self.tracks[1]),
            _ => None,
        }
    }

    /// A message is here completely. From now on its way tells since when.
    pub fn arrive(&mut self, m: &mut Message) {
        let now = now();
        if m.kind == Kind::Start {
            self.begun = now;
        }
        if let Some(track) = self.track(m.kind) {
            let way = m.way.get_or_insert(Way {
                pushed: now,
                passed: now,
                ..Way::default()
            });
            track.count += 1;
            track.bytes += m.data.len();
            track.idle.add(way.idle);
            track.blocked.add(way.blocked);
            track.to_player.add(way.passed.wrapping_sub(way.pushed));
            track.to_base.add(now.wrapping_sub(way.passed));
            way.passed = now;
        }
    }

    /// The processor time before a message goes on, for `write`.
    pub fn begin(&self) -> u32 {
        if self.is_wanted { used() } else { 0 }
    }

    /// It went on since `begun`, as far as there was room. `is_over` when nothing is left of it.
    pub fn write(&mut self, kind: Kind, way: Option<Way>, begun: u32, is_over: bool) {
        if self.is_wanted {
            self.for_queues += used().wrapping_sub(begun);
        }
        if is_over && let (Some(track), Some(way)) = (self.track(kind), way) {
            track.to_queue.add(now().wrapping_sub(way.passed));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_second_of_a_movie_makes_three_lines() {
        let mut late = Late::default();
        late.look();
        late.arrive(&mut Message::new(1, Kind::Start, 0));
        for idle in [1000, 3000] {
            let mut picture = Message::new(1, Kind::Picture, 0);
            picture.data = vec![0; 50_000];
            let begin = now().wrapping_sub(20_000);
            picture.way = Some(Way {
                pushed: begin,
                passed: begin.wrapping_add(5000),
                idle,
                blocked: 7000,
            });
            late.arrive(&mut picture);
            late.write(picture.kind, picture.way, late.begin(), false);
            late.write(picture.kind, picture.way, late.begin(), true);
        }
        // Of a web app.
        let mut sound = Message::new(1, Kind::Sound, 0);
        sound.data = vec![0; 4000];
        late.arrive(&mut sound);
        late.write(sound.kind, sound.way, late.begin(), true);
        late.look_at(late.begun.wrapping_add(500_000));
        let [sound, pictures, looks] = late.lines();
        let begin = "late 0.5 s, sound: 1 with 4 KB, idle 0 (0) ms, blocked 0 (0), to the player 0.0 (0), to the base 0.0 (0), ";
        assert!(sound.starts_with(begin), "{sound}");
        let begin = "late 0.5 s, pictures: 2 with 100 KB, idle 4 (3) ms, blocked 14 (7), to the player 5.0 (5), to the base ";
        assert!(pictures.starts_with(begin), "{pictures}");
        assert!(
            looks.starts_with("late 0.5 s, looks: 1, one every "),
            "{looks}"
        );
        assert_eq!(late.tracks[1].count, 2, "the second is not over");
        late.look_at(late.since.wrapping_add(SECOND));
        assert_eq!((late.tracks[1].count, late.looks), (0, 0));
    }
}
