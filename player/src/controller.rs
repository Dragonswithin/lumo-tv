// SPDX-License-Identifier: GPL-2.0-or-later
//! One film, driven by Base's display clock. No waiting on server,
//! file or socket here. The transport carries out events in order.
mod delivered;
#[cfg(test)]
mod tests;

use crate::feed::DecoderLimit;
use crate::library::{Medium, Moment, Title};
use crate::pages::{Selection, Start};
use crate::playback::{Event, Playback, instant};
use crate::subtitles::Subtitles;
use crate::words;
use delivered::Delivered;
use lumo_line::cast::media::{Kind, Message};
use lumo_line::player::format::{Format, Way};
use lumo_line::player::{Content, Film, News, Order, State};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const REVEAL: Duration = Duration::from_millis(50);
const AHEAD: Duration = Duration::from_secs(1);
const REPORT: Duration = Duration::from_secs(10);
// A minute of actual playback separates two independent delivery losses.
// Reconnecting to the same broken segment must still have an end.
const RENEW_AFTER: Duration = Duration::from_secs(60);
// Leave time for a failed delivery followed by one conversion. A
// steady stream of Held messages must not hide an abandoned film.
const STUCK: Duration = Duration::from_secs(30);
const FAILED: &str = "The film stopped. Try playing it again.";
/// The TV's decoder has refused the original and what the server made of it.
const REFUSED: &str = "This TV cannot show the picture of this film. Another try will not help.";
const SHORT: &str = "The film ended early. Try playing it again.";
const TIMEOUT: &str = "The film stopped responding. Check the server and try again.";

struct Refit {
    at: i64,
    size: [u16; 2],
    later: Option<i64>,
}

impl Refit {
    fn due(&mut self, pts: i64, from: Duration) -> bool {
        if pts < self.at {
            return false;
        }
        // A reference picture can precede the picture at the cut in
        // decode order. Allow for millisecond Matroska timestamps.
        // If conversion omitted that instant, change on passing the
        // first later reference. Never buffer or reorder picture data.
        if from >= instant(self.at) || pts.abs_diff(self.at) <= 1_000 {
            return true;
        }
        let first = self.later.get_or_insert(pts);
        pts > *first
    }
}

struct Stream {
    number: u32,
    from: Duration,
    direct: bool,
    converted: bool,
    sent: bool,
    ready: bool,
    /// Latest accepted display clock, including time spent draining the decoder.
    clock: Option<Duration>,
    end: Option<Duration>,
    dropped: Option<u64>,
    refit: Option<Refit>,
    delivered: Delivered,
}

impl Stream {
    fn new(number: u32, from: Duration, converted: bool) -> Self {
        Self {
            number,
            from,
            converted,
            direct: false,
            sent: false,
            ready: false,
            clock: None,
            end: None,
            dropped: None,
            refit: None,
            delivered: Delivered::default(),
        }
    }
}

pub struct Controller {
    title: Start,
    film: Film,
    stream: Stream,
    change: Option<DecoderLimit>,
    playback_until_retry: Duration,
    events: VecDeque<Event>,
    paused: bool,
    done: bool,
    last_sent: Option<u32>,
    /// Count every order of this visit, even across films.
    taken: u64,
    /// Position of the most recent picture confirmed by the base.
    confirmed: Duration,
    dropped: Option<u64>,
    /// The server has heard the start of this delivery.
    reported: bool,
    /// Position last sent as paused. A final clock can arrive after the key.
    paused_at: Option<Duration>,
    after_seek: bool,
    progress: Instant,
    report: Instant,
    subtitles: Subtitles,
    // Kept only for this title so Off then On can restore the same track.
    caption_track: Option<u32>,
    next_caption: Option<Duration>,
    reads: u64,
    held: bool,
    text_ready: bool,
    lines: Vec<String>,
    /// The base has yet to hear of a new format. The next clock says it, so that a jump stays one line.
    is_format_new: bool,
}

