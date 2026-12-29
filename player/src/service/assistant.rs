// SPDX-License-Identifier: GPL-2.0-or-later
//! One local connection per attached assistant. A plan lives here,
//! alongside the visit and remote revision it was made against.
use super::*;
use crate::controller::Controller;
use crate::library::Medium;
use crate::mcp::{
    error,
    inspect::{identifier, ms, only},
};
use crate::pages::Start;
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
    Seek { position_ms: u64 },
    Sound { track: u32 },
    Subtitles { track: u32 },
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

    fn allowed(self, id: &str, offer: Option<&Start>, playing: Option<&Controller>) -> bool {
        let Some(p) = playing else {
            return offer.is_some_and(|s| {
                s.title.item.id == id
                    && (self == Self::Start || self == Self::Resume && !s.from.is_zero())
            });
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
            Self::Seek { position_ms } => {
                film.length.is_some_and(|length| position_ms < ms(length))
            }
            Self::SubtitlesOff => p.selection().subtitles.is_some(),
            _ => self.track().is_some_and(|(medium, number)| {
                p.title().tracks.iter().any(|t| {
                    t.medium == medium
                        && Some(t.number) == number
                        && crate::words::obstacle(t).is_empty()
                })
            }),
        }
    }

    fn verified(self, p: Option<&Controller>, before: u64) -> bool {
        let Some(p) = p else {
            return self == Self::Stop;
        };
        let (clock, held, text) = p.feedback();
        let visible = p.film().state != State::Opening;
        match self {
            Self::Start | Self::Resume => visible && clock != 0,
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
    pub offer: Option<Box<Start>>,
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

fn playing(p: Option<&Controller>) -> Value {
    let Some(p) = p else {
        return Value::Null;
    };
    let film = p.film();
    json!({
        "id":p.id(),"title":film.title,"state":format!("{:?}",film.state).to_lowercase(),
        "position_ms":ms(film.position),"duration_ms":film.length.map(ms),
        "sound":p.selection().sound,"subtitles":p.selection().subtitles,"dropped_frames":p.dropped()
    })
}

impl Room {
    fn status(&self, p: Option<&Controller>) -> Value {
        let offered = self
            .assistants
            .offer
            .as_deref()
            .filter(|_| p.is_none())
            .map(
                |s| json!({"id":s.title.item.id,"title":s.title.item.name,"resume_ms":ms(s.from)}),
            );
        json!({"visit":self.ticket,"revision":self.revision,"can_read":true,
            "can_control":self.access==Access::Control,"offline":false,
            "open_title":offered,"playing":playing(p),"connected":self.assistants.count()})
    }

    fn plan(&mut self, client: u64, args: &Value, p: Option<&Controller>) -> Value {
        self.assistants.plans.remove(&client);
        let (Some(id), Some(action)) = (identifier(args), Action::read(args)) else {
            return error("invalid_arguments");
        };
        if !action.allowed(id, self.assistants.offer.as_deref(), p) {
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
            "requires_confirmation":true,"affects":"current Player visit and Jellyfin progress"})
    }

    fn take_plan(
        &mut self,
        client: u64,
        args: &Value,
        p: Option<&Controller>,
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
                .allowed(&plan.id, self.assistants.offer.as_deref(), p)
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
                        if action == Action::Start {
                            offer.from = Duration::ZERO;
                        }
                        UnixStream::connect(&self.door)
                            .and_then(|link| self.transport.start(link, *offer, now))
                            .is_ok()
                    }
                    Action::Play | Action::Pause | Action::Seek { .. } | Action::Stop => {
                        let order = match action {
                            Action::Play => Order::Play,
                            Action::Pause => Order::Pause,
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
                        let Some(mut selection) = p.map(Controller::selection) else {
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
    use crate::{library::Library, pages::Selection, sample::Sample};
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
        room.assistants.offer = Some(Box::new(Start {
            from: title.item.position,
            title,
            selected: Selection::default(),
        }));
        room
    }

    #[test]
    fn subtitles_in_the_picture_count_with_the_first_picture() {
        use lumo_line::cast::media::{Kind, Message};
        let now = Instant::now();
        let start = *selected().assistants.offer.unwrap();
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
        let title = *room.assistants.offer.take().unwrap();
        let now = Instant::now();
        let mut p = Controller::new(title, 9, 0, now);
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
        let offer = room.assistants.offer.as_ref().unwrap();
        let args = json!({"id":offer.title.item.id,"action":"resume"});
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
