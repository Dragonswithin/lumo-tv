// SPDX-License-Identifier: GPL-2.0-or-later
//! The way to the base for programs that do not know Chromium's classes: the TV's YouTube and Netflix
//! programs, see `streaming/programs/src/film.rs`.
//!
//! It is the `Session` of the receiver without its delegates and its task runner. The one thread that
//! owns a `Direct` pushes packets, and asks for `news` at least every `wait`. A packet is copied on the
//! spot, and with it the `Seal` of an encrypted one. If the answer is that it waits, the next one of the same track has to wait for `News::Taken`.
use super::audio::Audio;
use super::session::{Notice, Session};
use super::video::Video;
use super::{FAILED, SUCCESS};
use lumo_line::cast::seal::{KeyName, Seal};
use lumo_line::cast::{sound, video::Code};
use std::ptr::NonNull;
use std::time::Duration;

pub(crate) use super::session::Track;

pub(crate) enum News {
    /// The next packet can follow.
    Taken(Track),
    /// The last packet of a track has played.
    Ended(Track),
    /// The time of a key is over. The film waits until the program has another licence.
    Expired(KeyName),
    Failed,
}

/// Where the program has its film on the screen of 1920x1080. Called on the thread of the `Direct`.
pub(crate) fn move_to(area: [i16; 4]) {
    super::move_to(area);
}

pub(crate) struct Direct(Session);

impl Direct {
    pub fn new() -> Self {
        // The session only looks whether there is anybody. It leaves all calls to its owner.
        let somebody = NonNull::dangling().as_ptr();
        let mut session = Session::new(somebody, 0);
        for track in [Track::Sound, Track::Picture] {
            session.listen(track, somebody);
        }
        Self(session)
    }

    #[cfg(test)]
    pub fn over(link: lumo_line::cast::media::Link) -> Self {
        let mut direct = Self::new();
        direct.0.connect(link);
        direct
    }

    /// A stream that begins at this time, in microseconds, with the tracks that it has. Pictures with a
    /// seal can only come if `is_protected` is set. The answer is false without a connection to the
    /// base.
    pub fn start(
        &mut self,
        at: i64,
        sound: Option<sound::Code>,
        pictures: Option<Code>,
        is_protected: bool,
    ) -> bool {
        self.0.audio = sound.map(|code| Audio::Frames(Some(code)));
        // H.264 and HEVC come with their parameter sets in the pictures.
        let video = pictures.and_then(|code| Video::open(code, &[]));
        let video = video.map(|video| video.protected(is_protected));
        video.is_none_or(|video| self.0.describe(video)) && self.0.start(at)
    }

    /// A packet, or the end of a track. The answer is whether the next one can follow at once, or
    /// nothing if the film cannot go on.
    pub fn push(
        &mut self,
        track: Track,
        packet: Option<(i64, &[u8])>,
        seal: Option<Seal>,
    ) -> Option<bool> {
        match self.0.push(track, packet, seal) {
            FAILED => None,
            status => Some(status == SUCCESS),
        }
    }

    /// How loud the film's own sound is, from 0 to 1. It counts from the next packet of the sound on, for
    /// all that waits at the base, and stays for the next stream. Set it anew as often as it changes.
    pub fn volume(&mut self, level: f32) {
        self.0.volume(level);
    }

    pub fn pause(&mut self, paused: bool) {
        self.0.pause(paused);
    }

    pub fn stop(&mut self) {
        self.0.stop();
    }

    /// The time of the film, in microseconds. Before the first picture and the first sound there is none.
    pub fn now(&mut self) -> Option<i64> {
        Some(self.0.now()).filter(|&now| now != i64::MIN)
    }

    pub fn news(&mut self) -> Vec<News> {
        let notices = self.0.poll().into_iter();
        notices
            .filter_map(|(track, notice)| match notice {
                Notice::Complete(SUCCESS) => Some(News::Taken(track)),
                Notice::Complete(_) | Notice::Error => Some(News::Failed),
                Notice::End => Some(News::Ended(track)),
                Notice::Expired(key) => Some(News::Expired(key)),
                Notice::Size(_) => None,
            })
            .collect()
    }

    pub fn wait(&self) -> Duration {
        Duration::from_millis(self.0.interval_ms())
    }
}

impl Drop for Direct {
    fn drop(&mut self) {
        self.0.leave();
    }
}
