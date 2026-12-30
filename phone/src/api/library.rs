// SPDX-License-Identifier: GPL-2.0-or-later
//! A paired controller can ask for a decision on the TV, never supply it.
//! There is no link between this permission and Player's assistant access.
use super::{Fields, Interface, Program, Refusal, Reply, Request, Rights, Value, json};
use crate::{
    chance,
    phones::{Access, Phones},
};
use lumo_line::json::{hex, read};
use std::time::{Duration, Instant};

mod wire;

pub(crate) const PATH: &str = "/lumo/player/library";
const LIFE: Duration = Duration::from_secs(30);
const ALLOW: &str = "ALLOW_ON_TV";
const INVALID: Refusal = Refusal::INVALID_PARAMETER;

#[derive(Default)]
pub(crate) struct Visits(Vec<Visit>);

struct Visit {
    alias: String,
    ticket: String,
    handle: String,
    next: u32,
    last: Option<Operation>,
    seen: Instant,
    granted: bool,
    browsing: bool,
}

struct Operation {
    seq: u32,
    sent: Instant,
    body: Value,
    result: Value,
}

impl Operation {
    fn pending(&self) -> bool {
        self.result["STATE"] == "PENDING"
    }

    fn progress(
        &mut self,
        base: &mut dyn Program,
        ticket: &str,
        visit: &str,
        start: bool,
        radio: bool,
    ) -> Result<Value, Refusal> {
        if self.result["STATE"] == "BUSY" {
            return Ok(self.result.clone());
        }
        if !wire::fits(&self.body, radio) {
            return Ok(status(self.seq, "UNAVAILABLE"));
        }
        // Base can invalidate a USB answer while the rest of this visit
        // stays valid. A duplicate only reads Base's retained answer.
        if self.pending()
            || matches!(
                self.result["STATE"].as_str(),
                Some("PAGE" | "TITLE" | "ART")
            )
        {
            let result = wire::get(base, ticket, visit, self.seq, &self.body, start, radio)?;
            self.result = result;
        }
        Ok(self.result.clone())
    }
}

impl Visit {
    fn cancel(&self, base: &mut dyn Program) {
        if self.browsing {
            let _ =
                base.tell(&json!({"order":"library-job","ticket":self.ticket,"visit":self.handle}));
        }
    }

    fn active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.seen) < LIFE && self.next != 0
    }

    fn retain_access(&self, phones: &Phones) -> bool {
        phones
            .list()
            .iter()
            .any(|p| p.rights == Rights::Control && p.alias() == self.alias)
            && (!self.granted || phones.library_access(&self.alias) == Access::Allowed)
    }
}

impl Visits {
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.0
            .iter()
            .map(|v| v.last.as_ref().map_or(v.seen, |op| op.sent.min(v.seen)) + LIFE)
            .min()
    }

    pub(super) fn expire(&mut self, base: &mut dyn Program, now: Instant) {
        self.0.retain_mut(|v| {
            if !v.active(now) {
                v.cancel(base);
                return false;
            }
            if v.last.as_ref().is_some_and(|op| op.sent + LIFE <= now) {
                v.last = None;
            }
            true
        });
    }

    pub(super) fn end(&mut self, base: &mut dyn Program) {
        for v in self.0.drain(..) {
            v.cancel(base);
        }
    }

    pub(super) fn refresh(&mut self, phones: &Phones, base: &mut dyn Program, now: Instant) {
        self.0.retain(|v| {
            let live = v.retain_access(phones) && v.active(now);
            if !live {
                v.cancel(base)
            }
            live
        });
    }
}

pub(super) fn answer(
    api: &mut Interface,
    req: &Request,
    query: &str,
    now: Instant,
    radio: bool,
) -> Reply {
    match exchange(api, req, query, now, radio) {
        Ok(item) => {
            let cap = if radio {
                4096
            } else if item["STATE"] == "ART" {
                34 * 1024
            } else {
                16384
            };
            let seq = item["SEQ"].as_u64();
            let reply = Reply::new(PATH, Ok(()), Fields::from_iter([("ITEM".into(), item)]));
            if reply.body.to_string().len() > cap
                && let Some(seq) = seq
            {
                return Reply::new(
                    PATH,
                    Ok(()),
                    Fields::from_iter([("ITEM".into(), status(seq as u32, "UNAVAILABLE"))]),
                );
            }
            reply
        }
        Err(why) => Reply::new(PATH, Err(why), Fields::new()),
    }
}

