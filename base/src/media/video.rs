// SPDX-License-Identifier: GPL-2.0-or-later
//! One movie in the TV's own video decoder, and its way to the display.
//!
//! The decoder belongs to the sound and video processor. It reads the compressed pictures from
//! the queue in `feed` by itself and hands the finished ones to the picture processor, which shows
//! each when its time comes, below every layer of ours. So no picture ever passes through this
//! program again.
//!
//! `Decoder` opens a `Video` for the first movie, with an input from `demux`. That exists as soon as
//! the decoder is open, so that every error after that closes it again. Every step of opening goes
//! into the log before it begins, see `Turn::step`. If the decoder refuses, the player decodes an
//! H.264 movie itself, and any other one ends.
//!
//! The decoder has a core for each `Code`, which wants to hear other numbers, see `Numbers`. Only
//! one of them can be open.
//!
//! A seek ends one stream and begins another. The display forgets a movie when the decoder stops, and
//! covers the next one until it has found out everything about it again. So the decoder is only
//! emptied after a stream, and the same movie goes on in the same `Video`, with the last picture on
//! the screen until the next one comes. If nothing follows, `Decoder::close` ends that.
//!
//! Another movie gets a newly opened decoder. Reusing a decoder across titles with a lower
//! frame rate has put pictures on screen in the wrong order for up to six seconds.
//!
//! A movie in Dolby Vision needs another way of working, and the second queue in `description`.
use super::demux::{Demux, Status};
use super::description::Descriptions;
use super::feed::Feed;
use super::orders::Orders;
use super::pictures::{HEADER, Place, TIMES};
use super::sealed::Sealed;
use super::{Turn, call};
use crate::chip::Chip;
use crate::note;
use lumo_line::cast::seal::Opener;
use lumo_line::cast::video::Code;
use std::io::{Error, ErrorKind, Result};
use std::sync::Arc;
use std::thread::sleep;
use std::time::Duration;

/// The main decoder.
const MAIN: u32 = 0;
/// How the decoder answers: done, or that it is still busy with starting again.
const DONE: u32 = 1;
const BUSY: u32 = 2;
/// How long to wait before the next look at something that takes the decoder a few milliseconds.
const AGAIN: Duration = Duration::from_millis(5);
/// A picture comes out of the decoder only after all that it needs, at most 16 of them. This is
/// enough of any movie to begin.
const BACKLOG: u32 = 17;
/// Web can send a second of pictures ahead even before the clock
/// starts. Allow that at 60 fps plus one backlog for preroll and
/// reordering. Never scan the whole time list on a late first look.
pub(super) const OPENING_TIMES: u32 = 60 + BACKLOG;
/// How long to wait until the sealed side of the processor has decrypted the picture that it has begun. It
/// does not begin another one after a movie, so this is far more than it needs. Without the decoder
/// before, the next movie only begins half a second later.
const ONE_PICTURE: Duration = Duration::from_millis(500);
/// How many movies in a row may stay without a picture after another one in the same decoder. One can
/// be odd itself, but then it is that way of going on.
const LOST: u32 = 2;
/// The words of the decoder's record about its way of working. Two of them say whether it treats
/// pictures of every size alike: the last byte of the one, and for 4K the other. The first byte of
/// one more says whether each picture has a description.
const WAY: usize = 8;
const ALIKE: usize = 2;
const ALIKE_IN_4K: usize = 4;
const DESCRIBED: usize = 5;

/// What a movie sends into the decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Form {
    pub code: Code,
    /// Whether the decoder has to wait for a description of each picture, for Dolby Vision.
    pub is_described: bool,
}

/// An ordinary movie.
impl From<Code> for Form {
    fn from(code: Code) -> Self {
        Self {
            code,
            is_described: false,
        }
    }
}

