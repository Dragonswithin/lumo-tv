// SPDX-License-Identifier: GPL-2.0-or-later
//! A film occupies an open title, with a short-lived status panel.
//! Only Player's confirmations advance the picture after a jump.
//! Info adds the format of the film to that panel and never reaches Player.
//! Music and books start from a list. Their screen stays. For music
//! the arrows choose the song instead of the place in it.
use super::{Key, Tv, Unfinished, skip::Offer};
use lumo_line::json::Value;
use lumo_line::player::{Content, Film, News, Order, SKIP, State, TRACKS, art::Art, skip::Skip};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CONTROLS: Duration = Duration::from_secs(4);
/// Info also says what the decoder gets. That takes a moment longer to read.
const INFO: Duration = Duration::from_secs(6);
const SECOND: Duration = Duration::from_secs(1);
// Player times out a stalled stream after 30 s. Leave it time to report
// its own reason first. A paused film has no progress deadline.
const TIMEOUT: Duration = Duration::from_secs(35);

/// Text and progress for one picture. A hidden panel needs no clock ticks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub visible: bool,
    pub first: bool,
    pub words: Vec<String>,
    /// Its `format` is only there after Info. Then it stands above the progress.
    pub bar: Option<Film>,
    /// The cover of what plays, if it is here.
    pub art: Option<Arc<Art>>,
    /// OK jumps over this part.
    pub skip: Option<Skip>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Session {
    // The number continues across titles until the visit ends.
    taken: u64,
    // One Player visit can play several titles, including the same
    // title twice. Invalidate old settings after each new media link.
    pub(super) instance: u64,
    offered_captions: bool,
    next: Option<Order>,
    link: bool,
    refused: bool,
    title: Option<String>,
    reload: Option<String>,
    current: Option<Box<Showing>>,
}

#[derive(Debug, Clone)]
struct Showing {
    film: Film,
    when: Instant,
    controls: Option<Instant>,
    /// Info shows the controls together with the format of the film until then.
    info: Option<Instant>,
    tick: Option<Instant>,
    until: Option<Instant>,
    // Tracks uses the guest list. Back can close it without asking for
    // a title page that the guest cannot serve during playback.
    tracks: bool,
    begun: bool,
    words: Vec<String>,
    offer: Offer,
    // Only a completed layer exchange can make OK seek instead of pause.
    confirmed: Option<Skip>,
    shown_at: Duration,
    paused: bool,
    stopping: bool,
    // Repeated keys change the bar immediately. Send only the latest
    // destination when Player confirms the preceding order.
    issued_seek: Option<Duration>,
    queued_seek: Option<Order>,
}

impl Showing {
    fn begin(film: Film, now: Instant) -> Self {
        Self {
            when: now,
            controls: Some(now + CONTROLS),
            info: None,
            tick: None,
            until: Some(now + TIMEOUT),
            tracks: false,
            begun: false,
            words: vec![],
            offer: Offer::default(),
            confirmed: None,
            shown_at: film.position,
            paused: false,
            film,
            stopping: false,
            issued_seek: None,
            queued_seek: None,
        }
    }

    fn step(&mut self, now: Instant) {
        self.controls.take_if(|until| *until <= now);
        self.info.take_if(|until| *until <= now);
        let is_seen = self.has_controls() || !self.film.has_pictures();
        let position = self
            .film
            .position_after(now.saturating_duration_since(self.when));
        self.offer.step(&self.film, position, now);
        if self.skip() != self.confirmed {
            self.confirmed = None;
        }
        if is_seen && self.film.state == State::Plays && !self.tracks {
            self.shown_at = Duration::from_secs(position.as_secs());
            self.tick = Some(now + SECOND - (position - self.shown_at));
        } else {
            self.shown_at = self.film.position;
            self.tick = None;
        }
    }

    fn has_controls(&self) -> bool {
        self.controls.is_some() || self.info.is_some()
    }

    /// Whether the format of the film stands on the screen, so that Back takes it away.
    fn has_format(&self) -> bool {
        self.info.is_some() && self.film.format.is_some_and(|f| f.heading().is_some())
    }

