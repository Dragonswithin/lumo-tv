// SPDX-License-Identifier: GPL-2.0-or-later
//! A phone's browse request does not own the display. Keep only the
//! newest request per phone and never queue more than one at Player.
use super::{Fields, NO_VALUE, Tv};
use crate::guest::{Ask, Reply};
use crate::settings::general::{PHONE_CONTROL, PLAYER};
use crate::tv::hub::{Begin, Launch};
use lumo_line::{
    json::{Value, read},
    page::Order,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod cursors;

const LIFE: Duration = Duration::from_secs(30);
const VISITS: usize = 2;
// The line server limits requests to 4 KiB. Keep replies small too:
// local sockets are nonblocking and close on backpressure.
pub(super) const REQUEST: usize = 4096;
const RESULT: usize = 64 * 1024;

#[derive(Clone, Default)]
pub(in crate::tv) struct Jobs {
    visits: Vec<Job>,
    cursors: cursors::Cursors,
    // If a phone leaves while the worker is reading, drain that reply
    // before dispatching again. It must not revive the canceled job.
    waiting: Option<Order>,
}

impl std::fmt::Debug for Jobs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Library jobs")
    }
}

#[derive(Clone)]
struct Job {
    visit: String,
    ticket: u64,
    seq: u32,
    until: Instant,
    order: Order,
    stage: Stage,
    begin: Option<Begin>,
}

#[derive(Clone)]
enum Stage {
    Queued,
    Sent,
    Launch(Launch),
    Ready(Arc<str>),
}

impl Job {
    fn result(&self) -> String {
        match &self.stage {
            Stage::Ready(line) => line.to_string(),
            _ => state("PENDING"),
        }
    }
}

impl Jobs {
    pub(in crate::tv) fn next(&self) -> Option<Instant> {
        self.visits
            .iter()
            .map(|v| v.until)
            .chain(self.cursors.next())
            .min()
    }

    pub(in crate::tv) fn after_sleep(&mut self) -> Self {
        Self {
            waiting: self.waiting.take(),
            // The previous owner socket closes and releases every cursor.
            ..Self::default()
        }
    }

    pub(in crate::tv) fn clear(&mut self) {
        self.visits.clear();
        self.cursors.expire(None);
    }

    pub(in crate::tv) fn stop_failed(&mut self) {
        for job in &mut self.visits {
            if matches!(&job.stage, Stage::Launch(plan) if plan.stopping()) {
                job.stage = Stage::Ready(state("UNAVAILABLE").into());
            }
        }
    }

    pub(in crate::tv) fn focus(
        &self,
        live: Option<u64>,
        frame: u64,
        name: &str,
        page: &lumo_line::page::Page,
        now: Instant,
    ) -> Option<usize> {
        self.visits.iter().find_map(|job| match &job.stage {
            Stage::Launch(plan) if Some(job.ticket) == live && now < job.until => {
                plan.focus(frame, name, page)
            }
            _ => None,
        })
    }

    fn exchange(
        &mut self,
        call: Call<'_>,
        now: Instant,
        allowed: bool,
    ) -> Result<String, &'static str> {
        let index = self.visits.iter().position(|j| j.visit == call.visit);
        let Some(seq) = call.seq else {
            if let Some(i) = index {
                self.visits.remove(i);
            }
            return Ok(state("CLOSED"));
        };
        if let Some(i) = index {
            let previous = &self.visits[i];
            if seq == previous.seq {
                if call
                    .order
                    .as_ref()
                    .is_some_and(|order| *order != previous.order)
                {
                    return Err(NO_VALUE);
                }
                return Ok(previous.result());
            }
            if seq < previous.seq || call.order.is_none() {
                return Ok(state("STALE"));
            }
            // Put a replacement behind the other phone's queued job.
            self.visits.remove(i);
        }
        let Some(order) = call.order else {
            return Ok(state("STALE"));
        };
        if self.visits.len() >= VISITS {
            return Ok(state("BUSY"));
        }
        if !allowed {
            return Ok(state("UNAVAILABLE"));
        }
        self.visits.push(Job {
            begin: call.begin,
            ticket: call.ticket,
            visit: call.visit.to_owned(),
            seq,
            until: now + LIFE,
            order,
            stage: Stage::Queued,
        });
        Ok(state("PENDING"))
    }
}

