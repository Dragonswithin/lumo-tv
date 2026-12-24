// SPDX-License-Identifier: GPL-2.0-or-later
//! Small compatible subset of Lumo Remote's TV setup and key API. No
//! vendor service, analytics or credential files.
use crate::{
    handset::{Grant, Pairing},
    https::Request,
    pairing::{self, Store},
    tv::{INPUTS, Key, Page, Tv},
};
use serde_json::{Value, json};
use std::time::Instant;

const INPUT: &str = "/menu_native/dynamic/tv_settings/devices/current_input";
const INPUT_LIST: &str = "/menu_native/dynamic/tv_settings/devices/current_inputs";
const AUDIO: &str = "/menu_native/dynamic/tv_settings/audio";
const VOLUME: &str = "/menu_native/dynamic/tv_settings/audio/volume";
const MUTE: &str = "/menu_native/dynamic/tv_settings/audio/mute";
const BAD: &str = "INVALID_PARAMETER";
const DENIED: &str = "PAIRING_DENIED";
type Reply = Result<Value, &'static str>;

#[derive(Default)]
pub struct Remote {
    pairing: Pairing,
    auth: Option<Grant>,
    store: Option<Store>,
    login: Option<crate::jellyfin::Login>,
}

fn audio(tv: &Tv, volume: bool) -> Value {
    if volume {
        json!({"CNAME":"volume","NAME":"Volume","TYPE":"T_VALUE_ABS_V1","MINIMUM":0,
               "MAXIMUM":100,"VALUE":tv.volume,"HASHVAL":tv.volume})
    } else {
        json!({"CNAME":"mute","NAME":"Mute","TYPE":"T_LIST_V1","VALUE":if tv.muted{"On"}else{"Off"},
               "ELEMENTS":["Off","On"],"HASHVAL":u8::from(tv.muted)})
    }
}

impl Remote {
    pub fn open(&mut self) -> crate::Result<std::sync::Arc<rustls::ServerConfig>> {
        let service = pairing::start()?;
        self.store = service.store;
        self.auth = service.paired;
        Ok(service.tls)
    }

    pub fn restore(&self, tv: &mut Tv) {
        if let Some(grant) = self.auth {
            tv.choice = grant.link;
            tv.paired = Some(grant.link);
            if tv.wake_on_input {
                tv.select(tv.selected);
            } else {
                tv.page = Page::Home;
            }
        }
    }

    pub fn pin(&self) -> Option<&str> {
        self.pairing.pin()
    }
    pub fn expires(&self) -> Option<Instant> {
        self.pairing.expires()
    }
    pub fn expire(&mut self, tv: &Tv, now: Instant) {
        self.pairing
            .expire((tv.page == Page::Connect).then_some(tv.choice), now);
    }

    fn pair(&mut self, tv: &mut Tv, body: &Value, now: Instant) -> Reply {
        let (grant, response) = self.pairing.pair(tv.choice, body, now)?;
        self.auth = Some(grant);
        if let Some(store) = &self.store {
            store.save(grant);
        }
        if tv.paired.is_none() {
            self.restore(tv);
        } else {
            tv.paired = Some(tv.choice);
            tv.page = Page::Home;
        }
        Ok(response)
    }

    pub fn take_login(&mut self) -> Option<crate::jellyfin::Login> {
        self.login.take()
    }