    fn picture(&self, shown: bool) -> Option<Picture> {
        if self.tracks {
            return None;
        }
        // Behind music there is nothing to see.
        let visible = shown && self.film.state != State::Opening && self.film.has_pictures();
        let bar =
            (!visible || self.has_controls() || self.film.state != State::Plays).then(|| Film {
                position: self.shown_at,
                format: self.film.format.filter(|_| self.has_format()),
                ..self.film.clone()
            });
        Some(Picture {
            visible,
            first: !self.begun,
            bar,
            art: None,
            skip: self.skip().filter(|_| visible),
            words: if visible {
                self.words.clone()
            } else {
                Vec::new()
            },
        })
    }

    fn skip(&self) -> Option<Skip> {
        self.offer.shown(self.has_controls())
    }

    fn aim(&mut self, to: Duration) {
        self.film.position = to;
        self.film.state = State::Opening;
        self.words.clear();
    }

    fn expect(&mut self, order: Order, now: Instant) {
        self.film.position = self
            .film
            .position_after(now.saturating_duration_since(self.when));
        self.when = now;
        self.until = Some(now + TIMEOUT);
        match order {
            Order::Seek(to) | Order::SeekHere(to) => self.aim(to),
            Order::Play | Order::Pause => {
                self.paused = order == Order::Pause;
                // A change of mind while seeking is not a picture.
                if self.film.state != State::Opening {
                    self.film.state = if self.paused {
                        State::Paused
                    } else {
                        State::Waits
                    };
                }
            }
            Order::Stop => {
                self.queued_seek = None;
                self.stopping = true;
                self.words.clear();
                self.until = Some(now + super::super::PATIENCE);
            }
            Order::Captions(on) => {
                self.film.captions = None;
                if !on {
                    self.words.clear();
                }
            }
            // Another song begins, or this one again. It plays, also after a pause.
            Order::Next | Order::Previous => {
                self.paused = false;
                self.aim(Duration::ZERO);
            }
            Order::Visit(..) | Order::Local(_) => {}
        }
    }

    fn seekable(&self) -> bool {
        self.film.seekable && self.film.length.is_some_and(|end| !end.is_zero())
    }
}

/// A page from which something can start: the one of a film and the one with its chapters, or a list that
/// can have songs or the chapters of a book.
fn starts(name: &str) -> bool {
    let first = name.split('.').next();
    matches!(first, Some("title" | "chapters" | "list" | "found"))
}

impl Session {
    pub(super) fn present(&mut self, name: &str, picture: Option<&Picture>) {
        if let Some(film) = &mut self.current {
            // A different part can have the same label. Match both endpoints.
            film.confirmed = picture
                .and_then(|p| p.skip)
                .filter(|s| Some(*s) == film.skip());
        } else if self.reload.is_none() {
            self.title = starts(name).then(|| name.to_owned());
        }
    }

    pub(super) fn leaving(&mut self, name: &str) {
        if self.current.is_none() && self.title.as_deref() != Some(name) {
            self.title = None;
            self.refused = false;
        }
    }

    // A late socket can follow the page reply, or an opening link can
    // still be waiting for its first report. Refuse the former until we
    // leave this private title and stop only this instance of the latter.
    pub(super) fn interrupt(&mut self, number: u64, page: &str, now: Instant) {
        if self.title.as_deref() != Some(page) {
            return;
        }
        if !self.link && self.instance.wrapping_add(1) == number {
            // News and the media socket arrive on independent workers.
            self.current = None;
            self.next = None;
            self.refused = true;
        } else if self.link && self.instance == number {
            self.next = Some(Order::Stop);
            if let Some(film) = &mut self.current {
                film.expect(Order::Stop, now);
            }
        }
    }

    /// What plays, or is about to.
    pub(super) fn film(&self) -> Option<&Film> {
        self.current.as_ref().map(|current| &current.film)
    }

    pub(super) fn reload(&mut self) -> Option<String> {
        self.reload.take()
    }

    pub(super) fn page(&mut self, name: &str) {
        if name == TRACKS
            && let Some(film) = self.current.as_mut()
        {
            film.tracks = true;
            film.confirmed = None;
        }
    }

