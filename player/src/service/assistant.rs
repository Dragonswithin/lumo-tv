// SPDX-License-Identifier: GPL-2.0-or-later
//! One local connection per attached assistant. A plan lives here,
//! alongside the visit and remote revision it was made against.
use super::*;
use crate::library::Medium;
use crate::mcp::{
    error,
    inspect::{ms, only, playable},
};
use crate::playback::{Playback, Program};
use lumo_line::player::State;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const LIFE: Duration = Duration::from_secs(90);
const READBACK: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    order: String,
    operation: String,
    args: Value,
}

impl Request {
    pub fn read(line: &str) -> Option<Self> {
        serde_json::from_str::<Self>(line)
            .ok()
            .filter(|r| r.order == "assistant")
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "action", deny_unknown_fields)]
enum Action {
    Start,
    Resume,
    Play,
    Pause,
    Stop,
    /// The song after this one, and the beginning of this one or the one before it.
    Next,
    Previous,
    Seek {
        position_ms: u64,
    },
    Sound {
        track: u32,
    },
    Subtitles {
        track: u32,
    },
    SubtitlesOff,
}

impl Action {
    fn read(args: &Value) -> Option<Self> {
        let mut fields = args.as_object()?.clone();
        fields.remove("id")?;
        let action: Self = serde_json::from_value(Value::Object(fields.clone())).ok()?;
        // Unit variants in tagged enums may otherwise ignore extra keys.
        (serde_json::to_value(action).ok()? == Value::Object(fields)).then_some(action)
    }

    fn track(self) -> Option<(Medium, Option<u32>)> {
        match self {
            Self::Sound { track } => Some((Medium::Sound, Some(track))),
            Self::Subtitles { track } => Some((Medium::Subtitles, Some(track))),
            Self::SubtitlesOff => Some((Medium::Subtitles, None)),
            _ => None,
        }
    }

    fn allowed(self, id: &str, offer: Option<&Program>, playing: Option<&dyn Playback>) -> bool {
        let Some(p) = playing else {
            return match offer {
                Some(Program::Film(s)) => {
                    s.title.item.id == id
                        && (self == Self::Start || self == Self::Resume && !s.from.is_zero())
                }
                Some(Program::Music(queue)) => match self {
                    Self::Start => queue.find(id).is_some(),
                    Self::Resume => queue.is_begun() && queue.songs[queue.at].id == id,
                    _ => false,
                },
                None => false,
            };
        };
        if p.id() != id {
            return false;
        }
        let film = p.film();
        match self {
            Self::Start | Self::Resume => false,
            Self::Stop => true,
            Self::Play => film.state == State::Paused,
            Self::Pause => matches!(film.state, State::Plays | State::Waits),
            _ if film.state == State::Opening => false,
            Self::Next => film.next.is_some(),
            Self::Previous => !film.has_pictures(),
            Self::Seek { position_ms } => {
                film.length.is_some_and(|length| position_ms < ms(length))
            }
            Self::SubtitlesOff => p.selection().subtitles.is_some(),
            _ => self.track().is_some_and(|(medium, number)| {
                p.title().is_some_and(|title| {
                    title.tracks.iter().any(|t| {
                        t.medium == medium
                            && Some(t.number) == number
                            && crate::words::obstacle(t).is_empty()
                    })
                })
            }),
        }
    }

    fn verified(self, p: Option<&dyn Playback>, before: u64) -> bool {
        let Some(p) = p else {
            return self == Self::Stop;
        };
        let (clock, held, text) = p.feedback();
        let visible = p.film().state != State::Opening;
        match self {
            Self::Start | Self::Resume => visible && clock != 0,
            Self::Next | Self::Previous => visible && clock > before,
            Self::Play => clock > before && !held && p.film().state == State::Plays,
            Self::Pause => clock > before && held && p.film().state == State::Paused,
            Self::Seek { position_ms } => {
                visible && clock > before && ms(p.film().position).abs_diff(position_ms) <= 1000
            }
            Self::Sound { track } => visible && p.selection().sound == Some(track),
            Self::Subtitles { track } => visible && text && p.selection().subtitles == Some(track),
            Self::SubtitlesOff => visible && p.selection().subtitles.is_none(),
            Self::Stop => false,
        }
    }
}