impl Controller {
    pub fn new(title: Start, number: u32, taken: u64, now: Instant) -> Self {
        let item = &title.title.item;
        let tracks =
            title.title.tracks.iter().filter(|track| {
                track.medium == Medium::Subtitles && words::obstacle(track).is_empty()
            });
        // Those that the server draws come last, because the film starts again for them.
        let caption_track = tracks
            .clone()
            .find(|track| Some(track.number) == title.selected.subtitles)
            .or_else(|| tracks.min_by_key(|track| (track.is_drawn, !track.is_usual)))
            .map(|track| track.number);
        let is_drawn = title.title.drawn(title.selected.subtitles).is_some();
        let film = Film {
            state: State::Opening,
            title: words::cut(&item.name, 64),
            about: words::cut(
                &words::list([
                    item.show.clone(),
                    Some(words::number(item)),
                    item.year.map(|n| n.to_string()),
                ]),
                64,
            ),
            position: title.from,
            length: (!item.length.is_zero()).then_some(item.length),
            taken,
            captions: caption_track
                .filter(|_| is_drawn || title.selected.subtitles.is_none())
                .map(|_| is_drawn),
            kind: Content::Film,
            item: 0,
            video: item.kind == crate::library::Kind::Video,
            // Direct files seek in place. Jellyfin can reopen a stream at the target.
            seekable: !item.length.is_zero(),
            next: None,
            art: String::new(),
            skips: title.title.skips.clone(),
            format: None,
        };
        let mut this = Self {
            film,
            stream: Stream::new(number, title.from, false),
            change: None,
            playback_until_retry: Duration::ZERO,
            events: VecDeque::new(),
            paused: false,
            done: false,
            last_sent: None,
            taken,
            confirmed: title.title.item.position,
            dropped: Some(0),
            reported: false,
            paused_at: None,
            after_seek: false,
            progress: now,
            report: now + REPORT,
            subtitles: Subtitles::default(),
            caption_track,
            next_caption: None,
            reads: 0,
            held: false,
            text_ready: false,
            lines: vec![],
            is_format_new: false,
            title,
        };
        this.tell();
        this.open();
        this.request_text();
        this
    }

    /// What the decoder gets, and what the title says about its way there.
    fn format(&self) -> Option<Format> {
        let mut format = self.stream.delivered.format;
        if format == Format::default() {
            return None;
        }
        let title = &self.title.title;
        let mut sounds = title.tracks.iter().filter(|t| t.medium == Medium::Sound);
        let sound = match self.title.selected.sound {
            Some(number) => sounds.find(|t| t.number == number),
            None => sounds.find(|t| t.is_usual),
        };
        let is_same = sound.is_none_or(|track| track.is_original);
        if format.sound.is_some() && format.channels.is_none() && !self.stream.converted {
            // Sound for more than six speakers has parts whose places only the file names.
            let count = sound.filter(|_| is_same).map(|track| track.channels);
            format.channels = count.and_then(|n| u8::try_from(n).ok()).filter(|n| *n != 0);
        }
        format.way = match () {
            () if self.stream.converted => Some(Way::Converted),
            // Its sound is missing, so it does not play as it is.
            () if title.only_picture => None,
            () if is_same => Some(Way::Original),
            () => Some(Way::NewSound),
        };
        Some(format)
    }

    fn tell(&mut self) {
        self.is_format_new = false;
        self.events
            .push_back(Event::Tell(News::Film(self.film.clone())));
    }

    fn open(&mut self) {
        self.events.push_back(Event::Open {
            number: self.stream.number,
            wish: self.title.wish(),
            convert: self.stream.converted,
        });
    }

