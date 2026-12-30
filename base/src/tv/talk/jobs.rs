// SPDX-License-Identifier: GPL-2.0-or-later
//! A phone's browse request does not own the display. Keep only the
//! newest request per phone and never queue more than one at Player.
use super::{Fields, NO_VALUE, Tv};
use crate::guest::{Ask, Reply};
use crate::settings::general::{PHONE_CONTROL, PLAYER};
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
}

#[derive(Clone)]
enum Stage {
    Queued,
    Sent,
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

    fn exchange(&mut self, call: Call<'_>, now: Instant) -> Result<String, &'static str> {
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
        self.visits.push(Job {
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

struct Call<'a> {
    ticket: u64,
    visit: &'a str,
    seq: Option<u32>,
    order: Option<Order>,
}

impl<'a> Call<'a> {
    fn read(fields: &'a Fields, player: Option<u64>) -> Option<Self> {
        let text = fields.text("ticket")?;
        let ticket: u64 = text.parse().ok()?;
        let visit = fields.text("visit")?;
        if ticket == 0
            || ticket.to_string() != text
            || visit.len() != 32
            || !visit
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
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
                || !matches!(object["OP"].as_str(), Some("LIST" | "SEARCH" | "TITLE"))
            {
                return None;
            }
            if let Some(ticket) = player {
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

fn from_player(lines: &[String]) -> Option<String> {
    let [body, end] = lines else {
        return None;
    };
    if end != r#"{"done":"page"}"# || body.len() > RESULT {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value["STATE"].as_str()?;
    if value.get("VERSION").is_some() || value.get("SEQ").is_some() {
        return None;
    }
    let line = result(body);
    (line.len() <= RESULT).then_some(line)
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
        let call = Call::read(fields, self.player_visit()).ok_or(NO_VALUE)?;
        self.expire_library_jobs(now);
        match self.browse_ticket() {
            None => Ok(state("CLOSED")),
            Some(ticket) if ticket != call.ticket => Ok(state("STALE")),
            Some(ticket) => {
                let owner = self.player_visit().ok_or(NO_VALUE)?;
                let visit = call.visit;
                let seq = call.seq;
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
                let answer = jobs.exchange(call, now)?;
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
            let line = reply
                .lines
                .as_deref()
                .and_then(from_player)
                .unwrap_or_else(|| state("UNAVAILABLE"));
            job.stage = Stage::Ready(line.into());
        }
        true
    }
}