/// What the decoder wants to hear about a code. The numbers are its own, and nearly every call has
/// another one for the same code. All of them were tried on a TV, only those for VP8 are read from
/// its program so far.
struct Numbers {
    /// In `AVCore_OpenVideo`: the core.
    core: u32,
    /// In `AVCore_StartVideo`.
    start: u32,
    /// For the driver in `demux`, and in `AVCore_AttachVideo`: where the pictures come from.
    input: u32,
    source: u32,
    /// In the second `AVCore_SetVideoFeedMode`: how they come.
    feed: u32,
    /// In `AVCore_PTSOrder`, see `pictures::Order`.
    order: u32,
    /// So many pictures can be in the decoder before it has to give one back.
    backlog: u32,
}

impl Numbers {
    fn of(code: Code) -> Self {
        match code {
            Code::H264 => Self {
                core: 1,
                start: 0,
                input: 0,
                source: 0,
                feed: 3,
                order: 0,
                backlog: BACKLOG,
            },
            Code::Hevc => Self {
                core: 2,
                start: 14,
                input: 2,
                source: 0xff,
                feed: 1,
                order: 1,
                backlog: BACKLOG,
            },
            // No picture waits for a later one. Two can be in work.
            Code::Vp9 => Self {
                core: 3,
                start: 15,
                input: 0,
                source: 0,
                feed: 3,
                order: 0,
                backlog: 2,
            },
            // The last picture waits until the next one is finished.
            Code::Vp8 => Self {
                core: 1,
                start: 10,
                input: 0,
                source: 0,
                feed: 3,
                order: 0,
                backlog: 2,
            },
        }
    }
}

/// Ask the decoder for something, and again while it is busy with starting again.
pub(super) fn ask(chip: &Chip, name: &'static str, values: &[u32], turn: Turn) -> Result<()> {
    turn.step(name, || {
        loop {
            match call(chip, name, values)?.values().first() {
                Some(&DONE) => return Ok(()),
                Some(&BUSY) if turn.check().is_ok() => sleep(AGAIN),
                answer => return Err(Error::other(format!("{name} answers {answer:x?}"))),
            }
        }
    })
}

/// Fallback only. A 60 Hz line is even for 30 fps, but 24 and 25 fps
/// films need the 48 and 50 Hz lines. Preserve those rates and use
/// the full ceiling for divisors of 60 to avoid unnecessary switches.
fn mode(code: Code, (size, measured): Nature) -> Nature {
    let rate = match (code, measured) {
        (Code::H264, 10 | 12 | 15 | 30) => code.rate(size).map(u32::from).unwrap_or(measured),
        _ => measured,
    };
    (size, rate)
}

/// The stream can go on in another size at any key picture. Let the decoder lay out its memory
/// alike for all of them, and take a rate below 60 as half of the usual one of the screen, so that
/// the display has nothing to change. `picture::movie` does the same for the display. After a start
/// in the middle of a movie, the decoder then also leaves out what is older than the clock instead
/// of showing it quickly.
///
/// This only counts before the start. HEVC cannot do without: its rows with 10 bits per color
/// would be too short for the display, which then shows torn pictures.
///
/// With `is_described`, the decoder waits for the description of each picture and hands both on
/// together, until it is stopped. A new size in 4K then comes with a gap. Whether the descriptions
/// would stay with their pictures without one has not been tried.
fn treat_all_alike(chip: &Chip, is_described: bool, turn: Turn) -> Result<()> {
    let record = chip.shared(WAY)?;
    let place = [MAIN, record.address(), 4 * WAY as u32];
    ask(chip, "AVCore_VideoGetDecMode", &place, turn)?;
    record.set(ALIKE, record.get(ALIKE) & 0x00ff_ffff | 1 << 24);
    record.set(ALIKE_IN_4K, u32::from(!is_described));
    let others = record.get(DESCRIBED) & 0xffff_ff00;
    record.set(DESCRIBED, others | u32::from(is_described));
    ask(chip, "AVCore_VideoSetDecMode", &place, turn)
}

/// How large the pictures of a movie are, and how many come per second.
pub(super) type Nature = ([u16; 2], u32);