    /// Show the film again instead of a page over it.
    pub(super) fn close_pages(&mut self) -> bool {
        let film = self.current.as_mut();
        film.is_some_and(|film| std::mem::take(&mut film.tracks))
    }
}

impl Tv {
    fn session(&self) -> Option<&Session> {
        Some(&self.hub.as_ref()?.player.as_ref()?.movie)
    }

    /// One connection per title, including a confirmed local MCP launch.
    pub fn player_link(&mut self, ticket: u64) -> bool {
        let now = Instant::now();
        self.expire_library_jobs(now);
        let Some(p) = self.hub.as_mut().and_then(|v| v.player.as_mut()) else {
            return false;
        };
        let s = &mut p.movie;
        if p.ticket != ticket || s.title.is_none() || s.refused || s.link || s.reload.is_some() {
            return false;
        }
        s.link = true;
        s.instance = s.instance.wrapping_add(1);
        s.offered_captions = false;
        if s.current.is_some() {
            self.advance_library_launch(now);
        }
        true
    }

    pub(in crate::tv) fn player_has_media(&self) -> bool {
        self.session().is_some_and(|s| s.link)
    }

    /// Whether the keys are for what plays, and not for a page over it.
    pub(in crate::tv) fn film_has_keys(&self) -> bool {
        if self.menu.is_some() || self.choice.is_some() || self.pin.is_some() {
            return false;
        }
        let current = self.session().and_then(|s| s.current.as_ref());
        current.is_some_and(|film| !film.tracks)
    }

    /// The active item on the paired phone. A link opens from a presented
    /// title or list. The next frame itself can still be pending on startup.
    fn transport_item(&self) -> Option<(String, &Session, &Showing)> {
        let p = self.hub.as_ref()?.player.as_ref()?;
        let s = &p.movie;
        let c = s.current.as_deref()?;
        if !self.screen_on()
            || !self.player_enabled()
            || !self.hub_selected()
            || !self.film_has_keys()
            || !s.link
            || c.stopping
        {
            return None;
        }
        // Three counters, never a library ID. Opening the same title again
        // changes the link. Advancing within an album changes only the item.
        let id = format!("{}.{}.{}", p.ticket, s.instance, c.film.item);
        Some((id, s, c))
    }

    pub(super) fn launched_item(&self, number: u64, page: &str) -> Option<String> {
        let (id, session, showing) = self.transport_item()?;
        (showing.begun && session.instance == number && session.title.as_deref() == Some(page))
            .then_some(id)
    }

    /// A phone can replace the confirmed playing or paused item. Never
    /// stop something that has advanced to another track or is seeking.
    pub(super) fn replaceable_item(&self) -> Option<String> {
        let (id, session, showing) = self.transport_item()?;
        (session.next.is_none()
            && session.taken == showing.film.taken
            && matches!(showing.film.state, State::Plays | State::Paused))
        .then_some(id)
    }

    /// Read the current report even when the transient TV bar is hidden.
    /// No additional Player request, timer or playback clock.
    pub(in crate::tv) fn player_transport(&self, now: Instant) -> Value {
        let Some((id, _, c)) = self.transport_item() else {
            return Value::Object(vec![("state", "idle".into())]);
        };
        let film = &c.film;
        let kind = match film.kind {
            Content::Song => "song",
            Content::Chapter => "chapter",
            Content::Film if film.video => "video",
            Content::Film => "film",
        };
        let position = film.position_after(now.saturating_duration_since(c.when));
        let ms = |d: Duration| Value::Number(d.as_millis() as i64);
        Value::Object(vec![
            ("state", film.state.word().into()),
            ("id", id.into()),
            ("kind", kind.into()),
            ("position_ms", ms(position)),
            ("length_ms", film.length.map_or(Value::Nothing, ms)),
            ("seekable", c.seekable().into()),
            ("title", film.title.as_str().into()),
            ("about", film.about.as_str().into()),
            ("previous", (!film.has_pictures()).into()),
            ("next", film.next.is_some().into()),
        ])
    }

