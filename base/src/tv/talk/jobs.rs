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
// An unanswered choice must never start later just because the phone
// keeps its browse cursor alive. Keep the outcome for the usual window.
const START: Duration = Duration::from_secs(10);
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
    presented: bool,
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
    // Only Player knows the source behind a phone's opaque references.
    // If removal races its reply, reject that reply only for USB.
    usb: bool,
    removed: bool,
}

#[derive(Clone)]
enum Stage {
    Queued,
    Sent,
    Launch(Launch),
    Ready(Arc<str>),
}

impl Job {
    fn playing(&self) -> bool {
        self.begin.is_some() && !matches!(self.stage, Stage::Ready(_))
    }

    fn deadline(&self) -> Instant {
        if self.playing() {
            self.until - (LIFE - START)
        } else {
            self.until
        }
    }

    fn result(&self) -> String {
        match &self.stage {
            Stage::Ready(line) => line.to_string(),
            _ => state("PENDING"),
        }
    }
}

impl Jobs {
    pub(in crate::tv) fn next(&self) -> Option<Instant> {
        if self.presented {
            return Some(Instant::now());
        }
        self.visits
            .iter()
            .map(Job::deadline)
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
        self.presented = false;
        self.cursors.expire(None);
    }

    pub(in crate::tv) fn presented(&mut self, frame: u64, photo: bool) {
        self.presented = self
            .visits
            .iter()
            .any(|job| matches!(&job.stage, Stage::Launch(plan) if plan.waits_for(frame, photo)));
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
        focus: Option<usize>,
        name: &str,
        page: &lumo_line::page::Page,
        now: Instant,
    ) -> Option<(usize, bool)> {
        self.visits.iter().find_map(|job| match &job.stage {
            Stage::Launch(plan) if Some(job.ticket) == live && now < job.deadline() => plan
                .focus(frame, focus, name, page)
                .map(|row| (row, job.usb)),
            _ => None,
        })
    }