/// The way to the TV's decoder. It lasts as long as the base.
pub(super) struct Decoder {
    chip: Option<Arc<Chip>>,
    /// What the driver of the input has answered to the first movie. This counts for every later
    /// one of the same receiver: they would ask for the same.
    demux: Option<Result<Arc<Demux>>>,
    /// The first stream of a movie that went in without a picture coming out.
    useless: Option<u32>,
    /// The last movie has left it: open, empty, and with its last picture still on the screen. The
    /// number is that of its first stream. The black picture has none.
    spare: Option<(Video, Option<u32>)>,
    /// How many movies in a row had no picture after another one in the same `Video`. From `LOST` on
    /// every movie gets a newly opened one.
    lost: u32,
    /// The pictures and the sound of a protected movie that wait for the sealed side of the processor.
    /// It keeps some memory, so it comes with the first such movie and stays.
    sealed: Option<Sealed>,
    /// The way to the program that has the keys, until `sealed` takes it.
    opener: Option<Opener>,
}

impl Decoder {
    /// Without a chip, it refuses every movie.
    pub fn new(chip: Option<Arc<Chip>>) -> Self {
        Self {
            chip,
            demux: None,
            useless: None,
            spare: None,
            lost: 0,
            sealed: None,
            opener: None,
        }
    }

    /// One without a chip that has the ring of orders already.
    #[cfg(test)]
    pub fn sealing(sealed: Sealed) -> Self {
        Self {
            sealed: Some(sealed),
            ..Self::new(None)
        }
    }

    /// Another run of the receiver has a program of its own for the keys of protected movies.
    pub fn ask_through(&mut self, opener: Opener) {
        self.opener = Some(opener);
    }

    /// What a protected movie needs beside the decoder.
    pub fn sealed(&mut self) -> Result<&mut Sealed> {
        if self.sealed.is_none() {
            let memory = self.chip()?.shared(Orders::WORDS)?;
            self.sealed = Some(Sealed::new(Orders::new(memory)));
        }
        let sealed = self.sealed.as_mut().unwrap();
        sealed.connect(&mut self.opener);
        Ok(sealed)
    }

    /// Whether something waits for the sealed side, or it still has to answer.
    pub fn is_sealing(&self) -> bool {
        self.sealed.as_ref().is_some_and(Sealed::is_busy)
    }

    /// The sound closes, see `Sealed::leave_sound`.
    pub fn leave_sound(&mut self) {
        if let Some(sealed) = &mut self.sealed {
            sealed.leave_sound();
        }
    }

    /// Whether another sound may open. This can wait for the frame that the sealed side has begun.
    pub fn is_sound_free(&mut self) -> bool {
        (self.sealed.as_mut()).is_none_or(|sealed| sealed.is_sound_free(ONE_PICTURE))
    }

    pub fn chip(&self) -> Result<Arc<Chip>> {
        let no_chip = || Error::new(ErrorKind::NotFound, "there is no decoder");
        self.chip.clone().ok_or_else(no_chip)
    }

    /// No picture came out of the movie that began with the stream `first`. That took the viewer two
    /// seconds, and would do so again after every seek in it. It says nothing about any other movie.
    /// If the decoder had shown one before, going on after that can be to blame as well, so this one
    /// may try a newly opened decoder.
    pub fn distrust(&mut self, first: u32, had_another: bool) {
        match had_another {
            true => self.lost += 1,
            false => self.useless = Some(first),
        }
    }

    /// Whether to try the movie that began with the stream `first`.
    pub fn check(&self, first: u32) -> Result<()> {
        match self.useless == Some(first) {
            true => Err(Error::other("it had no picture before")),
            false => Ok(()),
        }
    }

    /// A movie has a picture after another one in the same `Video`.
    pub fn went_on(&mut self) {
        self.lost = 0;
    }

    fn can_go_on(&self) -> bool {
        self.lost < LOST
    }

    /// The streams come from somebody else now, who counts them in another way: a new connection does
    /// so from the start, and an app and the receiver each for itself. A driver that was late once can
    /// answer now, too.
    pub fn trust(&mut self) {
        self.close();
        self.useless = None;
        self.demux.take_if(|demux| demux.is_err());
    }

    /// False if `open` would refuse every movie. What `check` refuses is only one of them.
    pub fn is_there(&self) -> bool {
        self.chip.is_some() && !matches!(self.demux, Some(Err(_)))
    }