    pub(in crate::tv) fn change_track(&mut self, next: bool, now: Instant) {
        if let Some((id, _, _)) = self.transport_item() {
            self.control_player(&id, if next { Order::Next } else { Order::Previous }, now);
        }
    }

    pub(in crate::tv) fn control_player(
        &mut self,
        id: &str,
        mut order: Order,
        now: Instant,
    ) -> bool {
        let Some((current, s, c)) = self.transport_item() else {
            return false;
        };
        // Don't send a second action against the old item while Player
        // is changing songs. Stop can always end the current session.
        if id != current || (order != Order::Stop && (s.next.is_some() || c.film.taken != s.taken))
        {
            return false;
        }
        match order {
            Order::Seek(to) => {
                if !c.seekable() || c.film.length.is_none_or(|end| to > end) {
                    return false;
                }
                if c.film.kind == Content::Chapter {
                    order = Order::SeekHere(to);
                }
            }
            Order::Previous if !c.film.has_pictures() => {}
            Order::Next if c.film.next.is_some() => {}
            Order::Play if c.film.state == State::Plays => return true,
            Order::Pause if c.film.state == State::Paused => return true,
            Order::Play | Order::Pause | Order::Stop => {}
            _ => return false,
        }
        self.give_movie_order(Some(order), now)
    }

    /// A public setting for this active movie only. Never put an item
    /// identifier, language preference or title into the settings reply.
    pub(in crate::tv) fn caption_setting(&self) -> Option<(String, &'static str)> {
        let p = self.hub.as_ref()?.player.as_ref()?;
        let s = &p.movie;
        let c = s.current.as_ref()?;
        if !self.screen_on()
            || !self.player_enabled()
            || !self.hub_ready()
            || !self.film.is_shown
            || !s.link
            || c.stopping
            || c.tracks
            || c.film.state == State::Opening
            || s.next.is_some()
            || c.film.taken != s.taken
        {
            return None;
        }
        let word = if c.film.captions? { "On" } else { "Off" };
        Some((format!("{}.{}", p.ticket, s.instance), word))
    }

    pub(in crate::tv) fn set_captions(&mut self, word: &str, now: Instant) -> bool {
        let Some((_, current)) = self.caption_setting() else {
            return false;
        };
        if current == word {
            return true;
        }
        if !matches!(word, "On" | "Off") {
            return false;
        }
        let s = &mut self.hub.as_mut().unwrap().player.as_mut().unwrap().movie;
        let order = Order::Captions(word == "On");
        s.next = Some(order);
        s.current.as_mut().unwrap().expect(order, now);
        true
    }

    pub(in crate::tv) fn choose_captions(&mut self, movie: Option<&str>, now: Instant) -> bool {
        if self
            .caption_setting()
            .is_none_or(|(id, _)| Some(id.as_str()) != movie)
        {
            return false;
        }
        self.ask_player(TRACKS, None, now);
        true
    }

    pub fn player_order(&mut self) -> Option<Order> {
        let s = &mut self.hub.as_mut()?.player.as_mut()?.movie;
        let order = s.next.take()?;
        // A title may end between a key press and this send. Only
        // orders handed to the link count towards the next title.
        s.taken = s.taken.saturating_add(1);
        if let Some(to) = order.target() {
            s.current.as_mut().unwrap().issued_seek = Some(to);
        }
        Some(order)
    }

    fn usb_removed(&mut self, now: Instant) {
        let Some(p) = self.hub.as_ref().and_then(|v| v.player.as_ref()) else {
            return;
        };
        let usb = p.usb;
        let playing = usb && (p.movie.link || p.photo.is_some());
        let launching = self.remove_usb_jobs(playing, now);
        if !usb || launching {
            return;
        }
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        let Some(p) = &mut visit.player else { return };
        p.posters = Default::default();
        if p.movie.link {
            // Keep the file open. Once playback ends, return to Sources
            // without reusing any of the removed drive's page addresses.
            p.movie.title = Some(super::ROOT.into());
            return;
        }
        p.photo = None;
        if p.beside {
            visit.pending = None;
        }
        if self.launch_uncovered() {
            self.ask_player(super::ROOT, None, now);
        }
    }

