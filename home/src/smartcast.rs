// SPDX-License-Identifier: GPL-2.0-or-later
//! The part of the SmartCast interface that Lumo answers itself, and for whom.
//!
//! settings.rs, keys.rs, state.rs and apps.rs each know their own paths. `answer` is the
//! only way to them for a program that serves requests, because it also decides
//! who may ask: a paired phone everything, anyone else only the two questions in
//! `OPEN`. The caller finds out whether a request comes from a paired phone, and
//! asks here last, because a path that none of them knows is refused as unknown.
//! Pairing itself, the choice of an input and Lumo's own pages are not here.
use crate::fastcgi::Outcome;
use crate::remote::POWER;
use crate::state::{self, DEVICE};
use crate::status::Refusal;
use crate::tv::{Reply, Tv};
use crate::{apps, keys, settings};
use serde_json::Map;

/// What a phone may ask before it is paired.
const OPEN: [&str; 2] = [DEVICE, POWER];

/// Answer a request. Only a client without a pairing gets `Outcome::Unpaired`.
pub fn answer(
    tv: &mut impl Tv,
    paired: bool,
    method: &str,
    uri: &str,
    body: &[u8],
) -> Result<Reply, Outcome> {
    if !paired && !(method == "GET" && OPEN.contains(&uri)) {
        return Err(Outcome::Unpaired);
    }
    let known = settings::answer(tv, method, uri, body)
        .or_else(|| keys::answer(tv, method, uri, body))
        .or_else(|| state::answer(tv, method, uri))
        .or_else(|| apps::answer(tv, method, uri, body));
    Ok(known.unwrap_or_else(|| {
        let path = uri.split('?').next().unwrap_or_default();
        Reply::new(path, Err(Refusal::URI_NOT_FOUND), Map::new())
    }))
}