    /// A stream is over, and the movie that began with the stream `first` can go on at once. Its clock
    /// is held already. `size` is what its last pictures were made for.
    pub fn keep(&mut self, mut video: Video, size: Option<[u16; 2]>, first: Option<u32>) {
        // The rate can have changed together with the size.
        video.nature.take_if(|(first, _)| Some(*first) != size);
        // The orders have to go before the queue is empty.
        if !self.come_to_rest(ONE_PICTURE) || !self.can_go_on() {
            return;
        }
        match video.empty(Turn::start()) {
            Ok(true) => self.spare = Some((video, first)),
            Ok(false) => {}
            Err(error) => note!("media: {error}"),
        }
    }

    /// The next pictures are of the movie that began with the stream `first`. To close the decoder
    /// after another one takes a moment, and the first of them is still on its way.
    pub fn expect(&mut self, first: u32) {
        self.spare.take_if(|(_, last)| *last != Some(first));
    }

    /// Retire all orders now. A late reply still holds the queues
    /// until it arrives, but belongs only to the departing stream.
    pub fn finish_orders(&mut self) {
        self.come_to_rest(Duration::ZERO);
    }

    /// Nothing has followed.
    pub fn close(&mut self) {
        self.finish_orders();
        self.spare = None;
    }

    /// Forget what waits of a protected movie. The answer is whether the sealed side is done with it
    /// after so much time at most. Until then it can still write into the queue, which would also
    /// spoil a movie that is not protected.
    fn come_to_rest(&mut self, time: Duration) -> bool {
        (self.sealed.as_mut()).is_none_or(|sealed| sealed.come_to_rest(time))
    }

    /// Whether the next movie goes on after the last one.
    pub fn is_open(&self) -> bool {
        self.spare.is_some()
    }

    /// This takes most of a second, unless the decoder is still open after the same movie. The first
    /// one also starts the driver of the input, so both have a turn of their own.
    pub fn open(&mut self, form: Form, first: Option<u32>) -> Result<Video> {
        // The sound of this movie can wait there already, and stays.
        let sealed = self.sealed.as_mut();
        if !sealed.is_none_or(|sealed| sealed.are_pictures_free(ONE_PICTURE)) {
            return Err(Error::other("the sealed side is still at the movie before"));
        }
        let is_its = |(video, last): &mut (Video, _)| video.form == form && *last == first;
        if let Some((video, _)) = self.spare.take_if(is_its) {
            return Ok(video);
        }
        self.spare = None;
        let chip = self.chip()?;
        let demux = (self.demux).get_or_insert_with(|| Demux::open(&chip, Turn::start()));
        let demux = (demux.as_ref()).map_err(|error| Error::other(error.to_string()))?;
        Video::open(chip, demux.clone(), form, Turn::start())
    }
}

pub(super) struct Video {
    chip: Arc<Chip>,
    demux: Arc<Demux>,
    form: Form,
    handle: Option<u32>,
    // Both exist from the last steps of opening on.
    feed: Option<Feed>,
    status: Option<Status>,
    /// Only for a movie in Dolby Vision.
    descriptions: Option<Descriptions>,
    started: bool,
    is_paused: bool,
    is_ending: bool,
    /// Whether another movie was in it before this one.
    had_another: bool,
    /// Surplus handoffs observed at the start of this timeline.
    extra: u32,
    /// What the decoder has heard about the movie, and whether the display has shown it.
    nature: Option<Nature>,
    was_seen: bool,
}

impl Video {
    /// Whether the picture processor works out the light of each picture, for Dolby Vision.
    pub fn is_described(&self) -> bool {
        self.form.is_described
    }

