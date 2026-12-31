// SPDX-License-Identifier: GPL-2.0-or-later
//! The movies of the Cast receiver and of the apps in Lumo Hub, on the chips thread.
//!
//! Compressed pictures and sound arrive over a private `Link` for each of the two. The sound is
//! plain stereo, or frames of a format that only the TV's chip decodes. The TV's own decoder shows
//! the pictures below every layer of ours, and the sound processor plays the sound by the same
//! clock. If the decoder refuses an H.264 movie, the Cast helper decodes and displays it instead,
//! and only sound and controls come here. A refused movie in any other code ends, and so does a
//! protected one, because its pictures are for the chip alone. Changing input pauses both tracks and
//! gives the outputs back to HDMI. Standby and losing the receiver close the player.
//!
//! There is one decoder, so there is one movie. A film in an app comes before one of the receiver,
//! because somebody has just chosen it on the TV. The receiver hears that its own movie has failed,
//! and nobody reads its next one before the film in the app is over. A streaming app is an app in
//! the Hub whose player is the receiver's own, so it can refuse its own film in the same way.
//!
//! The parts:
//! - `lanes` is what has come of a movie and waits for its turn. A large picture does not hold up the
//!   sound there.
//! - `movie` is one stream with its timeline, and `opening` the beginning of it.
//! - `blank` is a picture of our own. It gets the display ready for the first movie, and makes it
//!   small again after the last one.
//! - `clock` is the chip's clock for pictures and sound.
//! - `losses` counts the pictures that nobody has seen, for the receiver.
//! - `supply` is what a movie has for the next moment, `pace` its rate, and `shapes` what its
//!   pictures were made for.
//! - `place` is where they belong on the screen. A page can have its movie in a part of it.
//! - `backlog` holds the pictures that a slow decoder is not ready for, and knows which ones to leave
//!   out for it.
//! - `video` is the decoder, and `audio` the sound player.
//! - `planes` copies pictures out of the decoder, and `plain` brings them to the screen's thread. Only a
//!   film from Player that lies on its side takes this way, see `movie::turned`.
//! - `unheard` is what the sound player still has to play, for a visit to another input.
//! - `filler` keeps the decoder of AAC from waiting for more than has come.
//! - `feed` is the queue from which the decoder reads. It has three forms: `pictures`, the same with
//!   the heads of `vp8`, and `stream` for VP9.
//! - `description` is one more queue, for the light of a movie in Dolby Vision.
//! - `sealed` keeps pictures and sound in order until the sealed side of the processor has
//!   finished its work in `orders`. Only then can `sound_queue` publish a protected frame.
//! - `ring` is what all queues have in common, also the one of the sound player.
//! - `demux` is what the decoder needs once.
//! - `hevc` knows which pictures a seek must do without. Which ones it can leave out of a movie in
//!   H.264 stands in `lumo_line::cast::h264`, because `lumo-cast` asks that, too.
//! - `lumo_line::cast::video::vp9` reads VP9 pictures and tracks the references in the decoder.
//! - `turn` limits what one look may take, and names a call that never returns.
//! - `outcome` is what the TV hears of a movie of the receiver.
//! - `late` tells a person who asks where the packets lose their time, and `watch` how a movie goes.
mod audio;
mod backlog;
mod blank;
mod clock;
mod demux;
mod description;
mod feed;
mod filler;
mod hevc;
mod lanes;
mod late;
mod losses;
mod movie;
mod opening;
mod orders;
mod outcome;
mod pace;
mod packets;
mod pictures;
mod place;
mod plain;
mod planes;
pub use outcome::CastMovie;
pub use plain::Display;
mod ring;
mod sealed;
mod shapes;
mod sound_queue;
mod stream;
mod supply;
mod turn;
mod unheard;
mod video;
mod vp8;
mod watch;

use turn::{Turn, observe};

/// A diagnostic only. A waiting call cannot report chip health.
pub fn report_media_delay(now: Instant) {
    turn::report(now);
}

use crate::chip::{Answer, Call, Chip};
use crate::fit::Frame;
use crate::input::Input;
use crate::note;
use crate::sound::Sound;
use blank::Blank;
use lanes::{Lanes, Track};
use losses::Losses;
use lumo_line::cast::media::{Kind, Link, Message};
use lumo_line::cast::seal::Opener;
use lumo_line::cast::video::Code;
use movie::Movie;
use outcome::Outcome;
use pictures::STEP;
use std::io::{Error, ErrorKind, Result};
use std::sync::Arc;
use std::time::{Duration, Instant};
use video::Decoder;

/// Look often enough to take several pieces of sound in a single video frame.
const PLAYING: Duration = Duration::from_millis(10);
/// A paused movie needs only occasional confirmation of its position. The
/// receiver must still be able to stop it or seek while looking at an input.
const HELD: Duration = Duration::from_millis(100);
/// How long a queue may stay full, a clock stand still, or one look last. A pause does not count. The
/// receiver ends the movie by itself after four seconds without an answer.
const STALLED: Duration = Duration::from_secs(2);
/// The messages of one look. In `PLAYING` time a movie needs two of them.
const PER_LOOK: usize = 32;
/// The bytes that one look brings into the queues of the chip. That takes up to 40 ms in a movie in
/// 4K, and the receiver wants to hear about the clock every 30.
const BYTES_PER_LOOK: usize = 2 * STEP;
/// How long after a movie the next one counts as the same visit: a seek, or the next video of a
/// list. The line to the panel and the outputs of the sound stay ready for it. After a seek the
/// decoder stays open as well, with the last picture on the screen, see `video`.
const BETWEEN_MOVIES: Duration = Duration::from_secs(2);
/// On return, allow both full lanes and one batch of control
/// messages. Continuous traffic must not leave an input waiting forever.
const RETURN_LOOKS: usize = lanes::MOST.div_ceil(PER_LOOK) + 1;
/// How long an app can be without a film and still keep the screen. Another sound track or another
/// quality is a new film, and the input behind the app would flash up before it.
const BETWEEN_FILMS: Duration = Duration::from_millis(1500);

fn call(chip: &Chip, name: &'static str, args: &[u32]) -> Result<Answer> {
    observe(name, || chip.call(Call::sound(name), args))
}

fn expect(chip: &Chip, name: &'static str, args: &[u32], success: u32) -> Result<()> {
    let answer = call(chip, name, args)?;
    if answer.values().first() == Some(&success) {
        Ok(())
    } else {
        Err(Error::other(format!("{name} refused the request")))
    }
}

impl Turn {
    fn call(self, chip: &Chip, name: &'static str, args: &[u32]) -> Result<Answer> {
        self.check()?;
        call(chip, name, args)
    }

    fn expect(self, chip: &Chip, name: &'static str, args: &[u32], success: u32) -> Result<()> {
        self.check()?;
        expect(chip, name, args, success)
    }
}

/// What the TV's decoder has to do for a movie.
pub(crate) struct Work {
    pub code: Code,
    /// The visible width and height in the decoder, if they are known.
    pub size: Option<[u16; 2]>,
    /// The most pictures per second until now.
    pub rate: u32,
}

/// Two clients share the Hub input but speak different media protocols.
/// Set this at the private listener and never take it from a movie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovieSource {
    Cast,
    Web,
    Player,
    /// A streaming app. Its player is the receiver's, only for another browser.
    Streaming,
}

pub(crate) struct Player {
    decoder: Decoder,
    input: Option<Input>,
    /// The connection to an app of Lumo Hub and the one to the Cast receiver.
    app: Option<Link>,
    app_source: MovieSource,
    /// The way of turned pictures from Player to the menu's layer.
    pub display: Option<Display>,
    cast: Option<Link>,
    outcome: Outcome,
    movie: Option<Movie>,
    /// Who sends the movie: `Input::APP` or `Input::CAST`.
    sender: Input,
    /// When the app had its last film.
    film: Option<Instant>,
    /// The black picture for the display on Chromecast, as long as it is on its way.
    blank: Option<Blank>,
    /// Whether the display shows the movie from the TV's decoder.
    on_display: bool,
    /// Where the last pictures belonged, see `frame`. A seek is another `Movie`, and its pictures
    /// should not move by a row only because they come in another quality.
    placed: Option<Frame>,
    /// When the last movie ended, as long as its outputs are on, see `rest`.
    ended: Option<Instant>,
    /// When the last movie for the decoder ended.
    last: Option<Instant>,
    /// Whether the display still has the size of that movie, see `rest`.
    is_large: bool,
    /// What has come of the movie and is not in a queue of the chip yet. While another input is on
    /// the screen, that is all of it.
    lanes: Lanes,
    /// The last look has ended before everything was done that could be done.
    goes_on: bool,
    returning: usize,
    late: late::Late,
}

impl Player {
    /// Without a chip, the TV's decoder refuses every movie.
    pub fn new(chip: Option<Arc<Chip>>) -> Self {
        Self {
            decoder: Decoder::new(chip),
            input: None,
            app: None,
            app_source: MovieSource::Web,
            display: None,
            cast: None,
            outcome: Outcome::default(),
            movie: None,
            sender: Input::CAST,
            film: None,
            blank: None,
            on_display: false,
            placed: None,
            ended: None,
            last: None,
            is_large: false,
            lanes: Lanes::default(),
            goes_on: false,
            returning: 0,
            late: Default::default(),
        }
    }