    fn exchange(
        &mut self,
        call: Call<'_>,
        now: Instant,
        refusal: Option<&'static str>,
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
        if self.visits.len() >= VISITS
            || call.begin.is_some() && self.visits.iter().any(Job::playing)
        {
            return Ok(state("BUSY"));
        }
        if let Some(reason) = refusal {
            return Ok(state(reason));
        }
        self.visits.push(Job {
            begin: call.begin,
            ticket: call.ticket,
            visit: call.visit.to_owned(),
            seq,
            until: now + LIFE,
            order,
            stage: Stage::Queued,
            usb: false,
            removed: false,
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

fn from_player(lines: &[String], job: &mut Job) -> Option<Stage> {
    let [body, end] = lines else {
        return None;
    };
    if end != r#"{"done":"page"}"# || body.len() > RESULT {
        return None;
    }
    let mut value: serde_json::Value = serde_json::from_str(body).ok()?;
    let tag = value.as_object_mut()?.remove("USB");
    let kind = value["STATE"].as_str()?;
    if let Some(tag) = tag {
        if tag != true || !matches!(kind, "OPEN" | "PAGE" | "TITLE" | "ART") {
            return None;
        }
        if job.removed {
            return Some(Stage::Ready(state("STALE").into()));
        }
        job.usb = true;
    }
    let begin = job.begin.as_ref();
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
    let line = if job.usb {
        result(&value.to_string())
    } else {
        result(body)
    };
    (line.len() <= RESULT).then(|| Stage::Ready(line.into()))
}

impl Tv {
    /// An unplug does not change a server account or end a phone visit.
    /// A confirmed start is history. Invalidate only the drive's cached
    /// rows and pictures and a launch that still depends on this drive.
    pub(in crate::tv) fn remove_usb_jobs(&mut self, playing_usb: bool, now: Instant) -> bool {
        let mut cancel = false;
        for job in &mut self.library_jobs.visits {
            job.removed = true;
            if job.usb && job.begin.is_none() {
                job.stage = Stage::Ready(state("STALE").into());
            }
            cancel |= job.playing() && (job.usb || playing_usb);
        }
        if cancel {
            self.interrupt_launch(now);
        }
        self.library_jobs.visits.iter().any(Job::playing)
    }

    // Return true if an OK already in the queue would otherwise pick the
    // newly drawn row as a local choice during the cancellation itself.
    pub(in crate::tv) fn interrupt_launch(&mut self, now: Instant) -> bool {
        let shown = std::mem::take(&mut self.library_jobs.presented);
        let Some(job) = self.library_jobs.visits.iter_mut().find(|j| j.playing()) else {
            return false;
        };
        let failed = Stage::Ready(state("UNAVAILABLE").into());
        if let Stage::Launch(plan) = std::mem::replace(&mut job.stage, failed) {
            plan.interrupt(self, now);
        }
        shown
    }

    fn browse_ticket(&self) -> Option<u64> {
        self.library_ticket()
            .filter(|_| self.parts.contains(&&PHONE_CONTROL) && self.value(&PHONE_CONTROL) != 0)
    }

    pub(in crate::tv) fn expire_library_jobs(&mut self, now: Instant) {
        if self.library_jobs.visits.is_empty() && self.library_jobs.cursors.next().is_none() {
            return;
        }
        let ticket = self.browse_ticket();
        if let Some(job) = self.library_jobs.visits.iter().find(|job| job.playing())
            && (Some(job.ticket) != ticket || now >= job.deadline() || !self.launch_uncovered())
        {
            self.interrupt_launch(now);
        }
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
                if fields.get("touch").is_some() {
                    self.library_jobs.cursors.touch(visit, now);
                    return Ok(state("READY"));
                }
                if self.library_jobs.visits.iter().any(|j| {
                    j.visit == visit
                        && j.playing()
                        && seq.is_none_or(|n| n > j.seq && call.order.is_some())
                }) {
                    self.interrupt_launch(now);
                }
                let refusal = call.begin.as_ref().and_then(|b| b.refusal(self));
                let jobs = &mut self.library_jobs;
                if seq.is_none() {
                    jobs.cursors.end(visit);
                } else if call.order.is_some() && !jobs.cursors.has_room(visit) {
                    return Ok(state("BUSY"));
                }
                let answer = jobs.exchange(call, now, refusal)?;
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

    // Only a Player reply, a movie event or the exact display acknowledgment
    // can advance a launch. The accepted request supplies the authorization.
    pub(in crate::tv) fn advance_library_launch(&mut self, now: Instant) {
        let presented = std::mem::take(&mut self.library_jobs.presented);
        self.expire_library_jobs(now);
        let Some(i) = self
            .library_jobs
            .visits
            .iter()
            .position(|job| matches!(job.stage, Stage::Launch(_)))
        else {
            return;
        };
        if let Stage::Launch(mut plan) = self.library_jobs.visits[i].stage.clone() {
            self.library_jobs.visits[i].stage = match plan.advance(self, now, presented) {
                Some(data) => Stage::Ready(result(&data.to_string()).into()),
                None => Stage::Launch(plan),
            };
        }
    }

    pub(in crate::tv) fn after_library_draw(&mut self, now: Instant) {
        if self.library_jobs.presented {
            self.advance_library_launch(now);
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

    pub(in crate::tv) fn hear_library_job(&mut self, reply: &Reply) -> bool {
        if !reply.ask.library_job() {
            return false;
        }
        if self.library_jobs.waiting.as_ref() != Some(&reply.ask.order) {
            return true;
        }
        self.library_jobs.waiting = None;
        if let Some(job) = self
            .library_jobs
            .visits
            .iter_mut()
            .find(|v| matches!(v.stage, Stage::Sent) && v.order == reply.ask.order)
        {
            job.stage = reply
                .lines
                .as_deref()
                .and_then(|lines| from_player(lines, job))
                .unwrap_or_else(|| Stage::Ready(state("UNAVAILABLE").into()));
        }
        true
    }
}