    fn open(chip: Arc<Chip>, demux: Arc<Demux>, form: Form, turn: Turn) -> Result<Self> {
        let Form { code, is_described } = form;
        let numbers = Numbers::of(code);
        // Feed it from memory. The second time below, with its input, it hears more about that.
        let open = || {
            ask(&chip, "AVCore_SetVideoFeedMode", &[MAIN, 0, 1], turn)?;
            ask(&chip, "AVCore_OpenVideo", &[MAIN, 0, 1, numbers.core], turn)
        };
        if let Err(error) = open() {
            // A base that ended in the middle of a movie has left the decoder open.
            note!("media: {error}, so close it first");
            let _ = call(&chip, "AVCore_StopVideo", &[MAIN]);
            ask(&chip, "AVCore_CloseVideo", &[MAIN], turn)?;
            open()?;
        }
        let mut video = Self {
            chip,
            demux,
            form,
            handle: None,
            feed: None,
            status: None,
            descriptions: None,
            started: false,
            is_paused: false,
            is_ending: false,
            had_another: false,
            extra: 0,
            nature: None,
            was_seen: false,
        };
        let handle = turn.step("take a video input", || video.demux.take(numbers.input))?;
        video.handle = Some(handle);
        let chip = &video.chip;
        let place = [MAIN, 1, numbers.source, handle];
        ask(chip, "AVCore_AttachVideo", &place, turn)?;
        let place = turn.step("AVCore_ConfigureVideoInput", || {
            call(chip, "AVCore_ConfigureVideoInput", &[MAIN])
        })?;
        if place.values() != [DONE, HEADER, 0, TIMES] {
            return Err(Error::other("the video input is in another place"));
        }
        // This empties the list, so it comes before anybody looks at it.
        let mode = [MAIN, 0, numbers.feed];
        ask(chip, "AVCore_SetVideoFeedMode", &mode, turn)?;
        // The stream itself says how large its pictures are, and it can change that.
        turn.step("AVCore_PTSOrder", || {
            call(chip, "AVCore_PTSOrder", &[MAIN, numbers.order])
        })?;
        // The usual speed.
        ask(chip, "AVCore_SetVideoTrickMode", &[MAIN, 0], turn)?;
        // VP9 keeps its own way in any case. It would only lose pictures in 4K.
        if code != Code::Vp9 {
            treat_all_alike(chip, is_described, turn)?;
        }
        let descriptions = match is_described {
            true => Some(Descriptions::open(chip, turn)?),
            false => None,
        };
        let status = turn.step("AVCore_GetVideoShareInfoAddr", || Status::open(chip))?;
        let feed = turn.step("map the video queue", || Feed::open(code))?;
        video.descriptions = descriptions;
        video.status = Some(status);
        video.feed = Some(feed);
        Ok(video)
    }

    /// One picture with its time, for VP9 one whole message from the net. The answer is false if
    /// the queue has no room for it now, or if only a part of it is there, see `is_writing`. It has
    /// to come again then.
    pub fn put(&mut self, data: &mut Vec<u8>, ticks: u64) -> Result<bool> {
        if self.is_ending {
            return Err(ErrorKind::InvalidData.into());
        }
        // Of a picture that goes on, the queue for its light has everything.
        if !self.is_writing()
            && let Some(descriptions) = &mut self.descriptions
            && !descriptions.take(data, ticks)?
        {
            return Ok(false);
        }
        let decoded = self.decoded();
        let feed = self.feed.as_mut().ok_or(ErrorKind::NotConnected)?;
        feed.put(data, ticks, decoded)
    }

    /// Write one picture of a protected movie where the decoder does not look. Nothing if there is no
    /// room for it now, or if only a part of it is there. It has to come again then.
    pub fn write(&mut self, data: &mut Vec<u8>) -> Result<Option<Place>> {
        if self.is_ending || self.descriptions.is_some() {
            return Err(ErrorKind::InvalidData.into());
        }
        self.feed_mut()?.write(data)
    }

    /// The oldest picture from `write` is clear now, and the decoder gets it.
    pub fn publish(&mut self, place: Place, ticks: u64) -> Result<()> {
        self.feed_mut()?.publish(place, ticks)
    }

    /// The first and the last address of the queue as our processor counts them.
    pub fn queue(&mut self) -> Result<[u32; 2]> {
        self.feed_mut()?.queue()
    }

    /// Whether the last picture is only partly in the queue. It can go on at once.
    pub fn is_writing(&self) -> bool {
        self.feed.as_ref().is_some_and(Feed::is_writing)
    }