struct Plan {
    key: String,
    start: Instant,
    revision: u64,
    stream: Option<(u32, State)>,
    id: String,
    action: Action,
}

struct Verifying {
    client: u64,
    revision: u64,
    action: Action,
    clock: u64,
    until: Instant,
}

#[derive(Default)]
pub(super) struct Assistants {
    clients: BTreeSet<u64>,
    plans: BTreeMap<u64, Plan>,
    reading: Option<u64>,
    serial: u64,
    verifying: Option<Verifying>,
    pub offer: Option<Program>,
}

impl Assistants {
    pub fn count(&self) -> usize {
        self.clients.len()
    }

    pub fn has(&self, client: u64) -> bool {
        self.clients.contains(&client)
    }

    pub fn clear(&mut self, socket: &mut Server) {
        for client in &self.clients {
            socket.disconnect(*client);
        }
        *self = Self::default();
    }

    pub fn retain(&mut self, socket: &Server) {
        self.clients.retain(|c| socket.has(*c));
        self.plans.retain(|c, _| self.clients.contains(c));
        if self
            .verifying
            .as_ref()
            .is_some_and(|v| !socket.has(v.client))
        {
            self.verifying = None;
        }
    }

    pub fn inspected(&mut self, socket: &mut Server, client: u64, data: Value) {
        if self.reading == Some(client) {
            self.reading = None;
            if self.has(client) {
                answer(socket, client, data);
            }
        }
    }
}

fn answer(socket: &mut Server, client: u64, mut data: Value) {
    data["source"] = "local".into();
    let result = json!({"result":data});
    socket.say(client, &format!("{result}\n{{\"done\":\"assistant\"}}"));
}

fn playing(p: Option<&dyn Playback>) -> Value {
    let Some(p) = p else {
        return Value::Null;
    };
    let film = p.film();
    let kind = format!("{:?}", film.kind).to_lowercase();
    json!({
        "id":p.id(),"kind":kind,"title":film.title,"about":film.about,"next":film.next,"state":format!("{:?}",film.state).to_lowercase(),
        "position_ms":ms(film.position),"duration_ms":film.length.map(ms),
        "sound":p.selection().sound,"subtitles":p.selection().subtitles,"dropped_frames":p.dropped()
    })
}

impl Room {
    fn status(&self, p: Option<&dyn Playback>) -> Value {
        let offer = self.assistants.offer.as_ref().filter(|_| p.is_none());
        let offered = offer.map(|program| match program {
            Program::Film(film) => {
                let item = &film.title.item;
                json!({"id":item.id,"title":item.name,"resume_ms":ms(film.from)})
            }
            Program::Music(queue) => {
                let first = &queue.songs[queue.at];
                json!({"id":first.id,"title":first.name,"songs":queue.songs.len(),
                    "resume_ms":ms(queue.from),"can_resume":queue.is_begun()})
            }
        });
        json!({"visit":self.ticket,"revision":self.revision,"can_read":true,
            "can_control":self.access==Access::Control,"offline":false,
            "open_title":offered,"playing":playing(p),"connected":self.assistants.count()})
    }

    fn plan(&mut self, client: u64, args: &Value, p: Option<&dyn Playback>) -> Value {
        self.assistants.plans.remove(&client);
        let (Some(id), Some(action)) = (playable(args), Action::read(args)) else {
            return error("invalid_arguments");
        };
        if !action.allowed(id, self.assistants.offer.as_ref(), p) {
            return error("not_available");
        }
        let before = self.status(p);
        self.assistants.serial += 1;
        let key = format!("{}-{}-{}", self.owner, client, self.assistants.serial);
        self.assistants.plans.insert(
            client,
            Plan {
                key: key.clone(),
                start: Instant::now(),
                revision: self.revision,
                id: id.into(),
                stream: p.map(|c| (c.number(), c.film().state)),
                action,
            },
        );
        json!({"plan":key,"before":before,"change":args,"expires_in_seconds":LIFE.as_secs(),
            "requires_confirmation":true,"affects":"current Player visit and progress on its server"})
    }