    fn request_text(&mut self) {
        self.subtitles = Subtitles::default();
        let drawn = self.title.title.drawn(self.title.selected.subtitles);
        self.text_ready = drawn.is_some() || self.title.selected.subtitles.is_none();
        self.film.captions = self
            .caption_track
            .filter(|_| self.text_ready)
            .map(|_| drawn.is_some());
        self.clear_text();
        if drawn.is_some() {
            self.caption_track = drawn;
        } else if let Some(track) = self.title.selected.subtitles {
            if self.title.title.tracks.iter().any(|t| {
                t.number == track && t.medium == Medium::Subtitles && words::obstacle(t).is_empty()
            }) {
                self.caption_track = Some(track);
            }
            self.events.push_back(Event::Captions {
                id: self.id().into(),
                track,
            });
        }
    }

    fn clear_text(&mut self) {
        self.next_caption = Some(Duration::ZERO);
        if !self.lines.is_empty() {
            self.lines.clear();
            self.events.push_back(Event::Tell(News::Subtitle(vec![])));
        }
    }

    fn show_text(&mut self) {
        if self.stream.clock.is_none() || self.next_caption.is_none_or(|at| at > self.confirmed) {
            return;
        }
        let (lines, next) = self.subtitles.at(self.confirmed);
        self.next_caption = next;
        if self.lines != lines {
            self.lines = lines.clone();
            self.events.push_back(Event::Tell(News::Subtitle(lines)));
        }
    }

    fn save(&mut self, moment: Moment) {
        self.paused_at = (moment == Moment::Paused).then_some(self.confirmed);
        self.events.push_back(Event::Save(moment, self.confirmed));
    }

    fn progress(&mut self, now: Instant) {
        if self.reported {
            self.save(if self.paused {
                Moment::Paused
            } else {
                Moment::Plays
            });
        }
        self.report = now + REPORT;
    }

    fn control(&mut self, kind: Kind) {
        if self.stream.sent {
            self.events
                .push_back(Event::Wire(Message::new(self.number(), kind, 0)));
        }
    }

    fn finish(&mut self, finished: bool, why: Option<&str>) {
        if self.done {
            return;
        }
        self.done = true;
        if let Some(number) = self.last_sent {
            self.events
                .push_back(Event::Wire(Message::new(number, Kind::Stop, 0)));
        }
        self.clear_text();
        if self.reported {
            self.save(Moment::Ends);
        }
        self.events
            .push_back(Event::Tell(News::Nothing(why.map(String::from))));
        self.events.push_back(Event::Over {
            id: self.id().into(),
            position: self.confirmed,
            finished,
        });
    }

    fn jump(&mut self, to: Duration, reopen: bool, convert: bool, now: Instant) {
        let Some(number) = self.number().checked_add(1) else {
            self.fail(FAILED);
            return;
        };
        let to = self
            .film
            .length
            .map_or(to, |length| to.min(length.saturating_sub(REVEAL)));
        let keep = self.stream.direct && !reopen;
        // Hold the old movie until a fresh Start arrives. An intervening
        // Stop would throw away the decoder on a same-file jump.
        self.control(Kind::Pause);
        self.clear_text();
        self.title.from = to;
        // A refusal or a cancelled seek may never have shown anything.
        if self.stream.clock.is_some() || self.stream.dropped.is_some() {
            self.dropped = self.dropped();
        }
        let delivered = std::mem::take(&mut self.stream.delivered);
        self.stream = Stream::new(number, to, convert || self.stream.converted);
        if keep {
            self.stream.delivered = delivered.moved();
        } else {
            self.film.format = None;
        }
        self.film.position = to;
        self.film.state = State::Opening;
        self.progress = now;
        self.after_seek = true;
        self.tell();
        if keep {
            self.stream.direct = true;
            self.events.push_back(Event::Seek { number, to });
        } else {
            if self.reported {
                self.save(Moment::Ends);
            }
            self.reported = false;
            self.open();
        }
    }

    // A read error and a clean but premature end share one retry.
    // File ranges have a separate retry in the HTTP client.
    fn recover_stream(&mut self, now: Instant, failed: &'static str) {
        if !self.playback_until_retry.is_zero() || self.stream.direct {
            self.fail(failed);
            return;
        }
        self.playback_until_retry = RENEW_AFTER;
        self.jump(self.restart_from(), true, false, now);
    }