    /// So many pictures come per second now. A decoder that does not find that in the stream itself
    /// hears it from here, and the display then has to find out about the movie again.
    pub fn set_rate(&mut self, rate: u32) {
        let has_started = self.started;
        if let Some(feed) = &mut self.feed
            && feed.set_rate(rate, has_started)
        {
            self.nature = None;
        }
    }

    /// Raising a measured rate can actually lower the decoder limit
    /// (30 uses 60, for example). Only raise the effective limit.
    pub fn raise(&mut self, nature: Nature, turn: Turn) -> Result<()> {
        if let Some((_, old)) = self.nature
            && mode(self.form.code, nature).1 > old
        {
            self.describe(nature, turn)?;
        }
        Ok(())
    }

    /// Supply the initial fallback before play or revise a known rate.
    pub fn describe(&mut self, nature: Nature, turn: Turn) -> Result<()> {
        let nature = mode(self.form.code, nature);
        if self.nature == Some(nature) {
            return Ok(());
        }
        (self.nature, self.was_seen) = (None, false);
        let ([width, height], rate) = nature;
        let mode = [MAIN, width.into(), height.into(), 0, rate, 1, 0, 0, 0, 0];
        ask(&self.chip, "AVCore_SetVideoMode", &mode, turn)?;
        self.nature = Some(nature);
        Ok(())
    }

    /// The display shows this movie.
    pub fn mark_seen(&mut self) {
        self.was_seen = true;
    }

    /// Whether the display has shown a movie of the same nature from this decoder, so that it takes
    /// a new picture like any other one.
    pub fn goes_on(&self) -> bool {
        self.was_seen && self.nature.is_some()
    }

    /// Called just until the first status report of this timeline.
    /// Keep readiness and the decoder's own counters independent of
    /// the number of pictures we can attribute to this film.
    pub fn has_picture(&mut self) -> Result<bool> {
        let status = self.status()?;
        let shown = status.shown();
        if shown == 0 {
            return Ok(false);
        }
        if self.had_another
            && let Some(Feed::Pictures(list)) = &self.feed
            && let Some(ms) = status.last()
        {
            let extra = list.opening_surplus(shown, ms, OPENING_TIMES);
            if status.shown() == shown {
                self.extra = extra;
            }
        }
        Ok(true)
    }

    /// The count attributable to this timeline and the original reading.
    pub fn shown(&self) -> [u32; 2] {
        let raw = self.status.as_ref().map_or(0, Status::shown);
        [raw.saturating_sub(self.extra), raw]
    }

    pub fn had_another(&self) -> bool {
        self.had_another
    }

    /// Throw away everything that nobody has seen, and get ready for a movie with other times. The
    /// picture on the screen stays. The clock has to be held. The answer is false if only a new
    /// start can help: a decoder that does not know the stream yet refuses this and keeps all.
    fn empty(&mut self, turn: Turn) -> Result<bool> {
        self.report();
        if !self.started {
            return Ok(false);
        }
        // Without a new picture since the last time there is nothing to wait for either. But the
        // description of one that still waits is there already, and must not stay for the next one.
        let has_description = (self.descriptions.as_ref()).is_some_and(|it| !it.is_at_start());
        if has_description || !self.feed()?.is_at_start() {
            let answer = turn.step("AVCore_FlushVideo", || {
                call(&self.chip, "AVCore_FlushVideo", &[MAIN])
            })?;
            if answer.values().first() != Some(&DONE) {
                return Ok(false);
            }
            while !self.feed()?.is_at_start() {
                turn.check()?;
                sleep(AGAIN);
            }
            if let Some(descriptions) = &mut self.descriptions {
                descriptions.restart();
            }
        }
        if std::mem::take(&mut self.is_ending) {
            // Otherwise the end of the next movie would be no news.
            ask(&self.chip, "AVCore_NotifyVideoEOS", &[MAIN, 0], turn)?;
        }
        if let (Some(feed), Some(status)) = (&mut self.feed, &mut self.status) {
            feed.restart();
            status.restart();
        }
        self.extra = 0;
        self.had_another = true;
        Ok(true)
    }