    fn link(&mut self, sender: Input) -> &mut Option<Link> {
        match sender {
            Input::APP => &mut self.app,
            _ => &mut self.cast,
        }
    }

    /// Whether the player at that end is the receiver's or the same one in a streaming app.
    fn is_receiver(&self, sender: Input) -> bool {
        sender == Input::CAST || self.app_source == MovieSource::Streaming
    }

    /// Whether the movie comes from there.
    fn has(&self, sender: Input) -> bool {
        self.movie.is_some() && self.sender == sender
    }

    /// Whether there is a movie of the other one, which has to end for a movie from there.
    fn is_taken(&self, sender: Input) -> bool {
        self.movie.is_some() && self.sender != sender
    }

    /// Only the latest outcome matters. Cast can retry H.264 in
    /// software. For the other codecs a refusal ends playback.
    pub fn cast_event(&mut self) -> Option<CastMovie> {
        let is_shown = self.sender == Input::CAST && self.input == Some(Input::CAST);
        let movie = self.movie.as_ref().filter(|_| is_shown);
        self.outcome.take(movie.map(Movie::awaits_picture))
    }

    fn tell(&mut self, sender: Input, movie: CastMovie) {
        // The worker can still be on HDMI after the TV accepted a
        // retry. A refusal must supersede Start even in that interval.
        // The TV checks the selected input. A Hub page can still cover
        // that input when the TV announces a Cast failure.
        if sender == Input::CAST {
            self.outcome.set(movie);
        }
    }

    /// `opener` is the way to have the pictures of a protected movie opened. Only the receiver and
    /// a streaming app have one.
    pub fn connect(
        &mut self,
        source: MovieSource,
        link: Link,
        opener: Option<Opener>,
        sound: Option<&mut Sound>,
    ) {
        let sender = match source {
            MovieSource::Cast => Input::CAST,
            MovieSource::Web | MovieSource::Player | MovieSource::Streaming => {
                self.app_source = source;
                self.display = None;
                Input::APP
            }
        };
        if self.has(sender) {
            self.stop(sound);
        }
        self.decoder.trust();
        *self.link(sender) = Some(link);
        if let Some(opener) = opener {
            self.decoder.ask_through(opener);
        }
    }

    /// Whether an app has a film, or can have the next one in a moment. The TV shows it in the place
    /// of the input until then.
    pub fn has_film(&mut self, now: Instant) -> bool {
        if self.has(Input::APP) {
            self.film = Some(now);
        } else if self.app.is_none() {
            self.film = None;
        }
        self.film.is_some_and(|last| now < last + BETWEEN_FILMS)
    }

    pub fn select(&mut self, input: Option<Input>, mut sound: Option<&mut Sound>) {
        self.input = input;
        let is_shown = input == Some(self.sender);
        if !is_shown {
            self.returning = 0;
        }
        if input != Some(Input::CAST) {
            self.blank = None;
            self.outcome.leave();
        }
        if input.is_none() {
            self.stop(sound);
            // Whoever switches the TV on with a movie should not wait for the black picture.
            self.is_large = false;
            return;
        }
        let Some(movie) = &mut self.movie else { return };
        if is_shown {
            // The movie waits until Picture::follow confirms that its place is visible.
            return;
        }
        // Give HDMI the pins before Sound::choose.
        let turn = Turn::start();
        if let Err(error) = movie.visibility(false, &mut self.decoder, sound.as_deref_mut(), turn) {
            note!("media: changing input: {error}");
            self.give_up(sound);
        }
    }

    /// Chromecast is about to be on the screen, and the display has not had a movie there yet. Without
    /// one of the receiver, it gets a black picture.
    pub fn get_display_ready(&mut self) {
        // An app has the screen only for a film, and that does the same.
        let is_cast = self.input == Some(Input::CAST);
        if is_cast && self.movie.is_none() && self.blank.is_none() {
            self.blank = Some(Blank::new(Instant::now()));
            self.is_large = false;
        }
    }

    pub fn pause_between_looks(&self, usual: Duration) -> Duration {
        match &self.movie {
            // Every such look brings at least 128 KB on their way, or it was a long one.
            Some(_) if self.goes_on => Duration::ZERO,
            Some(movie) if movie.can_rest() && self.returning == 0 => usual.min(HELD),
            Some(_) => PLAYING,
            None if self.blank.is_some() => PLAYING,
            None => usual,
        }
    }

    /// End the movie and tell its sender.
    fn give_up(&mut self, sound: Option<&mut Sound>) {
        if let Some(number) = self.movie.as_ref().map(|movie| movie.number)
            && let Some(link) = self.link(self.sender)
        {
            let _ = link.send(&Message::new(number, Kind::Failed, 0));
        }
        self.stop(sound);
    }

    /// End everything, whatever state it is in.
    fn stop(&mut self, sound: Option<&mut Sound>) {
        let movie = self.take_movie(sound);
        // The sealed side must not go on with a queue that closes.
        self.decoder.leave_sound();
        drop(movie);
        self.decoder.close();
    }

    /// The sender is done with the movie. After a seek the next one follows at once.
    fn finish(&mut self, sound: Option<&mut Sound>) {
        if let Some(movie) = self.take_movie(sound) {
            movie.leave(&mut self.decoder);
        }
    }

    fn take_movie(&mut self, sound: Option<&mut Sound>) -> Option<Movie> {
        if let Some(sound) = sound {
            observe("closing playback outputs", || sound.player(false));
        }
        self.lanes.clear();
        self.goes_on = false;
        self.returning = 0;
        if self.blank.take().is_some() {
            // The display stays with it until the receiver's own movie comes.
            self.last = Some(Instant::now());
        }
        let movie = self.movie.take()?;
        self.ended = Some(Instant::now());
        movie.sum_up();
        if movie.is_announced() && movie.is_for_decoder() {
            self.last = Some(Instant::now());
            self.is_large = true;
        }
        Some(movie)
    }

    /// Whether the TV's decoder has a movie, or gets one as soon as its input is on the screen, or
    /// had one just now. A movie that the player decodes itself is none of these. The black picture
    /// counts like a movie, also when it is due, so that the display does not end and begin again.
    pub fn has_movie(&self, now: Instant) -> bool {
        if self.blank.is_some() {
            return true;
        }
        match &self.movie {
            Some(movie) if !movie.is_for_decoder() => false,
            Some(movie) if movie.is_announced() || self.lanes.has_picture() => true,
            None if self.has_to_shrink() => true,
            _ => self.is_recent(now),
        }
    }

    fn is_recent(&self, now: Instant) -> bool {
        self.last.is_some_and(|last| now < last + BETWEEN_MOVIES)
    }

    /// Whether the display waits for the black picture after a movie. It only takes another size
    /// while Chromecast is chosen. An app has the screen only for a film.
    fn has_to_shrink(&self) -> bool {
        self.is_large && self.input == Some(Input::CAST)
    }

    /// Nothing has followed the last movie, so its outputs go off and the decoder closes. The display
    /// would go on in the size of that movie and take the memory from everybody else, see `blank`.
    fn rest(&mut self, sound: Option<&Sound>, now: Instant) {
        if self.movie.is_some() {
            return;
        }
        if self.ended.is_some_and(|at| now >= at + BETWEEN_MOVIES) {
            self.ended = None;
            if let Some(sound) = sound {
                observe("turning playback outputs off", || sound.player_rests());
            }
        }
        if self.blank.is_some() || self.is_recent(now) {
            return;
        }
        self.decoder.close();
        if self.has_to_shrink() {
            self.blank = Some(Blank::new(now));
        }
    }

    /// Go on with the black picture for the display.
    fn follow_blank(&mut self, sound: Option<&Sound>) {
        let Some(blank) = &mut self.blank else { return };
        let now = Instant::now();
        let turn = Turn::start();
        match blank.follow(&mut self.decoder, sound, self.on_display, now, turn) {
            Ok(false) => return,
            // After the last movie nobody waits for the decoder.
            Ok(true) if self.is_large => {}
            Ok(true) => self.last = Some(now),
            Err(error) => note!("media: the display does not get ready for movies: {error}"),
        }
        self.blank = None;
        self.is_large = false;
    }

    /// Where the picture on the screen belongs. The picture processor has to bring it there.
    pub fn frame(&mut self, now: Instant) -> Option<Frame> {
        let frame = self.movie.as_mut()?.frame(self.placed, now)?;
        self.placed = Some(frame);
        Some(frame)
    }

    /// What the TV's decoder has to do for the movie. The black picture is no work.
    pub fn work(&mut self) -> Option<Work> {
        self.movie.as_mut()?.work()
    }