    pub fn player_news(&mut self, ticket: u64, news: News, now: Instant) {
        let Some(visit) = self.hub.as_mut() else {
            return;
        };
        let Some(p) = visit.player.as_mut().filter(|p| p.ticket == ticket) else {
            return;
        };
        if p.opening.is_some() {
            if news == News::Nothing(None) {
                self.player_ready(ticket, now);
            } else {
                self.player_failed(ticket, now);
            }
            return;
        }
        let s = &mut p.movie;
        match news {
            News::UsbRemoved => self.usb_removed(now),
            News::LibraryChanged => {
                self.interrupt_launch(now);
                self.library_changed(ticket);
            }
            News::Film(film) => {
                if s.title.is_none()
                    || s.refused
                    || s.next.is_some()
                    || film.taken != s.taken
                    || s.reload.is_some()
                {
                    return;
                }
                let current = s
                    .current
                    .get_or_insert_with(|| Box::new(Showing::begin(film.clone(), now)));
                if current.stopping {
                    return;
                }
                let source = p
                    .history
                    .iter()
                    .find_map(|place| lumo_line::player::browse::Source::read(&place.name));
                Unfinished::observe(&mut self.unfinished, &film, s.title.as_deref(), source, now);
                current.when = now;
                if film.state != State::Opening {
                    current.paused = film.state == State::Paused;
                } else {
                    current.words.clear();
                }
                current.until = (film.state != State::Paused).then_some(now + TIMEOUT);
                current.begun |= film.state != State::Opening;
                s.offered_captions |= film.captions.is_some();
                if s.offered_captions && film.captions != Some(true) {
                    current.words.clear();
                }
                let is_another = current.film.item != film.item || current.film.title != film.title;
                current.film = film;
                // The confirmation is for an intermediate picture. Keep
                // the bar at the new target and hide old captions until
                // the corresponding picture reaches the display.
                let issued = current.issued_seek.take();
                // A target in another chapter means nothing in this one.
                if let Some(order) = current.queued_seek.take()
                    && let Some(to) = order.target()
                    && !is_another
                    && issued != Some(to)
                    && current.film.position != to
                {
                    s.next = Some(order);
                    current.expect(order, now);
                }
                current.step(now);
                // The list over it marks the song or the chapter that plays.
                if is_another && current.tracks {
                    self.ask_player(TRACKS, None, now);
                }
            }
            News::Notice(text) => {
                if s.current.as_ref().is_some_and(|c| !c.stopping) {
                    self.say(&text, now);
                }
            }
            News::Subtitle(words) => {
                if let Some(film) = s.current.as_mut()
                    && !film.stopping
                    && s.next.is_none()
                    && film.film.taken == s.taken
                    && (!s.offered_captions || film.film.captions == Some(true))
                {
                    film.words = words;
                }
            }
            News::Nothing(why) => {
                if s.current.take().is_none() && !s.link {
                    return;
                }
                if why.is_some() || s.next.is_some() {
                    self.library_jobs.stop_failed();
                }
                s.link = false;
                s.next = None;
                self.unfinished = None;
                let title = s.title.take();
                visit.presented = false;
                if visit.pending.is_some() {
                    s.reload = title;
                } else if let Some(title) = title {
                    self.ask_player(&title, None, now);
                }
                if let Some(why) = why {
                    self.say(&why, now);
                }
            }
        }
        self.advance_library_launch(now);
    }

    pub(in crate::tv) fn movie_deadline(&self) -> Option<Instant> {
        let c = self.session()?.current.as_ref()?;
        let all = [c.until, c.controls, c.info, c.tick, c.offer.deadline()];
        all.into_iter().flatten().min()
    }

    pub(in crate::tv) fn check_movie(&mut self, now: Instant) {
        let Some(p) = self.hub.as_mut().and_then(|v| v.player.as_mut()) else {
            return;
        };
        let Some(c) = p.movie.current.as_mut() else {
            return;
        };
        if c.until.is_some_and(|until| now >= until) {
            let ticket = p.ticket;
            self.player_failed(ticket, now);
        } else {
            c.step(now);
        }
    }

