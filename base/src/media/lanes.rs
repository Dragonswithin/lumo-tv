// SPDX-License-Identifier: GPL-2.0-or-later
//! What has arrived of a movie and waits for its turn.
//!
//! All of a movie comes over one connection, but its pictures and its sound go into two queues of the
//! chip. A key picture in 4K is on its way into the one for so long that the sound behind it would
//! come too late for the other. So each of them has a lane here. The order within a lane never
//! changes. As soon as the decoder is open, sound comes first, and no lane waits for the other one.
//! Before that everything keeps the order in which it came, because a movie must not begin without
//! its pictures.
//!
//! `Player` fills the lanes from the connection and takes controls past them. While another input is
//! on the screen, both lanes wait. This knows neither the connection nor the chip.
use super::STALLED;
use lumo_line::cast::media::{Kind, Message, PICTURE, SOUND};
use std::collections::VecDeque;
use std::io::{Error, Result};
use std::time::Instant;

/// The receiver is up to a second ahead with both tracks, and at least 18 pictures. This is more
/// than that for any stream: so many messages, and bytes with room for one picture of the greatest
/// size on top of it.
pub(super) const MOST: usize = 512;
pub(super) const MOST_BYTES: usize = 3 * PICTURE + 4 * SOUND;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Track {
    Sound,
    /// With them all that has its place between two of them.
    Pictures,
}

impl Track {
    /// Nothing for a message that waits for nobody.
    pub fn of(kind: Kind) -> Option<Self> {
        match kind {
            Kind::Sound | Kind::Frame | Kind::Volume | Kind::SoundEnd => Some(Self::Sound),
            Kind::Picture | Kind::VideoShape | Kind::VideoEnd | Kind::VideoReady => {
                Some(Self::Pictures)
            }
            Kind::Start
            | Kind::Pause
            | Kind::Resume
            | Kind::Stop
            | Kind::VideoPlace
            | Kind::VideoCounts => None,
            // Nobody may send these to the base.
            Kind::Clock
            | Kind::Failed
            | Kind::Held
            | Kind::VideoDrained
            | Kind::VideoCredit
            | Kind::VideoTaken
            | Kind::VideoRefused
            | Kind::LeftOut
            | Kind::KeyExpired => None,
        }
    }
}

#[derive(Default)]
struct Lane {
    /// Each one with its number in the order in which all of them came.
    messages: VecDeque<(u64, Message)>,
    /// Since when the first one has waited for room.
    since: Option<Instant>,
    /// It has found none in this look.
    is_blocked: bool,
}

/// Both lanes of one movie. The first one is that of the sound.
#[derive(Default)]
pub(super) struct Lanes {
    lanes: [Lane; 2],
    bytes: usize,
    count: u64,
}

impl Lanes {
    /// The movie is over.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn is_empty(&self) -> bool {
        self.lanes.iter().all(|lane| lane.messages.is_empty())
    }

    pub fn len(&self) -> usize {
        self.lanes.iter().map(|lane| lane.messages.len()).sum()
    }

    /// The first message that came of those that wait here.
    #[cfg(test)]
    pub fn first(&self) -> Option<&Message> {
        let firsts = self.lanes.iter().filter_map(|lane| lane.messages.front());
        firsts.min_by_key(|(number, _)| *number).map(|(_, m)| m)
    }

    pub fn has_picture(&self) -> bool {
        let mut messages = self.lanes.iter().flat_map(|lane| &lane.messages);
        messages.any(|(_, m)| m.kind == Kind::Picture)
    }

    /// Whether the next message could be too much.
    pub fn are_full(&self) -> bool {
        self.len() >= MOST || self.bytes + PICTURE > MOST_BYTES
    }

    /// Put a message at the end of its lane.
    pub fn push(&mut self, track: Track, m: Message) -> Result<()> {
        if self.len() >= MOST || self.bytes + m.data.len() > MOST_BYTES {
            return Err(Error::other("too much of the movie waits"));
        }
        self.bytes += m.data.len();
        self.count += 1;
        let entry = (self.count, m);
        self.lanes[track as usize].messages.push_back(entry);
        Ok(())
    }

    /// The queues of the chip can have room again.
    pub fn look_again(&mut self) {
        for lane in &mut self.lanes {
            lane.is_blocked = false;
        }
    }

    /// Another input is on the screen. The queues of the chip stand still then, so this is no time in
    /// which a message waits for room.
    pub fn rest(&mut self) {
        for lane in &mut self.lanes {
            lane.since = None;
        }
    }

    /// The next message for the chip. `apart` says that the lanes do not wait for each other. Nothing
    /// if there is none, or no room for it in this look.
    pub fn next(&mut self, apart: bool) -> Option<Next> {
        let first = |track: &usize| {
            self.lanes[*track]
                .messages
                .front()
                .map(|(number, _)| *number)
        };
        let mut waiting = (0..self.lanes.len()).filter(|track| first(track).is_some());
        let track = match apart {
            true => waiting.find(|&track| !self.lanes[track].is_blocked),
            false => waiting.min_by_key(first),
        }?;
        let lane = &mut self.lanes[track];
        if lane.is_blocked {
            return None;
        }
        let (number, m) = lane.messages.pop_front()?;
        self.bytes -= m.data.len();
        let since = lane.since.take().unwrap_or_else(Instant::now);
        Some(Next {
            m,
            since,
            track,
            number,
        })
    }

    /// It has to come again, in this look only if `goes_on`.
    pub fn put_back(&mut self, next: Next, goes_on: bool) {
        self.bytes += next.m.data.len();
        let lane = &mut self.lanes[next.track];
        lane.messages.push_front((next.number, next.m));
        lane.since = Some(next.since);
        lane.is_blocked = !goes_on;
    }
}