fn tag(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

struct Call {
    handle: String,
    seq: u32,
    body: Option<Value>,
}

fn parse(req: &Request, query: &str) -> Result<Option<Call>, Refusal> {
    let (handle, seq, body) = match req.method.as_str() {
        "GET" if req.body.is_empty() && query.is_empty() => return Ok(None),
        "GET" if req.body.is_empty() => {
            let (h, n) = query
                .strip_prefix("VISIT=")
                .and_then(|s| s.split_once("&SEQ="))
                .ok_or(INVALID)?;
            let seq = n.parse::<u32>().map_err(|_| INVALID)?;
            if n != seq.to_string() {
                return Err(INVALID);
            }
            (h.to_owned(), seq, None)
        }
        "PUT" if query.is_empty() && req.body.len() <= 4096 => {
            let obj: Value = serde_json::from_slice(&req.body).map_err(|_| INVALID)?;
            let len = obj.as_object().ok_or(INVALID)?.len();
            let raw = std::str::from_utf8(&req.body).map_err(|_| INVALID)?;
            // Only a flat object. Reject repeated fields as well as hidden choices.
            if obj["VERSION"] != 1
                || read(raw).is_none_or(|v| v.len() != len)
                || !wire::valid(&obj, len)
            {
                return Err(INVALID);
            }
            let handle = obj["VISIT"].as_str().ok_or(INVALID)?.to_owned();
            let seq = obj["SEQ"]
                .as_u64()
                .and_then(|v| v.try_into().ok())
                .ok_or(INVALID)?;
            (handle, seq, Some(obj))
        }
        "GET" | "PUT" => return Err(INVALID),
        _ => return Err(Refusal::NOT_SUPPORTED),
    };
    if !tag(&handle) || seq == 0 {
        return Err(INVALID);
    }
    Ok(Some(Call { handle, seq, body }))
}

fn base_ticket(base: &mut dyn Program, order: &Value) -> Result<Option<String>, Refusal> {
    let lines = base.ask(order)?;
    let [line] = lines.as_slice() else {
        return Err(Refusal::FAILURE);
    };
    match line.get("library") {
        Some(Value::Null) => Ok(None),
        Some(Value::String(s))
            if s.parse::<u64>()
                .is_ok_and(|n| n != 0 && s == &n.to_string()) =>
        {
            Ok(Some(s.clone()))
        }
        _ => Err(Refusal::FAILURE),
    }
}

fn status(seq: u32, state: &str) -> Value {
    json!({"VERSION":1,"SEQ":seq,"STATE":state})
}

fn exchange(
    api: &mut Interface,
    req: &Request,
    query: &str,
    now: Instant,
    radio: bool,
) -> Result<Value, Refusal> {
    let call = parse(req, query)?;
    let phone = req
        .key
        .as_deref()
        .and_then(|key| api.phones.find(key))
        .filter(|p| p.rights == Rights::Control)
        .ok_or(Refusal::REQUIRES_PAIRING)?;
    let alias = phone.alias();
    let access = api.phones.library_access(&alias);
    let allowed = access == Access::Allowed;
    let state = if allowed { "READY" } else { ALLOW };
    let base = &mut *api.base;
    let ticket = match base_ticket(base, &json!({"order":"library"})) {
        Ok(ticket) => ticket,
        Err(why) => {
            // This may already be a retry or poll. Without a live ticket
            // never return library data, nor imply that a PUT was refused.
            if let Some(call) = &call
                && let Some(last) = api
                    .library
                    .0
                    .iter()
                    .find(|v| v.alias == alias && v.handle == call.handle && v.active(now))
                    .and_then(|v| v.last.as_ref())
                    .filter(|op| {
                        op.seq == call.seq && now.saturating_duration_since(op.sent) < LIFE
                    })
            {
                if call.body.as_ref().is_some_and(|b| b != &last.body) {
                    return Err(INVALID);
                }
                return Ok(status(
                    call.seq,
                    if last.result["STATE"] == "BUSY" {
                        "BUSY"
                    } else {
                        "PENDING"
                    },
                ));
            }
            return Err(why);
        }
    };
    let Some(ticket) = ticket else {
        api.library.0.clear();
        return Ok(call.map_or_else(
            || json!({"VERSION":1,"STATE":"CLOSED"}),
            |c| status(c.seq, "CLOSED"),
        ));
    };
    api.library.refresh(&api.phones, base, now);
    let visits = &mut api.library.0;
    visits.retain(|v| v.ticket == ticket);
    let index = visits.iter().position(|v| v.alias == alias);
    if let Some(c) = call {
        let Some(v) = index
            .map(|i| &mut visits[i])
            .filter(|v| v.handle == c.handle)
        else {
            return Ok(status(
                c.seq,
                if !allowed && c.body.is_none() {
                    ALLOW
                } else {
                    "STALE"
                },
            ));
        };
        v.seen = now;
        v.granted = allowed;
        if let Some(last) = &mut v.last
            && last.seq == c.seq
            && now.saturating_duration_since(last.sent) < LIFE
        {
            if c.body.as_ref().is_some_and(|b| b != &last.body) {
                return Err(INVALID);
            }
            return last.progress(base, &ticket, &v.handle, false, radio);
        }
        let Some(body) = c.body else {
            return Ok(status(c.seq, "STALE"));
        };
        if c.seq != v.next {
            return Err(INVALID);
        }
        let ask = body["OP"] == "ASK";
        if body["OP"] != "ART" && !wire::fits(&body, radio) {
            return Err(INVALID);
        }
        if let Some(last) = &mut v.last
            && last.pending()
            && now.saturating_duration_since(last.sent) < LIFE
        {
            // The previous controller connection may have gone away right
            // after PLAY. Read its outcome before admitting a new sequence.
            if last.body["OP"] == "PLAY" {
                last.progress(base, &ticket, &v.handle, false, radio)?;
                if last.pending() {
                    return Err(Refusal::BUSY);
                }
            } else if ask || body["OP"] == "ART" {
                return Err(Refusal::BUSY);
            }
        }
        v.next = v.next.wrapping_add(1);
        let result = status(
            c.seq,
            if ask || !allowed {
                state
            } else if radio && body["OP"] == "ART" {
                "UNAVAILABLE"
            } else {
                "PENDING"
            },
        );
        // Reserve the sequence before crossing the process boundary. Even
        // after a lost reply, a duplicate can only poll, never start again.
        let last = v.last.insert(Operation {
            seq: c.seq,
            sent: now,
            body,
            result: result.clone(),
        });
        if !ask {
            if !allowed {
                return Ok(result);
            }
            v.browsing = true;
            return last.progress(base, &ticket, &v.handle, true, radio);
        }
        if !allowed
            && access != Access::Twice
            && api.pairing.deadline().is_none()
            && !api.phones.temporary()
        {
            let order =
                json!({"order":"library","ticket":ticket,"ask":alias,"name":phone.display_name()});
            let Ok(current) = base_ticket(base, &order) else {
                // ASK is reserved too. The next poll reads the local
                // decision without asking the question a second time.
                return Ok(status(c.seq, "PENDING"));
            };
            if current.as_ref() != Some(&ticket) {
                visits.clear();
                return Ok(status(
                    c.seq,
                    if current.is_some() { "STALE" } else { "CLOSED" },
                ));
            }
        }
        return Ok(result);
    }
    let v = match index {
        Some(i) => &mut visits[i],
        None => {
            if visits.len() >= 2 {
                return Err(Refusal::BUSY);
            }
            let handle = hex(&chance::random::<16>().map_err(|_| Refusal::FAILURE)?);
            visits.push(Visit {
                alias,
                ticket,
                handle,
                next: 1,
                last: None,
                seen: now,
                granted: allowed,
                browsing: false,
            });
            visits.last_mut().unwrap()
        }
    };
    // The five-second status read keeps the cursor alive, but never
    // extends the lifetime of an old answer or refreshes a list.
    if v.browsing {
        base.tell(&json!({"order":"library-job","ticket":v.ticket,"visit":v.handle,"touch":true}))?;
    }
    v.seen = now;
    v.granted = allowed;
    Ok(json!({"VERSION":1,"STATE":state,"VISIT":v.handle,"NEXT":v.next}))
}

#[cfg(test)]
mod tests;
