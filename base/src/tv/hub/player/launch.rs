// SPDX-License-Identifier: GPL-2.0-or-later
//! A paired phone first obtains a private, one-use destination from Player.
//! Opening that destination and choosing the row each require another
//! authenticated poll. A delayed response can never start playback by itself.
use super::{Choice, Key, Page, Request, Tv, Value, player};
use crate::tv::talk::jobs::handle;
use serde_json::{Value as Json, json};
use std::time::Instant;

pub(super) fn private(page: &str) -> bool {
    page.strip_prefix("title.phone-")
        .or_else(|| page.strip_prefix("list.phone-"))
        .is_some_and(handle)
}

// The first group uses the launch name. Later groups carry the same
// random name and the group's canonical zero-based number.
fn group(page: &str) -> Option<&str> {
    let group = page.strip_prefix("list.phone-")?;
    let token = if let Some((token, number)) = group.split_once('.') {
        if number.parse::<u32>().ok()?.to_string() != number {
            return None;
        }
        token
    } else {
        group
    };
    handle(token).then_some(token)
}

pub(super) fn beside(previous: &str, next: &str) -> bool {
    if !previous.starts_with("list.phone-") && !next.starts_with("list.phone-") {
        return true;
    }
    group(previous).is_some_and(|id| group(next) == Some(id))
}

/// What was on screen when the person asked. Pointer focus can change
/// without a new frame number, so compare both.
#[derive(Clone)]
pub(in crate::tv) struct Begin {
    frame: u64,
    focus: Option<usize>,
    previous: Option<String>,
    photo: bool,
    resume: bool,
}

impl Begin {
    pub(in crate::tv) fn read(tv: &Tv, body: &Json) -> Option<Self> {
        if body.as_object()?.len() != 7
            || !handle(body["LIST"].as_str()?)
            || !handle(body["REF"].as_str()?)
        {
            return None;
        }
        let resume = match body["MODE"].as_str()? {
            "START" => false,
            "RESUME" => true,
            _ => return None,
        };
        Some(Self {
            frame: tv.hub_ticket,
            focus: tv.hub.as_ref().and_then(|v| v.focus),
            previous: tv.replaceable_item(),
            photo: tv
                .hub
                .as_ref()
                .and_then(|v| v.player.as_ref()?.photo.as_ref())
                .is_some(),
            resume,
        })
    }

    pub(in crate::tv) fn ready(&self, tv: &Tv) -> bool {
        self.frame == tv.hub_ticket
            && self.focus == tv.hub.as_ref().and_then(|v| v.focus)
            && available(tv, self.previous.as_deref(), self.photo)
    }

    pub(in crate::tv) fn accept(&self, value: &Json) -> Option<Launch> {
        if value.as_object()?.len() != 4 || value["STATE"] != "OPEN" {
            return None;
        }
        let page = value["PAGE"].as_str()?;
        if !private(page) {
            return None;
        }
        let action = match value["ACTION"].as_str()? {
            "START" if !self.resume => Some("start"),
            "RESUME" if self.resume => Some("resume"),
            "PHOTO" if !self.resume && page.starts_with("list.") => None,
            _ => return None,
        };
        let row = value["ROW"].as_u64()?.try_into().ok()?;
        Some(Launch {
            page: page.into(),
            row,
            action,
            step: Step::Open(self.clone()),
        })
    }
}

fn available(tv: &Tv, previous: Option<&str>, photo: bool) -> bool {
    tv.foreground().as_deref() == Some(player::ID)
        && !tv.library_open()
        && tv.hub.as_ref().is_some_and(|v| {
            v.pending.is_none()
                && v.player.as_ref().is_some_and(|p| {
                    p.photo.is_some() == photo
                        && p.typing.is_none()
                        && p.poll.is_none()
                        && match previous {
                            Some(id) => tv.replaceable_item().as_deref() == Some(id),
                            None => !tv.player_has_media() && p.movie.film().is_none(),
                        }
                })
        })
}

#[derive(Clone)]
enum Step {
    Open(Begin),
    Stopping { number: u64, frame: u64 },
    Arriving(u64),
    Photo(u64),
    Starting { number: u64, frame: u64 },
}

#[derive(Clone)]
pub(in crate::tv) struct Launch {
    page: String,
    row: usize,
    action: Option<&'static str>,
    step: Step,
}

impl Launch {
    pub(in crate::tv) fn stopping(&self) -> bool {
        matches!(self.step, Step::Stopping { .. })
    }