pub(in crate::tv) fn handle(text: &str) -> bool {
    text.len() == 32
        && text
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

struct Call<'a> {
    ticket: u64,
    visit: &'a str,
    seq: Option<u32>,
    order: Option<Order>,
    begin: Option<Begin>,
}

impl<'a> Call<'a> {
    fn read(fields: &'a Fields, tv: &Tv) -> Option<Self> {
        let text = fields.text("ticket")?;
        let ticket: u64 = text.parse().ok()?;
        let visit = fields.text("visit")?;
        if ticket == 0 || ticket.to_string() != text || !handle(visit) {
            return None;
        }
        let seq = match fields.0.len() {
            3 => None,
            4 if fields.get("touch") == Some(&Value::Flag(true)) => None,
            4 | 6 => {
                let Value::Number(n) = fields.get("seq")? else {
                    return None;
                };
                Some(u32::try_from(*n).ok().filter(|n| *n != 0)?)
            }
            _ => return None,
        };
        let mut begin = None;
        let order = if fields.0.len() == 6 {
            let Value::Flag(radio) = fields.get("radio")? else {
                return None;
            };
            let body = fields.text("body")?;
            let object = serde_json::from_str::<serde_json::Value>(body).ok()?;
            // Phone validates each operation. Bind its flat normalized
            // request to this visit and sequence before making a page.
            if object.as_object()?.len() != read(body)?.len()
                || object["VERSION"] != 1
                || object["VISIT"] != visit
                || object["SEQ"] != seq?
            {
                return None;
            }
            match object["OP"].as_str()? {
                "LIST" | "SEARCH" | "TITLE" => {}
                "ART"
                    if !radio
                        && object.as_object()?.len() == 5
                        && handle(object["REF"].as_str()?) => {}
                "PLAY" => begin = Some(Begin::read(tv, &object)?),
                _ => return None,
            }
            if let Some(ticket) = tv.player_visit() {
                let id = format!("library {ticket} {} {object}", u8::from(*radio));
                let order = Order::Page(id);
                if order.line().len() > REQUEST {
                    return None;
                }
                Some(order)
            } else {
                None
            }
        } else {
            None
        };
        Some(Self {
            begin,
            ticket,
            visit,
            seq,
            order,
        })
    }
}

fn result(body: &str) -> String {
    Value::Object(vec![("result", body.into())]).to_string()
}