    fn restart_from(&self) -> Duration {
        if self.stream.clock.is_some() {
            self.confirmed
        } else {
            self.stream.from
        }
    }

    /// The decoder can keep reporting its clock while the last picture
    /// is on its way out. A bookmark or retry cannot use that extra time.
    /// Until the first clock of a seek, keep the last stream's bookmark.
    fn confirm_position(&mut self) {
        if let Some(clock) = self.stream.clock {
            self.confirmed = self.stream.end.map_or(clock, |end| clock.min(end));
            self.film.position = self.confirmed;
        }
    }

    fn clock(&mut self, at: Duration, held: bool, now: Instant) {
        if !self.stream.ready || at < self.stream.from {
            return;
        }
        if self.stream.clock.is_none()
            && if held {
                !self.paused
            } else {
                at.saturating_sub(self.stream.from) < REVEAL
            }
        {
            return;
        }
        self.reads = self.reads.saturating_add(1);
        self.held = held;
        let first = self.stream.clock.is_none();
        let previous = if first {
            self.stream.from
        } else {
            self.confirmed
        };
        self.stream.clock = Some(self.stream.clock.map_or(at, |old| old.max(at)));
        self.confirm_position();
        if !held && !self.paused && !self.playback_until_retry.is_zero() {
            // Count neither a jump nor a repeated or backward clock reading.
            self.playback_until_retry = self
                .playback_until_retry
                .saturating_sub(self.confirmed.saturating_sub(previous));
        }
        if first || self.confirmed > previous {
            self.progress = now;
        }
        let before = self.film.state;
        self.film.state = if self.paused {
            State::Paused
        } else if held {
            State::Waits
        } else {
            State::Plays
        };
        self.film.taken = self.taken;
        let due = now >= self.report;
        // Pause acknowledges the key immediately. Once Base actually holds
        // the picture, correct both the next skip and the server's bookmark.
        // An intervening moving clock may already have updated confirmed.
        let settled = self.paused && held && self.paused_at != Some(self.confirmed);
        if first || before != self.film.state || due || settled || self.is_format_new {
            self.tell();
        }
        // After a jump Base ignores stale cues until this confirmation.
        self.show_text();
        if due {
            self.report = now + REPORT;
        }
        let begin = !self.reported;
        if begin {
            self.reported = true;
            self.save(Moment::Begins);
            self.report = now + REPORT;
        }
        if settled || self.after_seek || (first && self.paused) || (due && !self.paused && !begin) {
            self.progress(now);
        }
        self.after_seek = false;
    }
}

impl Playback for Controller {
    fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    fn number(&self) -> u32 {
        self.stream.number
    }

    fn taken(&self) -> u64 {
        self.taken
    }

    /// Cumulative count for this title. A displayed section with no
    /// measurement makes the total unknown, including after a seek.
    fn dropped(&self) -> Option<u64> {
        Some(self.dropped?.saturating_add(self.stream.dropped?))
    }

    fn film(&self) -> &Film {
        &self.film
    }

    fn title(&self) -> Option<&Title> {
        Some(&self.title.title)
    }

    fn feedback(&self) -> (u64, bool, bool) {
        (self.reads, self.held, self.text_ready)
    }

    fn selection(&self) -> Selection {
        self.title.selected
    }

    fn id(&self) -> &str {
        &self.title.title.item.id
    }

    fn opened(&mut self, number: u32, direct: bool, converted: bool) {
        if number == self.number() && !self.done {
            self.stream.direct = direct;
            self.stream.converted |= converted;
        }
    }

    fn captions(&mut self, id: &str, track: u32, text: Subtitles) {
        if !self.done && self.id() == id && self.title.selected.subtitles == Some(track) {
            if !text.has_words() {
                self.missing_captions(id, track);
                return;
            }
            self.subtitles = text;
            self.text_ready = true;
            if self.caption_track == Some(track) {
                self.film.captions = Some(true);
                self.tell();
            }
            self.next_caption = Some(Duration::ZERO);
            self.show_text();
        }
    }