    fn matches(&self, page: &Page) -> bool {
        let Some(row) = page.rows.get(self.row) else {
            return false;
        };
        row.obstacle.is_empty()
            && match self.action {
                // Choose carries an ID, so two rows with it would be ambiguous.
                Some(id) => {
                    row.id == id
                        && row.value == Value::Action
                        && page.rows.iter().filter(|r| r.id == id).count() == 1
                }
                None => matches!(row.value, Value::Photo(_)),
            }
    }

    pub(in crate::tv) fn focus(&self, frame: u64, name: &str, page: &Page) -> Option<usize> {
        (matches!(self.step, Step::Arriving(sent) if sent == frame)
            && self.page == name
            && self.matches(page))
        .then_some(self.row)
    }

    // None means still waiting. Caller has already checked the current
    // library ticket and membership of this exact visit and sequence.
    pub(in crate::tv) fn advance(&mut self, tv: &mut Tv, now: Instant) -> Option<Json> {
        let failed = || Some(json!({"STATE":"UNAVAILABLE"}));
        let Some(visit) = tv.hub.as_ref() else {
            return failed();
        };
        let Some(p) = visit.player.as_ref() else {
            return failed();
        };
        match &self.step {
            Step::Open(begin) => {
                if !begin.ready(tv) {
                    return failed();
                }
                if begin.previous.is_some() || begin.photo {
                    let number = p.movie.instance;
                    let stopped = if begin.photo {
                        tv.photo_key(Key::Back, now)
                    } else {
                        tv.movie_key(Key::Back, now)
                    };
                    if !stopped {
                        return failed();
                    }
                    // Photo Back restores its list here. Film Back waits
                    // for Nothing, then reloads the old page after saving
                    // the position. Request and reply each advance once.
                    let frame = tv.hub_ticket.wrapping_add(if begin.photo { 0 } else { 2 });
                    self.step = Step::Stopping { number, frame };
                    return None;
                }
                tv.ask_player(&self.page, None, now);
                self.step = Step::Arriving(tv.hub_ticket);
                None
            }
            Step::Stopping { number, frame } => {
                if p.movie.instance != *number {
                    return failed();
                }
                if tv.player_has_media() || visit.pending.is_some() {
                    return None;
                }
                if tv.hub_ticket != *frame {
                    return failed();
                }
                if !visit.presented {
                    return None;
                }
                if !available(tv, None, false) {
                    return failed();
                }
                tv.ask_player(&self.page, None, now);
                self.step = Step::Arriving(tv.hub_ticket);
                None
            }
            Step::Arriving(sent) => {
                if tv.hub_ticket == *sent && visit.pending.as_ref().is_some_and(|pending| {
                    matches!(&pending.request, Request::Page(id) if player::read_address(id) == Some((p.ticket, self.page.as_str())))
                }) {
                    return None;
                }
                if tv.hub_ticket != sent.wrapping_add(1)
                    || p.name != self.page
                    || visit.focus != Some(self.row)
                    || !self.matches(&visit.page)
                {
                    return failed();
                }
                if !visit.presented {
                    return None;
                }
                if !available(tv, None, false) {
                    return failed();
                }
                if let Some(action) = self.action {
                    let number = p.movie.instance.wrapping_add(1);
                    tv.ask_player(&self.page, Some((action.into(), Choice::Action)), now);
                    self.step = Step::Starting {
                        number,
                        frame: tv.hub_ticket,
                    };
                    None
                } else {
                    tv.open_photo(now);
                    self.step = Step::Photo(tv.hub_ticket);
                    None
                }
            }
            Step::Photo(frame) => {
                if tv.hub_ticket != *frame
                    || p.name != self.page
                    || p.photo.is_none()
                    || visit.focus != Some(self.row)
                {
                    return failed();
                }
                (visit.presented && visit.photo().is_some())
                    .then(|| json!({"STATE":"STARTED","ID":null}))
            }
            Step::Starting { number, frame } => {
                if let Some(id) = tv.launched_item(*number, &self.page) {
                    return Some(json!({"STATE":"STARTED","ID":id}));
                }
                if p.name != self.page
                    || p.movie.instance == *number && !tv.player_has_media()
                    || visit.pending.is_none() && tv.hub_ticket == *frame && !tv.player_has_media()
                {
                    return failed();
                }
                None
            }
        }
    }
}