    fn visibility(
        &mut self,
        visible: bool,
        link: &mut Link,
        mut sound: Option<&mut Sound>,
        turn: Turn,
    ) {
        self.returning = 0;
        if let Some(movie) = &mut self.movie
            && let Err(error) =
                movie.visibility(visible, &mut self.decoder, sound.as_deref_mut(), turn)
        {
            note!("media: changing visibility: {error}");
            let _ = link.send(&Message::new(movie.number, Kind::Failed, 0));
            self.tell(self.sender, CastMovie::Failed);
            self.stop(sound);
        }
    }

    /// Whether the TV's own decoder takes the next movie, as far as the last ones have shown.
    pub fn has_decoder(&self) -> bool {
        self.decoder.is_there()
    }

    /// Whether the display shows the pictures of the TV's decoder now.
    pub fn display_has(&mut self, movie: bool) {
        self.on_display = movie;
    }

    /// Go on with everything that has arrived. `shown` is the input on the screen.
    pub fn follow(&mut self, shown: Option<Input>, mut sound: Option<&mut Sound>) {
        self.rest(sound.as_deref(), Instant::now());
        if shown == Some(Input::CAST) && self.input == shown {
            self.follow_blank(sound.as_deref());
        }
        let turn = Turn::start();
        self.late.look();
        self.listen(Input::APP, shown, sound.as_deref_mut(), turn);
        if !self.has(Input::APP) {
            self.listen(Input::CAST, shown, sound, turn);
        }
    }

    fn listen(
        &mut self,
        sender: Input,
        shown: Option<Input>,
        mut sound: Option<&mut Sound>,
        turn: Turn,
    ) {
        let Some(mut link) = self.link(sender).take() else {
            return;
        };
        let visible = shown == Some(sender) && self.input == Some(sender);
        if !visible && self.has(sender) {
            self.visibility(false, &mut link, sound.as_deref_mut(), turn);
        }
        let result = self.read(&mut link, (sender, visible), sound.as_deref_mut(), turn);
        if let Err(error) = result {
            if self.has(sender) {
                self.stop(sound);
            }
            if !matches!(
                error.kind(),
                ErrorKind::UnexpectedEof | ErrorKind::BrokenPipe
            ) {
                note!("media connection: {error}");
            }
        } else {
            *self.link(sender) = Some(link);
        }
    }

    fn read(
        &mut self,
        link: &mut Link,
        (sender, visible): (Input, bool),
        mut sound: Option<&mut Sound>,
        turn: Turn,
    ) -> Result<()> {
        // What waits in the lanes belongs to the movie.
        if self.has(sender) {
            self.lanes.look_again();
            self.goes_on = false;
        }
        // Limit both copying and the number of messages per look. Input changes,
        // volume and the sign of life must get a turn even when data never stops.
        let (mut taken, mut bytes) = (0, 0);
        loop {
            let mut pause = None;
            // Sound and controls can stand behind a picture.
            while taken < PER_LOOK
                && self.has_room_for(sender)
                && let Some(mut m) = link.take()?
            {
                taken += 1;
                self.late.arrive(&mut m);
                let Some(m) = last_pause(&mut pause, m) else {
                    continue;
                };
                let number = m.number;
                if let Err(error) = self.accept(m, (sender, visible), sound.as_deref_mut(), turn) {
                    self.fail(link, (sender, number), &error, sound.as_deref_mut())?;
                }
            }
            if let Some(m) = pause {
                let number = m.number;
                if let Err(error) = self.accept(m, (sender, visible), sound.as_deref_mut(), turn) {
                    self.fail(link, (sender, number), &error, sound.as_deref_mut())?;
                }
            }
            let Some(movie) = self.movie.as_ref().filter(|_| self.sender == sender) else {
                break;
            };
            if movie.away {
                self.lanes.rest();
                if !visible || taken == PER_LOOK {
                    break;
                }
                // Only restart saved PCM once pending Stop, seek,
                // pause and disconnect have had a chance to cancel it.
                self.visibility(true, link, sound.as_deref_mut(), turn);
                continue;
            }
            if turn.full() || bytes >= BYTES_PER_LOOK {
                self.goes_on = !self.lanes.is_empty();
                break;
            }
            let Some(mut next) = self.lanes.next(movie.is_open()) else {
                break;
            };
            let (begun, length) = (Instant::now(), next.m.data.len());
            let (kind, way, used) = (next.m.kind, next.m.way, self.late.begin());
            let result = self.put(&mut next.m, sound.as_deref_mut(), turn);
            let is_over = matches!(result, Ok(true));
            self.late.write(kind, way, used, is_over);
            let is_partly_there =
                || kind == Kind::Picture && self.movie.as_ref().is_some_and(Movie::is_writing);
            // These two have limits of their own.
            let waits_for_key = || self.movie.as_ref().is_some_and(Movie::waits_for_key);
            let waits_for_turn = || self.movie.as_ref().is_some_and(Movie::waits_for_turn);
            let stands_still = self.movie.as_ref().is_some_and(Movie::can_rest);
            let may_wait = next.may_wait(begun, stands_still);
            match result {
                Ok(true) => bytes += length,
                Ok(false) if is_partly_there() => {
                    bytes += STEP;
                    next.since = Instant::now();
                    self.lanes.put_back(next, true);
                }
                // Only the time between the looks counts, and not what this one has done.
                Ok(false) if may_wait || waits_for_key() || waits_for_turn() => {
                    next.since += begun.elapsed();
                    self.lanes.put_back(next, false);
                }
                result => {
                    let stuck = || Error::other(format!("a queue stopped draining: {kind:?}"));
                    let error = result.err().unwrap_or_else(stuck);
                    let number = next.m.number;
                    self.fail(link, (sender, number), &error, sound.as_deref_mut())?;
                }
            }
        }
        // Opening the decoder has turns of its own and can leave nothing of this one.
        if turn.check().is_err() {
            link.flush()?;
            return Ok(());
        }
        if let Some(movie) = self.movie.as_mut().filter(|_| self.sender == sender) {
            let id = movie.number;
            movie.on_display = self.on_display;
            if visible && movie.away {
                self.returning += 1;
            }
            let result = if self.returning >= RETURN_LOOKS {
                Err(Error::other(
                    "too many messages while returning to the movie",
                ))
            } else {
                let sound = sound.as_deref_mut();
                movie.follow(link, &mut self.decoder, sound, Instant::now(), turn)
            };
            self.goes_on |= movie.has_rest();
            if let Err(error) = result {
                note!("media playback: {error}");
                self.tell(sender, CastMovie::Failed);
                self.stop(sound);
                link.send(&Message::new(id, Kind::Failed, 0))?;
            } else if matches!(result, Ok(true)) {
                self.tell(sender, CastMovie::Failed);
            }
        }
        link.flush()?;
        Ok(())
    }

    /// Whether another message can come. While its input is not on the screen, a movie gets more of
    /// them in any case, because a Stop could be among them.
    fn has_room_for(&self, sender: Input) -> bool {
        let movie = self.movie.as_ref().filter(|_| self.sender == sender);
        movie.is_none_or(|movie| movie.away) || !self.lanes.are_full()
    }

    /// The movie of this sender cannot go on.
    fn fail(
        &mut self,
        link: &mut Link,
        (sender, number): (Input, u32),
        error: &Error,
        sound: Option<&mut Sound>,
    ) -> Result<()> {
        note!("media: {error}");
        self.tell(sender, CastMovie::Failed);
        // Before its first picture, a server can still turn the film, so Player hears the same as
        // about a code that the decoder does not know.
        let movie = self.movie.as_ref().filter(|m| m.number == number);
        let kind = match movie.is_some_and(Movie::could_be_turned_elsewhere) {
            true => Kind::VideoRefused,
            false => Kind::Failed,
        };
        if self.has(sender) {
            self.stop(sound);
        }
        link.send(&Message::new(number, kind, 0)).map(drop)
    }