fn state(word: &str) -> String {
    result(&format!(r#"{{"STATE":"{word}"}}"#))
}

fn from_player(lines: &[String], begin: Option<&Begin>) -> Option<Stage> {
    let [body, end] = lines else {
        return None;
    };
    if end != r#"{"done":"page"}"# || body.len() > RESULT {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let kind = value["STATE"].as_str()?;
    if kind == "OPEN" {
        return Some(Stage::Launch(begin?.accept(&value)?));
    }
    if kind == "STARTED"
        || value.get("PAGE").is_some()
        || value.get("ACTION").is_some()
        || begin.is_some() && !matches!(kind, "CLOSED" | "BUSY" | "UNAVAILABLE" | "STALE")
    {
        return None;
    }
    if value.get("VERSION").is_some() || value.get("SEQ").is_some() {
        return None;
    }
    let line = result(body);
    (line.len() <= RESULT).then(|| Stage::Ready(line.into()))
}

impl Tv {
    fn browse_ticket(&self) -> Option<u64> {
        self.library_ticket()
            .filter(|_| self.parts.contains(&&PHONE_CONTROL) && self.value(&PHONE_CONTROL) != 0)
    }

    pub(in crate::tv) fn expire_library_jobs(&mut self, now: Instant) {
        if self.library_jobs.visits.is_empty() && self.library_jobs.cursors.next().is_none() {
            return;
        }
        let ticket = self.browse_ticket();
        self.library_jobs.cursors.expire(ticket.map(|t| (t, now)));
        self.library_jobs
            .visits
            .retain(|j| j.until > now && Some(j.ticket) == ticket);
    }

    pub(super) fn library_job(
        &mut self,
        fields: &Fields,
        now: Instant,
    ) -> Result<String, &'static str> {
        let call = Call::read(fields, self).ok_or(NO_VALUE)?;
        self.expire_library_jobs(now);
        match self.browse_ticket() {
            None => Ok(state("CLOSED")),
            Some(ticket) if ticket != call.ticket => Ok(state("STALE")),
            Some(ticket) => {
                let owner = self.player_visit().ok_or(NO_VALUE)?;
                let visit = call.visit;
                let seq = call.seq;
                if call.order.is_none()
                    && let Some(seq) = seq
                {
                    self.advance_library_call(visit, seq, now);
                }
                let allowed = call.begin.as_ref().is_none_or(|b| b.ready(self));
                let jobs = &mut self.library_jobs;
                if fields.get("touch").is_some() {
                    jobs.cursors.touch(visit, now);
                    return Ok(state("READY"));
                }
                if seq.is_none() {
                    jobs.cursors.end(visit);
                } else if call.order.is_some() && !jobs.cursors.has_room(visit) {
                    return Ok(state("BUSY"));
                }
                let answer = jobs.exchange(call, now, allowed)?;
                if jobs
                    .visits
                    .iter()
                    .any(|j| j.visit == visit && Some(j.seq) == seq)
                {
                    jobs.cursors.browse(owner, ticket, visit, now);
                }
                Ok(answer)
            }
        }
    }

    // The phone rechecks access and the identity of the controller before every poll.
    // Neither worker completion nor a display acknowledgment can authorize a start.
    fn advance_library_call(&mut self, visit: &str, seq: u32, now: Instant) {
        let Some(i) = self
            .library_jobs
            .visits
            .iter()
            .position(|job| job.visit == visit && job.seq == seq)
        else {
            return;
        };
        if let Stage::Launch(mut plan) = self.library_jobs.visits[i].stage.clone() {
            self.library_jobs.visits[i].stage = match plan.advance(self, now) {
                Some(data) => Stage::Ready(result(&data.to_string()).into()),
                None => Stage::Launch(plan),
            };
        }
    }

    pub(in crate::tv) fn send_library_job(&mut self) -> Option<Ask> {
        if self.library_jobs.waiting.is_some() || self.library_jobs.visits.is_empty() {
            return None;
        }
        let ticket = self.browse_ticket()?;
        let job = self
            .library_jobs
            .visits
            .iter_mut()
            .find(|v| v.ticket == ticket && matches!(v.stage, Stage::Queued))?;
        job.stage = Stage::Sent;
        self.library_jobs.waiting = Some(job.order.clone());
        Some(Ask {
            part: &PLAYER,
            order: job.order.clone(),
        })
    }

    pub(in crate::tv) fn hear_library_job(&mut self, reply: &Reply, now: Instant) -> bool {
        if !reply.ask.library_job() {
            return false;
        }
        if self.library_jobs.waiting.as_ref() != Some(&reply.ask.order) {
            return true;
        }
        self.library_jobs.waiting = None;
        self.expire_library_jobs(now);
        if let Some(job) = self
            .library_jobs
            .visits
            .iter_mut()
            .find(|v| matches!(v.stage, Stage::Sent) && v.order == reply.ask.order)
        {
            job.stage = reply
                .lines
                .as_deref()
                .and_then(|lines| from_player(lines, job.begin.as_ref()))
                .unwrap_or_else(|| Stage::Ready(state("UNAVAILABLE").into()));
        }
        true
    }
}