    /// No picture comes after this. The decoder finishes a picture only when something comes
    /// after it. It puts that into the queue itself, or `feed` does. The answer is false if there is
    /// no room for that now.
    pub fn end(&mut self, turn: Turn) -> Result<bool> {
        if self.is_ending {
            return Err(ErrorKind::InvalidData.into());
        }
        if !self.feed.as_mut().ok_or(ErrorKind::NotConnected)?.end()? {
            return Ok(false);
        }
        self.is_ending = true;
        self.finish(turn)?;
        Ok(true)
    }

    fn finish(&self, turn: Turn) -> Result<()> {
        if self.started && self.is_ending {
            ask(&self.chip, "AVCore_NotifyVideoEOS", &[MAIN, 1], turn)?;
        }
        Ok(())
    }

    /// Say how it goes. Nothing about the movie itself is in this.
    pub fn report(&self) {
        let Some(status) = &self.status else { return };
        let [written, taken] = self.counts();
        let [shown, raw] = self.shown();
        note!(
            "media: {written} pictures, {taken} taken, {} decoded, {shown} shown, {} left out, the last {} ms early, {raw} raw",
            status.decoded(),
            status.left_out(),
            status.early()
        );
        if self.is_ending
            && let Some(Feed::Stream(stream)) = &self.feed
            && let Some((old, end)) = stream.seek_end()
        {
            let last = status.last();
            let waiting = status.waiting();
            note!(
                "media: VP9 seek: {old} before target, last {last:?} of {end} ms, {waiting} waiting"
            );
        }
        match self.feed.as_ref().map_or(0, Feed::left_out) {
            0 => {}
            count => note!("media: {count} that only show an earlier one again are missing"),
        }
    }

    /// How many pictures of the movie the decoder has not shown, because their time was over or
    /// because they only show an earlier one again.
    pub fn left_out(&self) -> u32 {
        let late = self.status.as_ref().map_or(0, Status::left_out);
        let repeats = self.feed.as_ref().map_or(0, Feed::left_out);
        late.wrapping_add(repeats)
    }

    fn feed(&self) -> Result<&Feed> {
        (self.feed.as_ref()).ok_or_else(|| ErrorKind::NotConnected.into())
    }

    fn feed_mut(&mut self) -> Result<&mut Feed> {
        (self.feed.as_mut()).ok_or_else(|| ErrorKind::NotConnected.into())
    }

    fn decoded(&self) -> u32 {
        self.status.as_ref().map_or(0, Status::decoded)
    }

    /// What the decoder counts.
    pub fn status(&self) -> Result<&Status> {
        (self.status.as_ref()).ok_or_else(|| ErrorKind::NotConnected.into())
    }

    /// How many pictures the decoder has got, and how many of them have come out of it.
    pub fn counts(&self) -> [u32; 2] {
        (self.feed.as_ref()).map_or([0; 2], |feed| feed.counts(self.decoded()))
    }

    /// VP9 counts one input for each visible picture. A completed decode can
    /// still be waiting for the display. The other formats can count fields
    /// or hidden frames, so use their own accounting for finished inputs.
    pub fn end_counts(&self) -> [u32; 2] {
        let [written, mut done] = self.counts();
        if let (Some(Feed::Stream(stream)), Some(status)) = (&self.feed, &self.status) {
            let reported = status.shown().saturating_add(status.left_out());
            done = stream.end_count(done, reported, || {
                if status.waiting() == 0 {
                    status.last()
                } else {
                    None
                }
            });
        }
        [written, done]
    }

    /// How many pictures the decoder has got, and how many of them it is done with, also of those that
    /// nobody sees.
    pub fn work(&self) -> [u32; 2] {
        (self.feed.as_ref()).map_or([0; 2], |feed| feed.work(self.decoded()))
    }

    /// Whether the decoder has finished more than the first `count` pictures that went in.
    pub fn is_past(&self, count: u32) -> bool {
        (self.feed.as_ref()).is_some_and(|feed| feed.is_past(count, self.decoded()))
    }