    fn run(&mut self, tv: &mut Tv, req: Request, now: Instant) -> Reply {
        self.expire(tv, now);
        let action = (req.method.as_str(), req.path.as_str());
        let b = &req.body;
        if req.path.starts_with("/pairing/") && (tv.page != Page::Connect || tv.choice != req.link)
        {
            return Err(DENIED);
        }
        match action {
            ("GET", "/state/device/deviceinfo") => {
                return Ok(json!({"ITEMS":[{"VALUE":{
                "NAME":"Lumo TV","MODEL_NAME":"M60-D1","SETTINGS_ROOT":"tv_settings"}}]}));
            }
            ("PUT", "/pairing/start") => {
                let reply = self.pairing.start(tv.choice, b, now)?;
                tv.audio_until = None;
                return Ok(reply);
            }
            ("PUT", "/pairing/pair") => return self.pair(tv, b, now),
            ("PUT", "/pairing/cancel") => {
                return self.pairing.cancel(tv.choice, b);
            }
            _ => {}
        }
        let authorized = self
            .auth
            .as_ref()
            .zip(req.auth.as_ref())
            .is_some_and(|(grant, token)| grant.accepts(req.link, token));
        if !authorized || tv.paired != Some(req.link) {
            return Err("INVALID_AUTH");
        }
        match action {
            ("GET", "/state/device/power_mode") => Ok(json!({"ITEMS":[{"CNAME":"power_mode",
                "VALUE":u8::from(tv.page!=Page::Asleep)}]})),
            ("GET", INPUT_LIST) => {
                let rows:Vec<_>=INPUTS.iter().enumerate().map(|(i,(id,name))|
                    json!({"CNAME":id,"NAME":name,"CUSTOM_NAME":"","ENABLED":true,"SELECTED":tv.selected==i,"VISIBLE":true})
                ).collect();
                Ok(json!({"ITEMS":[{"CNAME":"current_inputs","VALUE":rows}]}))
            }
            ("GET", INPUT) => Ok(
                json!({"ITEMS":[{"CNAME":"current_input","VALUE":INPUTS[tv.selected].1,
                                                 "HASHVAL":tv.input_revision}]}),
            ),
            ("GET", AUDIO) => Ok(json!({"ITEMS":[audio(tv,true),audio(tv,false)]})),
            ("GET", VOLUME | MUTE) => Ok(json!({"ITEMS":[audio(tv,req.path==VOLUME)]})),
            ("PUT", INPUT | VOLUME | MUTE)
                if b["REQUEST"] == "MODIFY"
                    && !matches!(tv.page, Page::Setup | Page::Connect | Page::Asleep) =>
            {
                let value = &b["VALUE"];
                match req.path.as_str() {
                    INPUT if b["HASHVAL"] == tv.input_revision => {
                        // Lumo Remote up to 1.4.0 sends the name, and later the short ID.
                        let id = INPUTS
                            .iter()
                            .position(|&(id, name)| value == id || value == name)
                            .ok_or(BAD)?;
                        tv.select(id)
                    }
                    VOLUME if b["HASHVAL"] == tv.volume => {
                        let volume = value.as_u64().filter(|&v| v <= 100).ok_or(BAD)?;
                        tv.set_audio(volume as u8, tv.muted, now)
                    }
                    MUTE if b["HASHVAL"] == u8::from(tv.muted) => {
                        let muted = match value.as_str() {
                            Some("On") => true,
                            Some("Off") => false,
                            _ => return Err(BAD),
                        };
                        tv.set_audio(tv.volume, muted, now);
                    }
                    _ => return Err("INVALID_HASHVAL"),
                }
                Ok(json!({}))
            }
            ("PUT", "/lumo/jellyfin/login")
                if tv.page == Page::Manual
                    && tv.focus == crate::tv::JELLYFIN
                    && tv.apps.version != 0
                    && tv.library.is_some() =>
            {
                // Native sign-in is separate from browser text. No password
                // is ever part of a drawing snapshot, page event or log.
                let login = crate::jellyfin::Login::new(req.body).ok_or(BAD)?;
                self.login = Some(login);
                tv.page = Page::Authorizing;
                Ok(json!({}))
            }
            ("GET", "/lumo/text") => Ok(json!({"FOCUSED":tv.text_focus(),"LIMIT":24})),
            ("PUT", "/lumo/text") => {
                let text = b["VALUE"].as_str().ok_or(BAD)?;
                if !tv.text_focus() || !tv.apps.text(text) {
                    return Err(BAD);
                }
                Ok(json!({}))
            }
            ("PUT", "/key_command/") => {
                let list = b["KEYLIST"]
                    .as_array()
                    .filter(|l| (1..=16).contains(&l.len()))
                    .ok_or(BAD)?;
                // Validate the whole batch before changing even the first control.
                let keys: Option<Vec<_>> = list
                    .iter()
                    .map(|k| {
                        if k["ACTION"] != "KEYPRESS" {
                            return None;
                        }
                        Key::phone(k["CODESET"].as_u64()?, k["CODE"].as_u64()?)
                    })
                    .collect();
                for key in keys.ok_or(BAD)? {
                    tv.key(key, now);
                }
                Ok(json!({}))
            }
            _ => Err("NOT_SUPPORTED"),
        }
    }

    pub fn respond(&mut self, tv: &mut Tv, request: Request, now: Instant) -> Value {
        let (mut response, status) = match self.run(tv, request, now) {
            Ok(response) => (response, "SUCCESS"),
            Err(result) => (json!({}), result),
        };
        response["STATUS"] = json!({"RESULT":status});
        response
    }
}
