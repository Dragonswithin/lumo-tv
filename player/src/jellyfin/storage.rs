// SPDX-License-Identifier: GPL-2.0-or-later
//! What Player keeps of a login to Jellyfin, in a file of `logins`. No pending codes on disk.
use super::{Active, Client, Jellyfin, RootCertStore, Session, id, text};
use crate::logins::{Place, denied, random_id};
use crate::pace::Latest;
use serde::{Deserialize, Serialize};
use std::io::Result;
use std::sync::Arc;

impl Jellyfin {
    /// With the login of this place, if there is one.
    pub(crate) fn saved(place: Place, roots: Arc<RootCertStore>) -> Result<Self> {
        let mut app = if let Some(saved) = place.read::<Saved>()? {
            let active = saved.restore(&roots)?;
            let mut app = Self::new(saved.device, roots);
            app.session = Session::Active(active);
            app
        } else {
            Self::new(random_id()?, roots)
        };
        app.storage = Some(place);
        Ok(app)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Saved {
    pub address: String,
    pub server: String,
    pub name: String,
    pub device: String,
    pub user_id: String,
    pub user: String,
    pub token: String,
}

impl Saved {
    fn restore(&self, roots: &Arc<RootCertStore>) -> Result<Active> {
        for value in [&self.server, &self.user_id, &self.device, &self.token] {
            id(value).map_err(|_| denied())?;
        }
        for value in [&self.name, &self.user] {
            if text(&value.as_str().into(), 64).as_ref() != Some(value) {
                return Err(denied());
            }
        }
        let client = Client::new(&self.address, &self.device, roots.clone())?;
        if client.address() != self.address {
            return Err(denied());
        }
        Ok(Active {
            name: self.name.clone(),
            user: self.user.clone(),
            user_id: self.user_id.clone(),
            client: client.clone().signed(&self.token)?,
            check: Some((client, self.server.clone())),
            opened: None,
            edition: None,
            played_edition: None,
            progress_on_listing: false,
            playing: None,
            pace: Latest::default(),
        })
    }
}

#[test]
fn a_saved_name_opens_again_however_the_server_wrote_it() {
    let room = crate::logins::tests::Room::new("names");
    let long = format!("{} at the harbor", "x".repeat(63));
    for name in [long.as_str(), "Films \u{200b}", "\u{feff} Films"] {
        let key = "a".repeat(32);
        let saved = Saved {
            address: "http://127.0.0.1:8096".into(),
            server: key.clone(),
            name: text(&name.into(), 64).unwrap(),
            device: key.clone(),
            user_id: key.clone(),
            user: "Viewer".into(),
            token: key,
        };
        let [place, ..] = room.places();
        place.save(&saved).unwrap();
        let opened = Jellyfin::saved(place, RootCertStore::empty().into());
        assert!(opened.is_ok(), "{name:?}");
    }
}