    pub fn player_picture(&self) -> Option<Picture> {
        let visit = self.hub.as_ref()?.player.as_ref()?;
        let current = visit.movie.current.as_ref()?;
        Some(Picture {
            art: visit.posters.get(&current.film.art).cloned(),
            ..current.picture(self.film.is_shown)?
        })
    }

    pub(in crate::tv) fn movie_key(&mut self, key: Key, now: Instant) -> bool {
        let is_shown = self.film.is_shown;
        let Some(visit) = self.hub.as_mut() else {
            return false;
        };
        let Some(p) = visit.player.as_mut() else {
            return false;
        };
        let s = &mut p.movie;
        let Some(c) = s.current.as_mut() else {
            return false;
        };
        if c.tracks
            && !matches!(
                key,
                Key::Play | Key::Pause | Key::Rewind | Key::Forward | Key::Stop
            )
        {
            return false;
        }
        if c.stopping {
            return true;
        }
        let position = c.film.position_after(now.saturating_duration_since(c.when));
        let is_song = c.film.kind == Content::Song;
        // A held key goes to one song after the other, and never past one that nobody has seen.
        let is_settled = s.next.is_none() && c.film.taken == s.taken;
        if key == Key::Ok {
            // A key can reach the event loop before the timer that hides the offer.
            c.step(now);
        }
        // Neither of them says anything to the film. A picture that stands keeps its controls.
        let hides = c.info.is_some_and(|until| now < until)
            && (key == Key::Info || key == Key::Back && c.has_format());
        if hides || key == Key::Info && c.film.has_pictures() {
            c.info = (!hides).then_some(now + INFO);
            c.controls = None;
            c.step(now);
            return true;
        }
        let order = match key {
            Key::Ok
                if is_shown
                    && visit.presented
                    && let Some(skip) = c.confirmed =>
            {
                Some(Order::Seek(skip.to))
            }
            Key::Play => Some(Order::Play),
            Key::Pause => Some(Order::Pause),
            Key::Ok | Key::PlayPause => Some(if c.paused { Order::Play } else { Order::Pause }),
            Key::Back | Key::Stop => Some(Order::Stop),
            Key::Right if is_song => (is_settled && c.film.next.is_some()).then_some(Order::Next),
            Key::Left if is_song => is_settled.then_some(Order::Previous),
            Key::Right | Key::Forward => {
                let to = position.saturating_add(SKIP);
                Some(Order::Seek(
                    c.film
                        .length
                        .map_or(to, |end| to.min(end.saturating_sub(SECOND))),
                ))
            }
            Key::Left | Key::Rewind => Some(Order::Seek(position.saturating_sub(SKIP))),
            Key::Up | Key::Down if visit.pending.is_none() => {
                self.ask_player(TRACKS, None, now);
                return true;
            }
            _ => None,
        };
        self.give_movie_order(order, now)
    }

    /// A key and a paired phone share one queue and one confirmation count.
    fn give_movie_order(&mut self, order: Option<Order>, now: Instant) -> bool {
        let Some(p) = self.hub.as_mut().and_then(|v| v.player.as_mut()) else {
            return false;
        };
        let s = &mut p.movie;
        let Some(c) = s.current.as_mut() else {
            return false;
        };
        if let Some(order) = order {
            if order == Order::Stop {
                // Switching inputs can close the link before the last reply.
                self.unfinished = None;
            }
            if let Some(to) = order.target()
                && (s.next.is_some() || c.film.taken != s.taken)
                && s.next.and_then(Order::target).is_none()
            {
                // A held key must not renew the earlier order's timeout.
                c.queued_seek = Some(order);
                c.aim(to);
            } else {
                // A pause can go ahead of an unsent jump. Don't lose a
                // separate phone request to change captions.
                if matches!(s.next, Some(Order::Captions(_))) && order != Order::Stop {
                    return true;
                }
                if s.next.and_then(Order::target).is_some()
                    && matches!(order, Order::Play | Order::Pause)
                {
                    c.queued_seek = s.next;
                }
                s.next = Some(order);
                c.expect(order, now);
            }
        }
        c.controls = Some(now + CONTROLS);
        c.step(now);
        true
    }
}