    /// Whether the decoder has all that it can ask for before its first picture comes out.
    pub fn has_enough(&self) -> bool {
        let [written, taken] = self.counts();
        self.is_ending || written.wrapping_sub(taken) >= BACKLOG
    }

    /// Whether the decoder has handed on nothing of what the clock has passed by now. It always
    /// keeps some pictures back that wait for others, and in a slow series of pictures these can
    /// be old.
    pub fn is_late(&self, ticks: u64) -> bool {
        let count = Numbers::of(self.form.code).backlog;
        let decoded = self.decoded();
        (self.feed.as_ref()).is_some_and(|feed| feed.are_late(decoded, count, ticks))
    }

    /// Begin with the first picture, or go on after `pause`. The clock decides what is shown. A
    /// decoder that goes on with another movie has begun already.
    pub fn play(&mut self, turn: Turn) -> Result<()> {
        if !self.started {
            let start = [MAIN, Numbers::of(self.form.code).start, 0];
            ask(&self.chip, "AVCore_StartVideo", &start, turn)?;
            self.started = true;
            self.finish(turn)?;
        } else if self.is_paused {
            ask(&self.chip, "AVCore_ResumeVideo", &[MAIN], turn)?;
        }
        self.is_paused = false;
        Ok(())
    }

    /// Keep the picture that is on the screen. The clock has to be held already.
    pub fn pause(&mut self, turn: Turn) -> Result<()> {
        if self.started && !self.is_paused {
            ask(&self.chip, "AVCore_PauseVideo", &[MAIN], turn)?;
            self.is_paused = true;
        }
        Ok(())
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        // `empty` has said it already.
        if self.counts() != [0; 2] {
            self.report();
        }
        // All of this must still happen when a late answer has ended the movie, so every step
        // has its own turn. The other processor must not read what the next movie writes.
        self.feed = None;
        self.descriptions = None;
        let is_over = match self.started {
            true => ask(&self.chip, "AVCore_StopVideo", &[MAIN], Turn::start()),
            // Only a stop ends the waiting for descriptions, and the next movie may have none.
            false if self.form.is_described => treat_all_alike(&self.chip, false, Turn::start()),
            false => Ok(()),
        };
        if let Err(error) = is_over {
            note!("media: {error}");
        }
        match ask(&self.chip, "AVCore_CloseVideo", &[MAIN], Turn::start()) {
            // The input can still be in use then. The next movie asks for another one.
            Err(error) => note!("media: {error}"),
            Ok(()) => {
                if let Some(handle) = self.handle
                    && let Err(error) = self.demux.release(handle)
                {
                    note!("media: giving the video input back: {error}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h264_without_timing_preserves_an_even_cadence() {
        let size = [1280, 720];
        for rate in [24, 25, 30, 48, 50, 60] {
            let expected = if rate == 30 { 60 } else { rate };
            assert_eq!(mode(Code::H264, (size, rate)), (size, expected));
            for code in [Code::Hevc, Code::Vp8, Code::Vp9] {
                assert_eq!(mode(code, (size, rate)), (size, rate));
            }
        }
    }

    #[test]
    fn an_odd_movie_gets_no_second_try_and_the_next_one_its_own() {
        let mut decoder = Decoder::new(None);
        decoder.distrust(5, false);
        assert!(decoder.check(5).is_err() && decoder.check(5).is_err());
        assert!(decoder.check(7).is_ok());
        // Then the next odd one counts.
        decoder.distrust(7, false);
        assert!(decoder.check(7).is_err());
        // Another receiver counts from the start again.
        decoder.trust();
        assert!(decoder.check(5).is_ok() && decoder.check(7).is_ok());
    }

    #[test]
    fn going_on_after_another_movie_ends_only_if_it_fails_again_and_again() {
        let mut decoder = Decoder::new(None);
        // The movie can be odd, or the way to it. So it may try another decoder.
        decoder.distrust(5, true);
        assert!(decoder.check(5).is_ok() && decoder.can_go_on());
        decoder.went_on();
        decoder.distrust(6, true);
        assert!(decoder.can_go_on());
        decoder.distrust(7, true);
        assert!(!decoder.can_go_on());
    }
}