    fn take_plan(
        &mut self,
        client: u64,
        args: &Value,
        p: Option<&dyn Playback>,
        now: Instant,
    ) -> std::result::Result<Plan, &'static str> {
        if !only(args, &["plan", "confirm"]) || args["confirm"] != true {
            return Err("confirmation_required");
        }
        let plan = self.assistants.plans.remove(&client).ok_or("no_plan")?;
        if args["plan"] != plan.key {
            return Err("wrong_plan");
        }
        if now.saturating_duration_since(plan.start) >= LIFE {
            return Err("expired_plan");
        }
        if self.revision != plan.revision
            || plan.stream != p.map(|c| (c.number(), c.film().state))
            || !plan
                .action
                .allowed(&plan.id, self.assistants.offer.as_ref(), p)
        {
            return Err("stale_plan");
        }
        Ok(plan)
    }
}

impl Service {
    pub(super) fn assistant(
        &mut self,
        socket: &mut Server,
        client: u64,
        request: Request,
    ) -> Result<()> {
        let Some(room) = &mut self.room else {
            answer(socket, client, error("access_off"));
            return Ok(());
        };
        let Request {
            operation, args, ..
        } = request;
        let p = self.transport.playing();
        let bound = room.assistants.has(client);
        let result = match operation.as_str() {
            _ if room.access == Access::Off || client == room.owner => error("access_off"),
            "attach" if !bound && only(&args, &[]) => {
                room.assistants.clients.insert(client);
                room.status(p)
            }
            _ if !bound => error("not_attached"),
            "player_status" if only(&args, &[]) => room.status(p),
            _ if room.pending.is_some() || room.assistants.verifying.is_some() => error("busy"),
            "player_home" | "player_list" | "player_search" | "player_title" => {
                if room.assistants.reading.is_some() {
                    error("busy")
                } else {
                    if !self.worker.queue(
                        room.owner,
                        Job::Inspect {
                            client,
                            name: operation,
                            args,
                        },
                    )? {
                        answer(socket, client, error("busy"));
                        return Ok(());
                    }
                    room.assistants.reading = Some(client);
                    return Ok(());
                }
            }
            _ if room.access != Access::Control => error("read_only"),
            "player_plan" => room.plan(client, &args, p),
            "player_apply" => {
                let now = Instant::now();
                let plan = match room.take_plan(client, &args, p, now) {
                    Ok(plan) => plan,
                    Err(why) => {
                        answer(socket, client, error(why));
                        return Ok(());
                    }
                };
                let clock = p.map_or(0, |c| c.feedback().0);
                let action = plan.action;
                let ok = match action {
                    Action::Start | Action::Resume => {
                        let Some(mut offer) = room.assistants.offer.clone() else {
                            return Ok(());
                        };
                        match &mut offer {
                            Program::Film(film) if action == Action::Start => {
                                film.from = Duration::ZERO;
                            }
                            Program::Film(_) => {}
                            Program::Music(queue) if action == Action::Start => {
                                queue.at = queue.find(&plan.id).unwrap_or_default();
                                queue.from = Duration::ZERO;
                            }
                            Program::Music(_) => {}
                        }
                        UnixStream::connect(&self.door)
                            .and_then(|link| self.transport.start(link, offer, now))
                            .is_ok()
                    }
                    Action::Play
                    | Action::Pause
                    | Action::Next
                    | Action::Previous
                    | Action::Seek { .. }
                    | Action::Stop => {
                        let order = match action {
                            Action::Play => Order::Play,
                            Action::Pause => Order::Pause,
                            Action::Next => Order::Next,
                            Action::Previous => Order::Previous,
                            Action::Seek { position_ms } => {
                                Order::Seek(Duration::from_millis(position_ms))
                            }
                            _ => Order::Stop,
                        };
                        self.transport.control_order(order, now);
                        true
                    }
                    _ => {
                        let Some((medium, track)) = action.track() else {
                            return Ok(());
                        };
                        let Some(mut selection) = p.map(Playback::selection) else {
                            return Ok(());
                        };
                        match medium {
                            Medium::Sound => selection.sound = track,
                            Medium::Subtitles => selection.subtitles = track,
                        }
                        let row = track.map_or_else(|| "off".into(), |n| format!("pick.{n}"));
                        if !self.worker.queue(
                            room.owner,
                            Job::Selected {
                                id: plan.id,
                                medium,
                                row,
                            },
                        )? {
                            answer(socket, client, error("busy"));
                            return Ok(());
                        }
                        self.transport.select(selection, now);
                        true
                    }
                };
                if ok {
                    room.revision += 1;
                    room.assistants.verifying = Some(Verifying {
                        client,
                        revision: room.revision,
                        action,
                        clock,
                        until: now + READBACK,
                    });
                    self.effects(socket)?;
                    return Ok(());
                }
                error("unavailable")
            }
            _ => error("invalid_arguments"),
        };
        answer(socket, client, result);
        Ok(())
    }