/// A message that has its turn.
pub(super) struct Next {
    pub m: Message,
    /// Since when it has waited for room.
    pub since: Instant,
    track: usize,
    number: u64,
}

impl Next {
    /// There was no room for it in the look that began then. Whether it may go on waiting. Nothing
    /// leaves the queues of the chip while the movie stands still in a pause. One second of a film
    /// from a disc can fill the one for pictures, so such a time does not count.
    pub fn may_wait(&mut self, begun: Instant, stands_still: bool) -> bool {
        if stands_still {
            self.since = begun;
        }
        begun.saturating_duration_since(self.since) < STALLED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(kind: Kind, pts: i64) -> Message {
        let mut m = Message::new(1, kind, pts);
        m.data = vec![0; 100];
        m
    }

    fn lanes(kinds: &[Kind]) -> Lanes {
        let mut lanes = Lanes::default();
        for (pts, &kind) in (0..).zip(kinds) {
            let track = Track::of(kind).unwrap();
            lanes.push(track, message(kind, pts)).unwrap();
        }
        lanes
    }

    #[test]
    fn a_pause_is_no_time_in_which_a_queue_is_stuck() {
        let mut lanes = lanes(&[Kind::Picture]);
        let start = Instant::now();
        let look = |lanes: &mut Lanes, begun, stands_still| {
            lanes.look_again();
            let mut next = lanes.next(true).unwrap();
            let may_wait = next.may_wait(begun, stands_still);
            lanes.put_back(next, false);
            may_wait
        };
        assert!(look(&mut lanes, start, false));
        // Ten minutes of a pause, and then the movie has as long as ever.
        let later = start + 300 * STALLED;
        assert!(look(&mut lanes, later, true));
        assert!(look(&mut lanes, later + STALLED / 2, false));
        assert!(!look(&mut lanes, later + STALLED, false));
    }

    /// The times of all messages in the order in which they get their turn.
    fn order(lanes: &mut Lanes, apart: bool) -> Vec<i64> {
        let next = std::iter::from_fn(|| lanes.next(apart));
        next.map(|next| next.m.pts).collect()
    }

    const KINDS: [Kind; 7] = [
        Kind::VideoShape,
        Kind::Sound,
        Kind::Picture,
        Kind::Picture,
        Kind::Sound,
        Kind::VideoEnd,
        Kind::SoundEnd,
    ];

    #[test]
    fn sound_comes_first_only_when_the_lanes_are_apart() {
        assert_eq!(order(&mut lanes(&KINDS), false), [0, 1, 2, 3, 4, 5, 6]);
        let mut all = lanes(&KINDS);
        assert!(all.has_picture() && !all.is_empty());
        assert_eq!(order(&mut all, true), [1, 4, 6, 0, 2, 3, 5]);
        assert!(all.is_empty() && !all.has_picture() && all.bytes == 0);
    }

    #[test]
    fn a_lane_without_room_stops_the_other_one_only_before_the_decoder_is_open() {
        for apart in [false, true] {
            let mut all = lanes(&KINDS);
            let first = all.next(apart).unwrap();
            let (pts, since) = (first.m.pts, first.since);
            all.put_back(first, false);
            let rest: &[i64] = if apart { &[0, 2, 3, 5] } else { &[] };
            assert_eq!(order(&mut all, apart), rest);
            // It is still the first of its lane, and has waited all the time.
            all.look_again();
            let again = all.next(apart).unwrap();
            assert_eq!((again.m.pts, again.since), (pts, since));
            // Only the time on the screen counts.
            all.put_back(again, false);
            all.look_again();
            all.rest();
            let again = all.next(apart).unwrap();
            assert!(again.m.pts == pts && again.since > since);
        }
    }

    #[test]
    fn sound_that_comes_while_a_large_picture_is_on_its_way_passes_it() {
        let mut all = lanes(&[Kind::Picture, Kind::Picture]);
        for pts in 10..13 {
            let picture = all.next(true).unwrap();
            assert_eq!(picture.m.pts, 0);
            all.put_back(picture, true);
            all.push(Track::Sound, message(Kind::Sound, pts)).unwrap();
            assert_eq!(all.next(true).unwrap().m.pts, pts);
        }
        assert_eq!(order(&mut all, true), [0, 1]);
    }

    #[test]
    fn a_sender_cannot_fill_the_memory() {
        let mut all = lanes(&[Kind::Sound; MOST - 1]);
        assert!(!all.are_full());
        all.push(Track::Sound, message(Kind::Sound, 0)).unwrap();
        assert!(all.are_full());
        let more = all.push(Track::Pictures, message(Kind::Picture, 0));
        assert!(more.is_err());
        // With so many bytes there is room for all messages, but not for the largest one.
        all.clear();
        let picture = || {
            let mut picture = message(Kind::Picture, 0);
            picture.data = vec![0; PICTURE];
            picture
        };
        for _ in 0..3 {
            assert!(!all.are_full());
            all.push(Track::Pictures, picture()).unwrap();
        }
        assert!(all.are_full() && all.push(Track::Pictures, picture()).is_err());
        assert!(all.push(Track::Sound, message(Kind::Sound, 0)).is_ok());
    }
}