    fn missing_captions(&mut self, id: &str, track: u32) {
        if !self.done
            && !self.text_ready
            && self.id() == id
            && self.title.selected.subtitles == Some(track)
        {
            self.events.push_back(Event::Tell(News::Notice(
                "Subtitles are unavailable.".into(),
            )));
            if self.caption_track == Some(track) {
                self.film.captions = Some(false);
                self.tell();
            }
        }
    }

    fn fail(&mut self, why: &'static str) {
        self.finish(false, Some(why));
    }

    /// A file can support range reads but lack a usable index.
    /// Keep the same target, pause and tracks. Only the delivery changes.
    fn unsupported_jump(&mut self, number: u32, now: Instant) {
        if self.done || number != self.number() {
            return;
        }
        if self.after_seek && self.stream.direct && !self.stream.sent && !self.stream.converted {
            self.jump(self.stream.from, true, true, now);
        } else {
            self.fail(FAILED);
        }
    }

    /// A new remux or conversion has its own headers and keyframes. Ask
    /// again at the display position when there is a retry left. File
    /// ranges handle their own reconnects in the client.
    fn interrupted(&mut self, number: u32, now: Instant) {
        if self.done || number != self.number() {
            return;
        }
        self.recover_stream(
            now,
            "Lost the film stream. Check the connection and try again.",
        );
    }

    /// A later sequence can exceed the decoder limits after the first
    /// picture was accepted. Only a displayed position can replace the
    /// requested start or seek target. Never use the reader's lead.
    fn unsupported_sequence(&mut self, number: u32, limit: DecoderLimit, now: Instant) {
        if self.done || number != self.number() {
            return;
        }
        if self.stream.converted {
            self.fail(FAILED);
            return;
        }
        self.change = Some(limit);
        self.jump(self.restart_from(), true, true, now);
    }

    fn select(&mut self, selected: Selection, now: Instant) {
        if self.done {
            return;
        }
        let old = self.selection();
        let [before, drawn] = [old, selected].map(|s| self.title.title.drawn(s.subtitles));
        self.title.selected = selected;
        if old.sound != selected.sound || before != drawn {
            if before.is_some() && drawn.is_none() {
                // The server converted the pictures for these subtitles. The original may still do.
                self.stream.converted = false;
            }
            self.jump(self.film.position, true, false, now);
        }
        if old.subtitles != selected.subtitles {
            self.request_text();
            self.tell();
        }
    }

    fn order(&mut self, order: Order, now: Instant) {
        if self.done || matches!(order, Order::Visit(..) | Order::Local(_)) {
            return;
        }
        self.taken = self.taken.saturating_add(1);
        self.control_order(order, now);
    }

    /// A local assistant uses the same operations without claiming that
    /// Base has sent more remote orders than it has actually sent.
    fn control_order(&mut self, order: Order, now: Instant) {
        if self.done {
            return;
        }
        match order {
            Order::Stop => self.finish(false, None),
            Order::Seek(to) | Order::SeekHere(to) => self.jump(to, false, false, now),
            Order::Captions(on) => {
                if let Some(track) = self.caption_track {
                    let selected = on.then_some(track);
                    if selected != self.title.selected.subtitles || (on && !self.text_ready) {
                        let mut wanted = self.selection();
                        wanted.subtitles = selected;
                        if wanted == self.selection() {
                            self.request_text();
                        }
                        self.select(wanted, now);
                    }
                }
                if !self.after_seek {
                    self.film.taken = self.taken;
                }
                self.tell();
            }
            Order::Pause | Order::Play => {
                let hold = order == Order::Pause;
                if hold != self.paused {
                    self.paused = hold;
                    self.progress = now;
                    self.control(if hold { Kind::Pause } else { Kind::Resume });
                    if self.stream.clock.is_some() {
                        self.film.state = if hold { State::Paused } else { State::Waits };
                        self.progress(now);
                    }
                }
                // Never acknowledge a jump before its picture arrives.
                if !self.after_seek {
                    self.film.taken = self.taken;
                }
                self.tell();
            }
            Order::Visit(..) | Order::Local(_) | Order::Next | Order::Previous => {}
        }
    }