    pub(super) fn verify(&mut self, socket: &mut Server, now: Instant) {
        let Some(room) = &mut self.room else {
            return;
        };
        let Some(v) = room.assistants.verifying.take() else {
            return;
        };
        let p = self.transport.playing();
        let result = if v.revision != room.revision && v.action != Action::Stop {
            error("state_changed")
        } else if v.action.verified(p, v.clock) {
            json!({"confirmed":true,"after":room.status(p)})
        } else if now >= v.until {
            json!({"error":"unconfirmed","after":room.status(p)})
        } else {
            room.assistants.verifying = Some(v);
            return;
        };
        answer(socket, v.client, result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        controller::Controller,
        library::Library,
        music::Music,
        pages::{Queue, Selection, Start},
        sample::Sample,
    };
    fn selected() -> Room {
        let mut s = Sample::default();
        let id = s.search("Blue").unwrap().remove(0).id;
        let title = s.title(&id).unwrap();
        let mut room = Room {
            owner: 3,
            ticket: 12,
            revision: 4,
            pending: None,
            access: Access::Control,
            assistants: Default::default(),
        };
        let from = title.item.position;
        let selected = Selection::default();
        let start = Start {
            video_only: false,
            title,
            selected,
            from,
        };
        room.assistants.offer = Some(start.into());
        room
    }

    #[test]
    fn subtitles_in_the_picture_count_with_the_first_picture() {
        use lumo_line::cast::media::{Kind, Message};
        let now = Instant::now();
        let Some(Program::Film(start)) = selected().assistants.offer else {
            panic!()
        };
        let start = *start;
        let mut film = Controller::new(start, 2, 0, now);
        let show = |film: &mut Controller, seconds: i64| {
            film.packet(Message::new(film.number(), Kind::Start, 0));
            for (kind, at) in [
                (Kind::VideoTaken, 0),
                (Kind::VideoReady, 0),
                (Kind::Clock, seconds * 1_000_000),
            ] {
                film.hear(&Message::new(film.number(), kind, at), now);
            }
        };
        show(&mut film, 2_581);
        for (action, subtitles, seconds) in [
            (Action::Subtitles { track: 5 }, Some(5), 2_582),
            (Action::SubtitlesOff, None, 2_583),
        ] {
            let sound = None;
            film.select(Selection { sound, subtitles }, now);
            assert!(!action.verified(Some(&film), 0));
            show(&mut film, seconds);
            assert!(action.verified(Some(&film), 0));
        }
    }

    #[test]
    fn only_a_measurement_can_report_zero_dropped_frames() {
        use lumo_line::cast::media::{Kind, Message};
        let mut room = selected();
        let Some(Program::Film(title)) = room.assistants.offer.take() else {
            panic!()
        };
        let now = Instant::now();
        let mut p = Controller::new(*title, 9, 0, now);
        p.opened(9, true, false);
        p.packet(Message::new(9, Kind::Start, 0));
        let read = |controller: &Controller| {
            room.status(Some(controller))["playing"]["dropped_frames"].clone()
        };
        assert_eq!(read(&p), Value::Null);
        for count in [0, 4] {
            p.hear(&Message::new(9, Kind::LeftOut, count), now);
            assert_eq!(read(&p), json!(count));
        }
    }

    #[test]
    fn a_plan_is_bound_to_the_current_title_and_one_connection_and_expires() {
        let mut room = selected();
        let id = room.status(None)["open_title"]["id"].clone();
        let args = json!({"id":id,"action":"resume"});
        let key = room.plan(7, &args, None)["plan"].clone();
        assert!(key.is_string());
        assert_eq!(
            room.take_plan(
                7,
                &json!({"plan":key,"confirm":false}),
                None,
                Instant::now()
            )
            .err(),
            Some("confirmation_required")
        );
        let yes = json!({"plan":key,"confirm":true});
        assert_eq!(
            room.take_plan(8, &yes, None, Instant::now()).err(),
            Some("no_plan")
        );
        assert_eq!(
            room.take_plan(7, &yes, None, Instant::now() + LIFE).err(),
            Some("expired_plan")
        );
        assert_eq!(
            room.take_plan(7, &yes, None, Instant::now()).err(),
            Some("no_plan")
        );
        let key = room.plan(7, &args, None)["plan"].clone();
        assert_ne!(key, yes["plan"]);
        room.revision += 1;
        assert_eq!(
            room.take_plan(7, &json!({"plan":key,"confirm":true}), None, Instant::now())
                .err(),
            Some("stale_plan")
        );
        room.assistants.offer = None;
        assert_eq!(room.plan(7, &args, None)["error"], "not_available");
    }

    #[test]
    fn a_song_of_the_open_list_can_start_and_lead_to_the_next() {
        use lumo_line::cast::media::{Kind, Message};
        let now = Instant::now();
        let mut s = Sample::default();
        let album = s.search("Paper Maps").unwrap().remove(0).id;
        let songs = s.list(&album).unwrap();
        let queue = Queue::new(&songs, None).unwrap();
        let mut room = selected();
        room.assistants.offer = Some(Program::Music(queue.clone()));
        assert_eq!(room.status(None)["open_title"]["songs"], 2);
        let mut plan = |action: &str, song: usize, p: Option<&dyn Playback>| {
            let args = json!({"id":songs[song].id,"action":action});
            room.plan(7, &args, p)["error"].is_null()
        };
        assert!(plan("start", 1, None) && !plan("resume", 1, None));
        let mut music = Music::new(queue, 3, 0, now);
        // Nothing can be skipped before it is there.
        assert!(!plan("next", 0, Some(&music)));
        let hear = |music: &mut Music, seconds: i64| {
            music.packet(Message::new(music.number(), Kind::Start, 0));
            let clock = Message::new(music.number(), Kind::Clock, seconds * 1_000_000);
            music.hear(&clock, now);
        };
        hear(&mut music, 9);
        assert!(plan("next", 0, Some(&music)) && !plan("sound", 0, Some(&music)));
        let (before, ..) = music.feedback();
        music.control_order(Order::Next, now);
        assert!(!Action::Next.verified(Some(&music), before));
        hear(&mut music, 1);
        assert!(Action::Next.verified(Some(&music), before));
        assert_eq!(playing(Some(&music))["title"], "North of Here");
        // A plan for the song before is worth nothing now, and there is none after this one.
        assert!(!plan("previous", 0, Some(&music)) && plan("previous", 1, Some(&music)));
        assert!(!plan("next", 1, Some(&music)));
    }

    #[test]
    fn a_book_resumes_at_its_place_and_starts_at_any_chapter() {
        let mut s = Sample::default();
        let book = s.search("Salt Road").unwrap().remove(0).id;
        let chapters = s.list(&book).unwrap();
        let mut room = selected();
        room.assistants.offer = Queue::new(&chapters, None).map(Program::Music);
        assert_eq!(room.status(None)["open_title"]["can_resume"], false);
        let begun = Queue {
            at: 1,
            from: Duration::from_secs(70),
            ..Queue::new(&chapters, None).unwrap()
        };
        room.assistants.offer = Some(Program::Music(begun));
        let open = room.status(None)["open_title"].clone();
        assert_eq!(
            (&open["title"], &open["resume_ms"]),
            (&json!("The Narrows"), &json!(70_000))
        );
        assert_eq!(open["can_resume"], true);
        let mut plan = |action: &str, chapter: usize| {
            let args = json!({"id":chapters[chapter].id,"action":action});
            room.plan(7, &args, None)["error"].is_null()
        };
        assert!(plan("resume", 1) && !plan("resume", 0));
        assert!(plan("start", 0) && plan("start", 1) && plan("start", 2));
    }

    #[test]
    fn no_arguments_outside_the_reviewed_change() {
        assert_eq!(
            Action::read(&json!({"action":"seek","position_ms":43,"id":"t"})),
            Some(Action::Seek { position_ms: 43 })
        );
        for args in [
            json!({"id":"t","action":"play","track":1}),
            json!({"id":"t","action":"sound","track":-1}),
            json!({"id":"t","action":"seek","position_ms":1.5}),
            json!({"id":"t","action":"sign_out"}),
            json!({"id":"t","action":"start","url":"other"}),
        ] {
            assert_eq!(Action::read(&args), None);
        }
    }
}