    /// Controls count at once. Pictures and sound only get in line.
    fn accept(
        &mut self,
        m: Message,
        (sender, visible): (Input, bool),
        sound: Option<&mut Sound>,
        turn: Turn,
    ) -> Result<()> {
        match m.kind {
            Kind::Start => {
                // After a seek, the stream before has ended already, and the decoder waits for this one.
                match self.is_taken(sender) {
                    true => self.give_up(sound),
                    false => self.finish(sound),
                }
                if self.sender != sender {
                    self.decoder.trust();
                }
                self.sender = sender;
                if self.input.is_none() {
                    return Err(Error::other("the TV is in standby"));
                }
                if m.pts == i64::MIN {
                    return Err(ErrorKind::InvalidData.into());
                }
                // Playback can arrive before the phone selects Chromecast, and before the TV
                // shows a film in an app. Keep its clock at the requested position, with no
                // change to HDMI.
                let mut movie = Movie::new(m.number, m.pts, !visible);
                movie.from_cast = self.is_receiver(sender);
                movie.losses = match sender {
                    _ if movie.from_cast => Some(Losses::default()),
                    Input::APP if self.app_source == MovieSource::Player => Some(Losses::player()),
                    _ => None,
                };
                self.movie = Some(movie);
                self.tell(sender, CastMovie::Runs);
                return Ok(());
            }
            // A receiver can reject a picture before it can even send
            // its dimensions. Only its own current stream can end here.
            // Stale failure reports must not abort a later seek or title.
            Kind::Failed if self.is_receiver(sender) => {
                if self.has(sender)
                    && self
                        .movie
                        .as_ref()
                        .is_some_and(|movie| movie.number == m.number)
                {
                    if m.pts != 0 {
                        return Err(ErrorKind::InvalidData.into());
                    }
                    self.tell(sender, CastMovie::Failed);
                    self.stop(sound);
                }
                return Ok(());
            }
            Kind::Clock
            | Kind::Held
            | Kind::Failed
            | Kind::VideoDrained
            | Kind::VideoCredit
            | Kind::VideoTaken
            | Kind::VideoRefused
            | Kind::LeftOut
            | Kind::KeyExpired => {
                return Err(ErrorKind::InvalidData.into());
            }
            // The keys are those of the receiver, or of its Widevine part in a streaming app.
            _ if m.is_sealed && !self.is_receiver(sender) => {
                return Err(ErrorKind::Unsupported.into());
            }
            _ => {}
        }
        let is_its = |movie: &&mut Movie| movie.number == m.number && self.sender == sender;
        let Some(movie) = self.movie.as_mut().filter(is_its) else {
            // A late packet from before a seek or input change.
            return Ok(());
        };
        match Track::of(m.kind) {
            // The receiver throttles both streams against the clock. The lanes have their own
            // limit even if a sender ignores that.
            Some(track) => self.lanes.push(track, m)?,
            None if m.kind == Kind::Stop => self.finish(sound),
            None if m.kind == Kind::VideoCounts => {
                // Only a Web sink that understands this reply may get
                // one. Never inherit a subscription across Start or let
                // a second request reset a stream's counters.
                if sender != Input::APP
                    || self.app_source != MovieSource::Web
                    || m.pts != 0
                    || movie.losses.is_some()
                {
                    return Err(ErrorKind::InvalidData.into());
                }
                movie.losses = Some(Losses::web());
            }
            None if m.kind == Kind::VideoPlace => {
                if let Some(area) = m.area() {
                    movie.place.move_to(area, Instant::now());
                }
            }
            None => movie.pause(m.kind == Kind::Pause, sound, turn)?,
        }
        Ok(())
    }

    /// Bring the next picture or sound into its queue. The answer is false if it has to come again.
    fn put(&mut self, m: &mut Message, sound: Option<&mut Sound>, turn: Turn) -> Result<bool> {
        let movie = self.movie.as_mut().ok_or(ErrorKind::InvalidData)?;
        match m.kind {
            Kind::VideoShape if m.turned().is_some() => {
                if self.sender != Input::APP || self.app_source != MovieSource::Player {
                    return Err(ErrorKind::PermissionDenied.into());
                }
                let display = self.display.as_ref().ok_or(ErrorKind::NotConnected)?;
                movie.turn(display, m, &mut self.decoder)?;
            }
            Kind::VideoShape if movie.is_turned() => movie.turned_shape(m)?,
            Kind::VideoShape => match m.code() {
                Some(code) => {
                    movie.expect_pictures(code, m.first(), &mut self.decoder);
                    if m.is_sealed {
                        movie.protect();
                    }
                }
                None => match m.shape() {
                    Some(size) => movie.announce_shape(size),
                    None if self.sender == Input::APP && self.app_source == MovieSource::Player => {
                        movie.file_shape(m)?
                    }
                    None => return Err(ErrorKind::InvalidData.into()),
                },
            },
            Kind::VideoReady if movie.is_turned() => return Err(ErrorKind::InvalidData.into()),
            Kind::Picture if !movie.can_turn()? => return Ok(false),
            Kind::Picture => {
                if movie.is_turned() && !movie.is_writing() {
                    movie.check_turned(m)?;
                }
                // The line is ready if the decoder is.
                if movie.announce(&m.data) && !self.decoder.is_open() {
                    return Ok(false);
                }
                return movie.put(m, &mut self.decoder, sound, turn);
            }
            _ => return movie.put(m, &mut self.decoder, sound, turn),
        }
        Ok(true)
    }
}