    /// Pace the source against the display. Leave room for reordered
    /// frames, while keeping a Pause from sitting behind a whole movie.
    fn accepts(&self, msg: &Message) -> bool {
        if self.done || msg.number != self.number() {
            return true;
        }
        !matches!(msg.kind, Kind::Picture | Kind::Frame | Kind::Sound)
            || instant(msg.pts) <= self.film.position.saturating_add(AHEAD)
    }

    fn packet(&mut self, msg: Message) {
        if self.done || msg.number != self.number() {
            return;
        }
        let start = msg.kind == Kind::Start;
        if start {
            self.stream.sent = true;
            self.last_sent = Some(msg.number);
        }
        if msg.kind == Kind::VideoEnd {
            self.stream.end = Some(instant(msg.pts));
            self.confirm_position();
        }
        // Bind the recovered shape to the picture, not the arrival of
        // the server reply. A seek can begin on either side of the cut.
        if let Some(change) = self.change {
            if let Some(shape) = msg.shape() {
                self.stream.refit = change.refit(shape).map(|size| Refit {
                    at: change.at,
                    size,
                    later: None,
                });
            } else if msg.kind == Kind::Picture
                && let Some(refit) = &mut self.stream.refit
                && refit.due(msg.pts, self.stream.from)
            {
                self.events
                    .push_back(Event::Wire(Message::of_shape(msg.number, refit.size)));
                self.stream.refit = None;
            }
        }
        self.stream.delivered.hear(&msg);
        let format = self.format();
        if self.film.format != format {
            self.film.format = format;
            self.is_format_new = true;
        }
        self.events.push_back(Event::Wire(msg));
        if start && self.paused {
            self.control(Kind::Pause);
        }
    }

    fn hear(&mut self, msg: &Message, now: Instant) {
        if self.done || msg.number != self.number() || !self.stream.sent {
            return;
        }
        match msg.kind {
            Kind::VideoTaken => {}
            Kind::VideoReady => self.stream.ready = true,
            Kind::LeftOut => {
                if let Ok(count) = u32::try_from(msg.pts) {
                    self.stream.dropped = self.stream.dropped.max(Some(count.into()));
                }
            }
            Kind::VideoRefused if !self.stream.ready && !self.stream.converted => {
                self.jump(self.stream.from, true, true, now);
            }
            Kind::VideoRefused => self.fail(REFUSED),
            Kind::Failed => self.fail(FAILED),
            Kind::Held | Kind::Clock if msg.pts != i64::MIN => {
                self.clock(instant(msg.pts), msg.kind == Kind::Held, now);
            }
            Kind::VideoDrained => {
                let (Some(end), Some(clock)) = (self.stream.end, self.stream.clock) else {
                    self.fail(SHORT);
                    return;
                };
                // A server can close a stream between complete packets.
                // Allow a little container rounding and a short tail.
                let short = |at: Duration| {
                    self.film
                        .length
                        .is_some_and(|length| at.saturating_add(Duration::from_secs(2)) < length)
                };
                if !self.stream.ready || self.confirmed.saturating_add(REVEAL) < end {
                    self.fail(SHORT);
                } else if short(end) && !short(clock) {
                    // A conflicting clock already near the end is no place to resume.
                    self.fail(SHORT);
                } else if short(end) {
                    // Base drained the pictures it was given. Resume a short
                    // server delivery only here, never at a reader's early EOF.
                    self.recover_stream(now, SHORT);
                } else {
                    self.finish(true, None);
                }
            }
            _ => {}
        }
    }

    fn tick(&mut self, now: Instant) {
        if !(self.done || self.paused && self.stream.clock.is_some())
            && now.saturating_duration_since(self.progress) >= STUCK
        {
            self.fail(TIMEOUT);
        }
    }
}