/// Keep a pause or resume back until everything that has arrived is read. Only the last one counts,
/// and a movie that has ended meanwhile needs none. Each resume waits 80 ms for the first sound. The
/// page of AMC+ sends 250 pairs at once before it starts its film again, and the player would give up
/// on that start after 4 s without a clock.
fn last_pause(pause: &mut Option<Message>, m: Message) -> Option<Message> {
    if matches!(m.kind, Kind::Pause | Kind::Resume) {
        *pause = Some(m);
        return None;
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::cast::media::PICTURE;
    use lumo_line::cast::seal::KeyName;
    use lumo_line::cast::video::Code;
    use std::os::unix::net::UnixStream;

    fn connect(input: Option<Input>) -> (Player, Link) {
        let (a, b) = UnixStream::pair().unwrap();
        let mut player = Player::new(None);
        player.select(input, None);
        player.connect(MovieSource::Cast, Link::new(a).unwrap(), None, None);
        (player, Link::new(b).unwrap())
    }

    fn queued_on_hdmi() -> (Player, Link) {
        let (mut player, mut sender) = connect(Input::hdmi(5));
        let mut sound = Message::new(2, Kind::Sound, 0);
        sound.data = vec![0; 3840];
        sender.send(&Message::new(2, Kind::Start, 0)).unwrap();
        sender.send(&sound).unwrap();
        player.follow(None, None);
        assert_eq!(player.lanes.first(), Some(&sound));
        assert_eq!(sender.take().unwrap(), Some(Message::new(2, Kind::Held, 0)));
        (player, sender)
    }

    #[test]
    fn a_black_picture_gets_the_display_ready_until_the_receiver_has_a_movie() {
        let (mut player, mut sender) = connect(Some(Input::CAST));
        player.get_display_ready();
        let now = Instant::now();
        assert!(player.has_movie(now) && player.frame(now).is_none());
        // Nobody is there yet, and then something begins without pictures. The display stays ready
        // for those that can still come.
        player.follow(None, None);
        assert!(player.blank.is_some());
        sender.send(&Message::new(5, Kind::Start, 0)).unwrap();
        player.follow(None, None);
        assert!(player.blank.is_none() && player.has_movie(Instant::now()));
        assert!(!player.has_movie(Instant::now() + BETWEEN_MOVIES));
        // With a movie there is no need for the picture, not even with one that waits.
        player.get_display_ready();
        assert!(player.blank.is_none());
    }

    #[test]
    fn a_film_in_an_app_needs_no_black_picture() {
        let (mut player, _sender) = connect(Some(Input::APP));
        player.get_display_ready();
        assert!(player.blank.is_none() && !player.has_movie(Instant::now()));
        // Whoever had a film before, Chromecast gets it.
        player.sender = Input::APP;
        player.select(Some(Input::CAST), None);
        player.get_display_ready();
        assert!(player.blank.is_some());
        player.select(Some(Input::APP), None);
        assert!(player.blank.is_none() && !player.has_movie(Instant::now()));
    }

    #[test]
    fn a_display_that_gets_no_black_picture_goes_back_to_the_page() {
        let mut player = Player::new(None);
        player.select(Some(Input::CAST), None);
        player.get_display_ready();
        player.follow(Some(Input::CAST), None);
        assert!(player.blank.is_none() && !player.has_movie(Instant::now()));
        // And another input needs none.
        player.get_display_ready();
        player.select(Input::hdmi(5), None);
        assert!(player.blank.is_none() && !player.has_movie(Instant::now()));
    }

    /// Chromecast after a movie for the decoder, so long that none has followed.
    fn after_a_movie() -> (Player, Link) {
        let (mut player, sender) = connect(Some(Input::CAST));
        let mut movie = Movie::new(1, 0, false);
        movie.announce_shape([1920, 1080]);
        assert!(movie.announce(&[]));
        player.movie = Some(movie);
        player.finish(None);
        assert!(player.last.is_some());
        player.last = Instant::now().checked_sub(BETWEEN_MOVIES);
        (player, sender)
    }

    #[test]
    fn an_audio_only_track_has_the_same_short_keep_alive_as_a_movie() {
        let (mut player, mut sender) = connect(Some(Input::CAST));
        sender.send(&Message::new(3, Kind::Start, 0)).unwrap();
        player.follow(Some(Input::CAST), None);
        assert!(player.movie.is_some());
        player.finish(None);
        let ended = player.ended.unwrap();
        player.rest(None, ended + BETWEEN_MOVIES / 2);
        assert_eq!(player.ended, Some(ended));
        player.rest(None, ended + BETWEEN_MOVIES);
        assert_eq!(player.ended, None);
    }

    #[test]
    fn a_black_picture_follows_the_last_movie_once() {
        let (mut player, _sender) = after_a_movie();
        let now = Instant::now();
        assert!(player.has_movie(now) && player.frame(now).is_none());
        player.follow(None, None);
        assert!(player.blank.is_some() && player.has_movie(Instant::now()));
        // It ends here, because this computer has no such decoder.
        for _ in 0..2 {
            player.follow(Some(Input::CAST), None);
            assert!(player.blank.is_none() && !player.has_movie(Instant::now()));
        }
    }

    #[test]
    fn the_next_movie_comes_before_the_black_picture() {
        for is_late in [false, true] {
            let (mut player, mut sender) = after_a_movie();
            if is_late {
                player.follow(None, None);
                assert!(player.blank.is_some());
            }
            sender.send(&Message::new(2, Kind::Start, 0)).unwrap();
            player.follow(None, None);
            assert!(player.blank.is_none() && player.has(Input::CAST));
            // It had only sound, so the display is as large as before.
            sender.send(&Message::new(2, Kind::Stop, 0)).unwrap();
            player.follow(None, None);
            assert!(player.movie.is_none() && player.has_movie(Instant::now() + BETWEEN_MOVIES));
        }
    }

    #[test]
    fn no_black_picture_follows_a_movie_on_another_input_or_in_standby() {
        for input in [Input::hdmi(5), None] {
            let (mut player, _sender) = after_a_movie();
            player.select(input, None);
            player.follow(input, None);
            assert!(player.blank.is_none() && !player.has_movie(Instant::now()));
        }
        // Coming back, the display gets ready for movies anyway.
        let (mut player, _sender) = after_a_movie();
        player.select(Input::hdmi(5), None);
        player.select(Some(Input::CAST), None);
        player.get_display_ready();
        assert!(player.blank.is_some() && !player.is_large);
    }

    #[test]
    fn a_stop_or_seek_already_in_the_socket_cancels_old_sound_before_return() {
        for command in [Kind::Stop, Kind::Start] {
            let (mut player, mut sender) = queued_on_hdmi();
            let id = if command == Kind::Stop { 2 } else { 3 };
            sender.send(&Message::new(id, command, 0)).unwrap();
            player.select(Some(Input::CAST), None);
            player.follow(Some(Input::CAST), None);
            // There is no chip in this check. Trying the old Sound before
            // reading the command would have sent Failed for movie 2.
            assert!(sender.take().unwrap().is_none());
            assert!(player.lanes.is_empty());
            assert_eq!(player.movie.map(|m| m.number), (id == 3).then_some(3));
        }
        let (mut player, sender) = queued_on_hdmi();
        drop(sender);
        player.select(Some(Input::CAST), None);
        player.follow(Some(Input::CAST), None);
        assert!(player.movie.is_none() && player.cast.is_none() && player.lanes.is_empty());
    }

    #[test]
    fn a_return_keeps_the_clock_held_across_a_batch_before_stop() {
        let (mut player, mut sender) = queued_on_hdmi();
        for _ in 0..PER_LOOK {
            sender.send(&Message::new(1, Kind::Stop, 0)).unwrap();
        }
        sender.send(&Message::new(2, Kind::Stop, 0)).unwrap();
        player.select(Some(Input::CAST), None);
        player.follow(Some(Input::CAST), None);
        assert!(player.movie.as_ref().unwrap().away);
        assert_eq!(player.lanes.len(), 1);
        assert_eq!(player.pause_between_looks(HELD), PLAYING);
        player.follow(Some(Input::CAST), None);
        assert!(player.movie.is_none() && player.lanes.is_empty());
        while let Some(m) = sender.take().unwrap() {
            assert_eq!(m.kind, Kind::Held);
        }
    }

    #[test]
    fn continuous_commands_cannot_block_the_return_or_the_next_play() {
        let (mut player, mut sender) = queued_on_hdmi();
        player.select(Some(Input::CAST), None);
        let mut errors = 0;
        for _ in 0..RETURN_LOOKS {
            for _ in 0..PER_LOOK {
                sender.send(&Message::new(1, Kind::Stop, 0)).unwrap();
            }
            player.follow(Some(Input::CAST), None);
            while let Some(m) = sender.take().unwrap() {
                if m.kind == Kind::Failed {
                    assert_eq!(m.number, 2);
                    errors += 1;
                } else {
                    assert_eq!(m.kind, Kind::Held);
                }
            }
        }
        assert_eq!(errors, 1);
        assert!(player.movie.is_none() && player.lanes.is_empty());
        sender.send(&Message::new(3, Kind::Start, 0)).unwrap();
        sender.send(&Message::new(3, Kind::VideoReady, 0)).unwrap();
        player.follow(Some(Input::CAST), None);
        assert!(!player.movie.unwrap().held());
    }

    #[test]
    fn playback_waits_for_cast_to_be_visible_and_leaves_hdmi_immediately() {
        let (mut player, mut sender) = connect(Input::hdmi(5));
        sender.send(&Message::new(2, Kind::Start, 600_000)).unwrap();
        sender.send(&Message::new(2, Kind::VideoReady, 0)).unwrap();
        player.follow(Some(Input::CAST), None);
        assert_eq!(
            sender.take().unwrap(),
            Some(Message::new(2, Kind::Held, 600_000))
        );
        assert_eq!(player.lanes.len(), 1);
        player.select(Some(Input::CAST), None);
        player.follow(None, None);
        assert_eq!(player.lanes.len(), 1);
        player.follow(Some(Input::CAST), None);
        assert!(player.lanes.is_empty());
        assert!(!player.movie.as_ref().unwrap().held());

        player.select(Input::hdmi(5), None);
        assert!(player.movie.as_ref().unwrap().held());
        sender.send(&Message::new(2, Kind::Pause, 0)).unwrap();
        player.follow(None, None);
        player.select(Some(Input::CAST), None);
        player.follow(Some(Input::CAST), None);
        assert!(player.movie.as_ref().unwrap().held());
        sender.send(&Message::new(2, Kind::Resume, 0)).unwrap();
        player.follow(Some(Input::CAST), None);
        assert!(!player.movie.as_ref().unwrap().held());

        drop(sender);
        player.follow(Some(Input::CAST), None);
        assert!(player.movie.is_none());
        assert!(player.cast.is_none());
    }

    #[test]
    fn of_many_quick_pauses_only_the_last_one_counts() {
        let mut pause = None;
        for _ in 0..250 {
            for kind in [Kind::Resume, Kind::Pause] {
                assert!(last_pause(&mut pause, Message::new(2, kind, 0)).is_none());
            }
        }
        let start = || Message::new(3, Kind::Start, 0);
        assert_eq!(last_pause(&mut pause, start()), Some(start()));
        assert_eq!(pause, Some(Message::new(2, Kind::Pause, 0)));

        // It counts in the same look, and one of the movie before says nothing about the next.
        let (mut player, mut sender) = connect(Some(Input::CAST));
        for (number, kind) in [
            (2, Kind::Start),
            (2, Kind::Pause),
            (2, Kind::Resume),
            (2, Kind::Pause),
        ] {
            sender.send(&Message::new(number, kind, 0)).unwrap();
        }
        player.follow(Some(Input::CAST), None);
        assert!(player.movie.as_ref().unwrap().held());
        for (number, kind) in [(2, Kind::Resume), (2, Kind::Pause), (3, Kind::Start)] {
            sender.send(&Message::new(number, kind, 0)).unwrap();
        }
        player.follow(Some(Input::CAST), None);
        let movie = player.movie.as_ref().unwrap();
        assert!(movie.number == 3 && !movie.held());
    }

    #[test]
    fn a_page_that_moves_its_movie_neither_resumes_nor_pauses_it() {
        let (mut player, mut sender) = connect(Some(Input::CAST));
        sender.send(&Message::new(2, Kind::Start, 0)).unwrap();
        sender.send(&Message::new(2, Kind::VideoReady, 0)).unwrap();
        for (command, is_held) in [(Kind::Pause, true), (Kind::Resume, false)] {
            sender.send(&Message::new(2, command, 0)).unwrap();
            let area = [960, 540, 640, 360];
            sender.send(&Message::of_area(2, area)).unwrap();
            player.follow(Some(Input::CAST), None);
            assert_eq!(player.movie.as_ref().unwrap().held(), is_held);
        }
    }

    /// Everything that has come back, without the reports about the position.
    fn heard(link: &mut Link) -> Vec<(u32, Kind)> {
        let all = std::iter::from_fn(|| link.take().unwrap());
        let all = all.filter(|m| !matches!(m.kind, Kind::Held | Kind::Clock));
        all.map(|m| (m.number, m.kind)).collect()
    }

    #[test]
    fn only_player_with_a_way_to_the_screen_may_send_a_turned_film() {
        for (input, source, allow) in [
            (Input::CAST, MovieSource::Player, false),
            (Input::APP, MovieSource::Web, false),
            (Input::APP, MovieSource::Player, true),
        ] {
            let mut player = Player::new(None);
            player.sender = input;
            player.app_source = source;
            player.movie = Some(Movie::new(3, 0, false));
            let turned = |code| Message::of_rotated(3, 3, code, 90);
            let put = |player: &mut Player, mut m| player.put(&mut m, None, Turn::start());
            assert!(put(&mut player, turned(Code::H264)).is_err());
            player.display = Some(Display::new(Arc::new(|| {})));
            assert!(put(&mut player, turned(Code::H264).sealed()).is_err());
            assert!(put(&mut player, turned(Code::Hevc)).is_err());
            assert_eq!(put(&mut player, turned(Code::H264)).is_ok(), allow);
            if allow {
                assert!(put(&mut player, Message::of_code(3, Code::H264)).is_err());
                assert!(put(&mut player, Message::new(3, Kind::VideoReady, 0)).is_err());
            }
        }
    }

    #[test]
    fn a_film_that_cannot_be_turned_here_is_refused_so_that_a_server_can_do_it() -> Result<()> {
        let (a, b) = UnixStream::pair()?;
        let (link, mut feed) = (Link::new(a)?, Link::new(b)?);
        let display = Display::new(Arc::new(|| {}));
        let mut player = Player::new(None);
        let here = Some(Input::APP);
        player.select(here, None);
        player.connect(MovieSource::Player, link, None, None);
        player.display = Some(display.clone());
        let mut picture = Message::new(1, Kind::Picture, 0);
        picture.data = vec![0, 0, 1, 103];
        for m in [
            Message::new(1, Kind::Start, 0),
            Message::of_rotated(1, 1, Code::H264, 90),
            Message::of_shape(1, [1920, 1080]),
            picture,
        ] {
            feed.send(&m)?;
        }
        player.follow(here, None);
        assert_eq!(heard(&mut feed), []);
        let status = crate::graphics::Status {
            visit: Some(display.current().unwrap().0),
            phase: Some("unavailable"),
            ..Default::default()
        };
        display.report(status.visit.unwrap(), status, false);
        player.follow(here, None);
        assert_eq!(heard(&mut feed), [(1, Kind::VideoRefused)]);
        assert!(player.movie.is_none() && display.current().is_none());
        Ok(())
    }

    #[test]
    fn only_player_can_send_a_film_shape_and_only_once_before_avc() {
        for (input, source, code) in [
            (Input::CAST, MovieSource::Cast, Code::H264),
            (Input::APP, MovieSource::Web, Code::H264),
            (Input::APP, MovieSource::Player, Code::Hevc),
            (Input::APP, MovieSource::Player, Code::H264),
        ] {
            let mut player = Player::new(None);
            player.sender = input;
            player.app_source = source;
            player.movie = Some(Movie::new(4, 0, false));
            let mut hinted = lumo_line::player::FilmRate::Cinema.shape(4, [1920, 1080]);
            let mut send = |m: &mut Message| player.put(m, None, Turn::start());
            assert!(send(&mut hinted).is_err());
            assert!(send(&mut Message::of_code(4, code)).unwrap());
            let supported = source == MovieSource::Player && code == Code::H264;
            assert_eq!(send(&mut hinted).is_ok(), supported);
            assert!(send(&mut Message::of_shape(4, [640, 480])).unwrap());
            assert!(send(&mut hinted).is_err());
        }
    }

    #[test]
    fn a_streaming_app_has_the_receivers_player_and_its_keys() {
        let mut player = Player::new(None);
        let (a, b) = UnixStream::pair().unwrap();
        player.connect(MovieSource::Streaming, Link::new(a).unwrap(), None, None);
        player.select(Some(Input::APP), None);
        let mut app = Link::new(b).unwrap();
        app.send(&Message::new(1, Kind::Start, 0)).unwrap();
        player.follow(Some(Input::APP), None);
        let movie = player.movie.as_ref().unwrap();
        assert!(movie.from_cast && movie.losses.is_some() && player.has(Input::APP));
        // It can refuse its own film, and the connection stays for the next one.
        app.send(&Message::new(1, Kind::Failed, 0)).unwrap();
        player.follow(Some(Input::APP), None);
        assert!(player.movie.is_none());
        app.send(&Message::new(2, Kind::Start, 0)).unwrap();
        player.follow(Some(Input::APP), None);
        assert!(player.has(Input::APP) && player.cast_event().is_none());
        app.send(&Message::of_code(2, Code::H264).sealed()).unwrap();
        player.follow(Some(Input::APP), None);
        assert!(player.has(Input::APP));
    }

    #[test]
    fn loss_reports_belong_to_the_connection_and_never_reach_an_older_web_app() {
        let (mut player, mut cast) = connect(Some(Input::APP));
        for source in [MovieSource::Web, MovieSource::Player, MovieSource::Web] {
            let (a, b) = UnixStream::pair().unwrap();
            player.connect(source, Link::new(a).unwrap(), None, None);
            let mut app = Link::new(b).unwrap();
            for number in [1, 2] {
                app.send(&Message::new(number, Kind::Start, 0)).unwrap();
                player.follow(Some(Input::APP), None);
                assert!(player.has(Input::APP));
                let movie = player.movie.as_mut().unwrap();
                assert_eq!(movie.number, number);
                assert_eq!(movie.losses.is_some(), source == MovieSource::Player);
                if let Some(counts) = &mut movie.losses {
                    counts.look(0, true);
                    assert_eq!(counts.news(0), Some(0));
                }
            }
            drop(app);
            player.follow(Some(Input::APP), None);
        }
        cast.send(&Message::new(1, Kind::Start, 0)).unwrap();
        player.follow(None, None);
        assert!(player.has(Input::CAST));
        let counts = player.movie.as_mut().unwrap().losses.as_mut().unwrap();
        counts.look(0, true);
        assert_eq!(counts.news(0), None);
        counts.look(5, true);
        assert_eq!(counts.news(0), Some(5));
    }

    #[test]
    fn only_a_web_sink_can_ask_for_both_counts_and_only_for_one_start() {
        let (mut player, _cast) = connect(Some(Input::APP));
        let (a, b) = UnixStream::pair().unwrap();
        player.connect(MovieSource::Web, Link::new(a).unwrap(), None, None);
        let mut app = Link::new(b).unwrap();
        let ask = |number| Message::new(number, Kind::VideoCounts, 0);
        for message in [Message::new(1, Kind::Start, 0), ask(1)] {
            app.send(&message).unwrap();
        }
        player.follow(Some(Input::APP), None);
        let movie = player.movie.as_mut().unwrap();
        let counts = movie.losses.as_mut().unwrap();
        counts.look(70, false); // pre-roll on a seek
        assert_eq!(counts.report(1, 0, || 0), None);
        for (late, backlog, shown, omitted) in [(70, 0, 1, 0), (70, 0, 9, 0), (72, 1, 9, 3)] {
            counts.look(late, true);
            let report = counts.report(1, backlog, || shown).unwrap();
            assert_eq!(counts.report(1, backlog, || shown), None);
            let link = player.app.as_mut().unwrap();
            assert!(link.send(&report).unwrap());
            let answer =
                std::iter::from_fn(|| app.take().unwrap()).find(|m| m.kind == Kind::VideoCounts);
            assert_eq!(answer.as_ref(), Some(&report));
            assert_eq!(
                report,
                Message::new(1, Kind::VideoCounts, (i64::from(shown) << 32) | omitted)
            );
        }
        let accept =
            |p: &mut Player, message| p.accept(message, (Input::APP, true), None, Turn::start());
        assert!(accept(&mut player, ask(1)).is_err());
        for message in [Message::new(2, Kind::Start, 0), ask(1)] {
            app.send(&message).unwrap();
        }
        player.follow(Some(Input::APP), None);
        assert!(player.movie.as_ref().unwrap().losses.is_none());
        assert!(accept(&mut player, Message::new(2, Kind::VideoCounts, 1)).is_err());
        accept(&mut player, ask(2)).unwrap();
        assert_eq!(
            player
                .movie
                .as_mut()
                .unwrap()
                .losses
                .as_mut()
                .unwrap()
                .report(2, 0, || 1),
            Some(Message::new(2, Kind::VideoCounts, 1 << 32))
        );
        let (a, _b) = UnixStream::pair().unwrap();
        player.connect(MovieSource::Player, Link::new(a).unwrap(), None, None);
        accept(&mut player, Message::new(3, Kind::Start, 0)).unwrap();
        assert!(accept(&mut player, ask(3)).is_err());
        player
            .accept(
                Message::new(4, Kind::Start, 0),
                (Input::CAST, false),
                None,
                Turn::start(),
            )
            .unwrap();
        assert!(
            player
                .accept(ask(4), (Input::CAST, false), None, Turn::start())
                .is_err()
        );
    }

    /// A player with a movie of the receiver on the screen, and the connection of an app.
    fn with_app() -> (Player, Link, Link) {
        let (mut player, mut cast) = connect(Some(Input::CAST));
        let (a, b) = UnixStream::pair().unwrap();
        player.connect(MovieSource::Web, Link::new(a).unwrap(), None, None);
        cast.send(&Message::new(2, Kind::Start, 0)).unwrap();
        player.follow(Some(Input::CAST), None);
        assert!(player.has(Input::CAST) && !player.has_film(Instant::now()));
        (player, cast, Link::new(b).unwrap())
    }

    #[test]
    fn a_seek_or_the_next_movie_of_the_same_sender_takes_the_decoder_from_nobody() {
        let (mut player, mut cast, _app) = with_app();
        assert!(player.is_taken(Input::APP) && !player.is_taken(Input::CAST));
        cast.send(&Message::new(2, Kind::Stop, 0)).unwrap();
        player.follow(Some(Input::CAST), None);
        assert!(player.movie.is_none());
        assert!(!player.is_taken(Input::APP) && !player.is_taken(Input::CAST));
        cast.send(&Message::new(3, Kind::Start, 5_000)).unwrap();
        player.follow(Some(Input::CAST), None);
        assert!(player.has(Input::CAST) && heard(&mut cast).is_empty());
    }

    #[test]
    fn a_film_in_an_app_comes_before_a_movie_of_the_receiver() {
        let (mut player, mut cast, mut app) = with_app();
        // Two senders can have the same number.
        app.send(&Message::new(2, Kind::Start, 5_000)).unwrap();
        player.follow(Some(Input::CAST), None);
        assert_eq!(heard(&mut cast), [(2, Kind::Failed)]);
        assert!(player.has_film(Instant::now()) && player.movie.as_ref().unwrap().away);
        player.select(Some(Input::APP), None);
        player.follow(Some(Input::APP), None);
        assert!(!player.movie.as_ref().unwrap().away);

        // The receiver cannot end the film, and its next movie waits.
        cast.send(&Message::new(2, Kind::Stop, 0)).unwrap();
        cast.send(&Message::new(3, Kind::Start, 0)).unwrap();
        player.follow(Some(Input::APP), None);
        assert!(player.has(Input::APP) && heard(&mut app).is_empty());
        app.send(&Message::new(2, Kind::Stop, 0)).unwrap();
        player.follow(Some(Input::APP), None);
        assert!(player.has(Input::CAST) && heard(&mut cast).is_empty());
        assert_eq!(player.movie.as_ref().unwrap().number, 3);
    }

    #[test]
    fn a_film_without_a_picture_says_nothing_about_a_movie_of_the_receiver() {
        let (mut player, mut cast, mut app) = with_app();
        app.send(&Message::new(3, Kind::Start, 0)).unwrap();
        player.follow(Some(Input::APP), None);
        // As if the decoder had been open for two seconds without a picture.
        player.decoder.distrust(3, false);
        app.send(&Message::new(4, Kind::Start, 0)).unwrap();
        player.follow(Some(Input::APP), None);
        assert!(player.decoder.check(3).is_err());
        // The receiver counts its movies by itself, and this is its own third one.
        app.send(&Message::new(4, Kind::Stop, 0)).unwrap();
        cast.send(&Message::new(3, Kind::Start, 0)).unwrap();
        player.follow(Some(Input::CAST), None);
        assert!(player.has(Input::CAST));
        assert!(player.decoder.check(3).is_ok());
    }

    #[test]
    fn an_app_keeps_the_screen_between_two_films_but_not_after_its_end() {
        let (mut player, mut cast, mut app) = with_app();
        for number in [1, 2] {
            app.send(&Message::new(number, Kind::Start, 0)).unwrap();
            player.follow(None, None);
            let now = Instant::now();
            assert!(player.has_film(now));
            app.send(&Message::new(number, Kind::Stop, 0)).unwrap();
            player.follow(None, None);
            assert!(player.has_film(now + BETWEEN_FILMS / 2));
        }
        let now = Instant::now();
        assert!(!player.has_film(now + BETWEEN_FILMS));
        // Without the app there is nothing to wait for.
        app.send(&Message::new(3, Kind::Start, 0)).unwrap();
        player.follow(None, None);
        assert!(player.has_film(now));
        drop(app);
        player.follow(None, None);
        assert!(!player.has_film(now) && player.movie.is_none());
        // Now the receiver can have the decoder again.
        cast.send(&Message::new(4, Kind::Start, 0)).unwrap();
        player.follow(Some(Input::CAST), None);
        assert!(player.has(Input::CAST));
    }

    #[test]
    fn standby_ends_the_film_of_an_app() {
        let (mut player, _cast, mut app) = with_app();
        app.send(&Message::new(1, Kind::Start, 0)).unwrap();
        player.follow(None, None);
        player.select(None, None);
        assert!(player.movie.is_none());
        app.send(&Message::new(2, Kind::Start, 0)).unwrap();
        player.follow(None, None);
        assert_eq!(heard(&mut app), [(2, Kind::Failed)]);
    }

    #[test]
    fn hidden_sound_waits_until_a_seek_stop_or_standby_discards_it() {
        let (mut player, mut sender) = connect(Some(Input::CAST));
        let mut sound = Message::new(4, Kind::Sound, 0);
        sound.data = vec![0; 3840];
        sender.send(&Message::new(4, Kind::Start, 0)).unwrap();
        sender.send(&sound).unwrap();
        player.follow(None, None);
        assert_eq!(player.lanes.first(), Some(&sound));
        assert_eq!(sender.take().unwrap(), Some(Message::new(4, Kind::Held, 0)));
        sender.send(&Message::new(5, Kind::Start, 900_000)).unwrap();
        sender.send(&sound).unwrap();
        sender.send(&Message::new(4, Kind::Stop, 0)).unwrap();
        player.follow(None, None);
        assert!(player.lanes.is_empty());
        assert_eq!(
            sender.take().unwrap(),
            Some(Message::new(5, Kind::Held, 900_000))
        );
        sound.number = 5;
        sender.send(&sound).unwrap();
        sender.send(&Message::new(5, Kind::Stop, 0)).unwrap();
        player.follow(None, None);
        assert!(player.movie.is_none());
        assert!(player.lanes.is_empty());
        sender.send(&Message::new(6, Kind::Start, 0)).unwrap();
        player.follow(None, None);
        player.select(None, None);
        assert!(player.movie.is_none());
        assert!(player.lanes.is_empty());
    }

    /// A movie of this number has started on Chromecast. Gives what the base answers to the
    /// messages after that.
    fn answers(number: u32, messages: Vec<Message>) -> (Player, Link, Vec<(u32, Kind)>) {
        let (mut player, mut sender) = connect(Some(Input::CAST));
        sender.send(&Message::new(number, Kind::Start, 0)).unwrap();
        for message in messages {
            sender.send(&message).unwrap();
        }
        player.follow(Some(Input::CAST), None);
        let answers = std::iter::from_fn(|| sender.take().unwrap());
        let answers = answers.map(|m| (m.number, m.kind)).collect();
        (player, sender, answers)
    }

    #[test]
    fn a_local_rejection_ends_only_the_matching_cast_stream() {
        let failed = |number| Message::new(number, Kind::Failed, 0);
        let (mut player, mut cast, replies) = answers(6, vec![failed(6), failed(6)]);
        assert!(player.movie.is_none() && replies.is_empty());
        assert_eq!(player.cast_event(), Some(CastMovie::Failed));
        assert_eq!(player.cast_event(), None);
        for m in [Message::new(7, Kind::Start, 0), failed(6)] {
            cast.send(&m).unwrap();
        }
        player.follow(Some(Input::CAST), None);
        assert!(player.has(Input::CAST));
        assert_eq!(player.cast_event(), Some(CastMovie::Runs));
        cast.send(&Message::new(7, Kind::Stop, 0)).unwrap();
        cast.send(&failed(7)).unwrap();
        player.follow(Some(Input::CAST), None);
        assert_eq!(player.cast_event(), None);
        let (mut hidden, mut cast) = queued_on_hdmi();
        let number = hidden.movie.as_ref().unwrap().number;
        assert_eq!(hidden.cast_event(), Some(CastMovie::Runs));
        cast.send(&failed(number)).unwrap();
        hidden.follow(Input::hdmi(5), None);
        assert!(hidden.movie.is_none());
        assert_eq!(hidden.cast_event(), Some(CastMovie::Failed));
        assert_eq!(hidden.cast_event(), None);
    }

    #[test]
    fn a_cast_waits_only_for_pictures_that_the_receiver_has_promised() {
        let (mut film, mut cast, _) = answers(5, vec![Message::of_code(5, Code::Hevc)]);
        assert_eq!(film.cast_event(), Some(CastMovie::Waits));
        assert_eq!(film.cast_event(), None);
        for (input, heard) in [
            (Input::hdmi(5), None),
            (Some(Input::CAST), Some(CastMovie::Waits)),
        ] {
            film.select(input, None);
            film.follow(input, None);
            assert_eq!(film.cast_event(), heard);
        }
        cast.send(&Message::new(5, Kind::Stop, 0)).unwrap();
        film.follow(Some(Input::CAST), None);
        assert_eq!(film.cast_event(), Some(CastMovie::Ended));
        let (mut music, _, _) = answers(6, vec![]);
        assert_eq!(music.cast_event(), Some(CastMovie::Runs));
        assert_eq!(music.cast_event(), None);
    }

    #[test]
    fn a_failed_second_cast_on_hdmi_cannot_leave_a_start_pending() {
        // A failure can reach the worker either before or after it
        // reports Start to the main loop. The input can still be HDMI.
        for separate in [false, true] {
            let input = Input::hdmi(5);
            let (mut player, mut cast) = connect(input);
            cast.send(&Message::new(7, Kind::Start, 0)).unwrap();
            if separate {
                player.follow(input, None);
                assert_eq!(player.cast_event(), Some(CastMovie::Runs));
            }
            cast.send(&Message::new(7, Kind::Failed, 0)).unwrap();
            player.follow(input, None);
            assert_eq!(player.cast_event(), Some(CastMovie::Failed));
            assert_eq!(player.cast_event(), None);
            assert!(player.movie.is_none());
            cast.send(&Message::new(8, Kind::Start, 0)).unwrap();
            cast.send(&Message::new(7, Kind::Failed, 0)).unwrap();
            player.follow(input, None);
            assert_eq!(player.cast_event(), Some(CastMovie::Runs));
        }
    }

    #[test]
    fn cast_outcome_distinguishes_a_terminal_error_from_a_fallback() {
        let (mut failed, _, _) = answers(5, vec![Message::new(5, Kind::VideoEnd, 0)]);
        assert_eq!(failed.cast_event(), Some(CastMovie::Failed));
        assert_eq!(failed.cast_event(), None);
        let mut picture = Message::new(6, Kind::Picture, 0);
        picture.data = vec![0, 0, 1, 9];
        let (mut fallback, _, answer) =
            answers(6, vec![Message::of_shape(6, [1080, 1920]), picture]);
        assert_eq!(answer, [(6, Kind::VideoRefused)]);
        // The player has not decoded anything yet.
        assert_eq!(fallback.cast_event(), Some(CastMovie::Waits));
        fallback.tell(Input::APP, CastMovie::Failed);
        assert_eq!(fallback.cast_event(), None);
        fallback.tell(Input::CAST, CastMovie::Failed);
        fallback.select(Input::hdmi(5), None);
        assert_eq!(fallback.cast_event(), None);
    }

    #[test]
    fn the_base_rejects_wrong_direction_messages() {
        for (number, kind) in [
            (1, Kind::Clock),
            (2, Kind::Failed),
            (3, Kind::Held),
            (4, Kind::VideoDrained),
            (5, Kind::VideoCredit),
            (6, Kind::VideoTaken),
            (7, Kind::VideoRefused),
            (10, Kind::LeftOut),
            // No pictures came before this, or no length is in it.
            (8, Kind::VideoEnd),
            (9, Kind::VideoShape),
        ] {
            let (player, _, answers) = answers(number, vec![Message::new(number, kind, 1080)]);
            assert_eq!(answers, [(number, Kind::Failed)], "{kind:?}");
            assert!(player.movie.is_none());
        }
    }

    #[test]
    fn a_protected_movie_that_the_decoder_refuses_ends_and_an_app_has_none() {
        let mut picture = Message::new(3, Kind::Picture, 0);
        picture.data = vec![0, 0, 1, 9];
        // Already its clear start is not for the player.
        let code = Message::of_code(3, Code::H264).sealed();
        let (mut player, mut sender, first) = answers(3, vec![code, picture]);
        assert!(first.is_empty() && player.movie.as_ref().unwrap().is_for_decoder());
        player.follow(Some(Input::CAST), None);
        assert_eq!(heard(&mut sender), [(3, Kind::Failed)]);
        assert!(player.movie.is_none());

        let (mut player, _cast, mut app) = with_app();
        player.select(Some(Input::APP), None);
        app.send(&Message::new(3, Kind::Start, 0)).unwrap();
        app.send(&Message::of_code(3, Code::H264).sealed()).unwrap();
        player.follow(Some(Input::APP), None);
        assert_eq!(heard(&mut app), [(3, Kind::Failed)]);
        assert!(!player.has(Input::APP));
    }

    #[test]
    fn nobody_tells_the_base_that_the_time_of_a_key_is_over() {
        let key = KeyName::new(b"key").unwrap();
        let (player, _, answers) = answers(3, vec![Message::of_key(3, key)]);
        assert_eq!(answers, [(3, Kind::Failed)]);
        assert!(player.movie.is_none());
    }

    #[test]
    fn an_upright_movie_from_a_phone_goes_to_the_player_at_once() {
        let mut picture = Message::new(3, Kind::Picture, 0);
        picture.data = vec![0, 0, 1, 9];
        let (player, _, answers) = answers(3, vec![Message::of_shape(3, [1080, 1920]), picture]);
        assert_eq!(answers, [(3, Kind::VideoRefused)]);
        // The display never waited for it.
        assert!(player.movie.is_some() && !player.has_movie(Instant::now()));
    }

    #[test]
    fn a_refused_movie_goes_on_with_the_pictures_of_the_player() {
        let picture = |pts| {
            let mut picture = Message::new(3, Kind::Picture, pts);
            picture.data = vec![0, 0, 1, 9];
            picture
        };
        // This computer has no such decoder, so it refuses, and only once.
        let messages = vec![
            Message::of_shape(3, [1280, 720]),
            picture(0),
            picture(40_000),
        ];
        let (mut player, mut sender, answers) = answers(3, messages);
        // The display hears about the movie before the decoder has a look at it.
        let now = Instant::now();
        assert!(answers.is_empty() && player.has_movie(now) && player.frame(now).is_none());
        player.follow(Some(Input::CAST), None);
        let kinds: Vec<_> = std::iter::from_fn(|| sender.take().unwrap()).collect();
        assert!(matches!(kinds.as_slice(), [m] if m.kind == Kind::VideoRefused));
        assert!(player.movie.is_some() && !player.has_movie(now));
        // What was on its way does no harm. Then the player has its own first picture.
        for message in [
            picture(80_000),
            Message::new(3, Kind::VideoEnd, 120_000),
            Message::new(3, Kind::VideoReady, 0),
        ] {
            sender.send(&message).unwrap();
        }
        player.follow(Some(Input::CAST), None);
        // One reply lets the player show that picture while the clock still waits.
        let replies: Vec<_> = std::iter::from_fn(|| sender.take().unwrap()).collect();
        assert!(matches!(replies.as_slice(), [m] if (m.kind, m.pts) == (Kind::Held, 0)));
        assert!(player.movie.as_ref().is_some_and(|movie| !movie.held()));
        assert_eq!(player.pause_between_looks(HELD), PLAYING);
    }

    #[test]
    fn another_code_is_refused_once_and_what_was_on_its_way_does_no_harm() {
        for (code, size) in [
            (Code::Hevc, [3840, 2160]),
            (Code::Vp9, [3840, 2160]),
            (Code::Vp8, [1280, 720]),
        ] {
            let picture = |pts| {
                let mut picture = Message::new(5, Kind::Picture, pts);
                picture.data = vec![0x82; 9];
                picture
            };
            let messages = vec![
                Message::of_code(5, code),
                Message::of_shape(5, size),
                picture(0),
                picture(33_333),
                Message::new(5, Kind::VideoEnd, 66_667),
            ];
            let (mut player, mut sender, answers) = answers(5, messages);
            assert!(answers.is_empty() && player.has_movie(Instant::now()));
            player.follow(Some(Input::CAST), None);
            let kinds: Vec<_> = std::iter::from_fn(|| sender.take().unwrap()).collect();
            assert!(matches!(kinds.as_slice(), [m] if m.kind == Kind::VideoRefused));
            assert!(player.frame(Instant::now()).is_none() && player.movie.is_some());
            assert_eq!(player.cast_event(), Some(CastMovie::Failed), "{code:?}");
            player.follow(Some(Input::CAST), None);
            assert_eq!(player.cast_event(), None);
        }
        // A code from a newer program.
        let unknown = Message::new(6, Kind::VideoShape, 4);
        assert_eq!(answers(6, vec![unknown]).2, [(6, Kind::Failed)]);
    }

    #[test]
    fn a_page_can_move_a_waiting_movie_as_often_as_it_likes() {
        let (mut player, mut sender) = queued_on_hdmi();
        for step in 0..2 * lanes::MOST {
            let area = [step as i16, 0, 960, 540];
            sender.send(&Message::of_area(2, area)).unwrap();
            sender.flush().unwrap();
            player.follow(None, None);
        }
        // Only the sound waits.
        assert_eq!((player.lanes.len(), player.movie.is_some()), (1, true));
    }

    #[test]
    fn pictures_wait_with_the_sound_while_another_input_is_there() {
        let (mut player, mut sender) = connect(Input::hdmi(5));
        sender.send(&Message::new(1, Kind::Start, 0)).unwrap();
        sender.send(&Message::of_shape(1, [1280, 720])).unwrap();
        let mut picture = Message::new(1, Kind::Picture, 0);
        picture.data = vec![1; PICTURE];
        for _ in 0..lanes::MOST_BYTES / PICTURE {
            sender.send(&picture).unwrap();
            for _ in 0..512 {
                sender.flush().unwrap();
                player.follow(None, None);
            }
        }
        assert_eq!(player.lanes.len(), 4);
        // Nobody shows it yet, but the display knows that it comes with the input.
        let now = Instant::now();
        assert!(player.frame(now).is_none() && player.has_movie(now));
        // Nobody asked the decoder yet.
        while let Some(m) = sender.take().unwrap() {
            assert_eq!(m.kind, Kind::Held);
        }
        // A receiver that ignores the clock cannot fill the memory.
        sender.send(&picture).unwrap();
        for _ in 0..512 {
            sender.flush().unwrap();
            player.follow(None, None);
        }
        assert!(player.movie.is_none() && player.lanes.is_empty());
    }
}
