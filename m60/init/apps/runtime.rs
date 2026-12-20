// SPDX-License-Identifier: GPL-2.0-or-later
//! The app process owns JavaScript and DOM state. It can only send a
//! limited view and a request. The TV owns all actions and drawing.
use super::Origin;
use crate::{Event, Result};
use serde_json::Value;
use std::{
    io::{Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, SyncSender},
    thread,
    time::Duration,
};

const FAILED: &str = "The page stopped responding.";
const INVALID: &str = "This page could not be displayed.";

#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    pub input: bool,
    pub label: String,
    pub background: Option<u32>,
    pub color: Option<u32>,
    pub item: Option<usize>,
    pub detail: String,
    pub progress: u32,
    pub quality: u16,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    pub title: String,
    pub hint: String,
    pub accent: Option<u32>,
    pub rows: Vec<Row>,
    pub focus: usize,
}

#[derive(PartialEq, Eq, Debug)]
pub enum Action {
    None,
    Preview,
    Connect,
    Play(usize, u16),
    Quality(u16),
    SignOut,
    Save(String),
}

pub struct Reply {
    pub pid: u32,
    pub frame: Frame,
    pub action: Action,
}

pub fn printable(text: &str, limit: usize) -> bool {
    text.len() <= limit && text.bytes().all(|b| (32..=126).contains(&b))
}

fn text(value: &Value, max: usize) -> Result<String> {
    value
        .as_str()
        .filter(|s| printable(s, max))
        .map(str::to_owned)
        .ok_or(INVALID)
}

fn number(value: &Value, max: u64) -> Result<u64> {
    value.as_u64().filter(|&n| n <= max).ok_or(INVALID)
}

fn color(value: &Value) -> Result<Option<u32>> {
    if value.is_null() {
        Ok(None)
    } else {
        Ok(Some(number(value, 0xffffff)? as u32))
    }
}

fn quality(value: &Value) -> Result<u16> {
    match value.as_u64() {
        Some(n @ (0 | 720 | 1080)) => Ok(n as u16),
        _ => Err(INVALID),
    }
}

fn decode(v: Value, app: Origin, pid: u32) -> Result<Reply> {
    let request = &v["action"];
    // Bind privileges to the origin chosen by the parent. No declaration
    // in the document, its script or its reply can select another origin.
    let action = match (app, request["type"].as_str()) {
        (_, None) if request.is_null() => Action::None,
        (Origin::Page, Some("preview")) => Action::Preview,
        (Origin::Watchlist, Some("save")) => Action::Save(text(&request["value"], 512)?),
        (Origin::Jellyfin, Some("connect")) => Action::Connect,
        (Origin::Jellyfin, Some("signout")) => Action::SignOut,
        (Origin::Jellyfin, Some("play")) => Action::Play(
            number(&request["item"], 2)? as usize,
            quality(&request["quality"])?,
        ),
        (Origin::Jellyfin, Some("quality")) => Action::Quality(quality(&request["value"])?),
        _ => return Err(INVALID),
    };
    let raw = v["rows"]
        .as_array()
        .filter(|a| a.len() <= if app == Origin::Page { 3 } else { 5 })
        .ok_or(INVALID)?;
    let focus = if action == Action::Connect {
        if !raw.is_empty() {
            return Err(INVALID);
        }
        0
    } else {
        let i = number(&v["focus"], 4)? as usize;
        if i >= raw.len() {
            return Err(INVALID);
        }
        i
    };
    let mut rows = Vec::new();
    let mut films = 0;
    for r in raw {
        let input = match r["kind"].as_str() {
            Some("input") => true,
            Some("button") => false,
            Some("video") if app == Origin::Page => false,
            _ => return Err(INVALID),
        };
        let item = if r["item"].is_null() {
            None
        } else {
            if app != Origin::Jellyfin || input || films >= 3 || films != rows.len() {
                return Err(INVALID);
            }
            films += 1;
            Some(number(&r["item"], 2)? as usize)
        };
        let style = &r["style"];
        rows.push(Row {
            label: text(&r["label"], 32)?,
            input,
            background: color(&style["background-color"])?,
            color: color(&style["color"])?,
            item,
            detail: if item.is_some() {
                text(&r["detail"], 32)?
            } else {
                String::new()
            },
            progress: if item.is_some() {
                number(&r["progress"], 10000)? as u32
            } else {
                0
            },
            quality: if item.is_some() {
                quality(&r["quality"])?
            } else {
                0
            },
        });
    }
    if app == Origin::Jellyfin && rows.len() - films > 2 {
        return Err(INVALID);
    }
    Ok(Reply {
        pid,
        action,
        frame: Frame {
            title: text(&v["title"], 28)?,
            hint: text(&v["hint"], 64)?,
            accent: color(&v["accent"])?,
            rows,
            focus,
        },
    })
}

struct Process {
    child: Child,
    socket: UnixStream,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Process {
    fn start() -> Result<Self> {
        let (socket, worker) = UnixStream::pair().map_err(|_| FAILED)?;
        let timeout = Some(Duration::from_secs(3));
        socket.set_read_timeout(timeout).map_err(|_| FAILED)?;
        socket.set_write_timeout(timeout).map_err(|_| FAILED)?;
        // The static helper needs to chroot before it drops its privileges.
        let child = Command::new("/browser")
            .env_clear()
            .stdin(Stdio::from(OwnedFd::from(worker)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| FAILED)?;
        Ok(Self { child, socket })
    }

    fn exchange(&mut self, message: Value, app: Origin) -> Result<Reply> {
        let data = serde_json::to_vec(&message).map_err(|_| INVALID)?;
        if data.len() > 65536 {
            return Err(INVALID);
        }
        let mut size = [0u8; 4];
        self.socket
            .write_all(&(data.len() as u32).to_le_bytes())
            .and_then(|_| self.socket.write_all(&data))
            .and_then(|_| self.socket.read_exact(&mut size))
            .map_err(|_| FAILED)?;
        let n = u32::from_le_bytes(size) as usize;
        if !(1..=8192).contains(&n) {
            return Err(INVALID);
        }
        let mut buf = vec![0; n];
        self.socket.read_exact(&mut buf).map_err(|_| FAILED)?;
        decode(
            serde_json::from_slice(&buf).map_err(|_| INVALID)?,
            app,
            self.child.id(),
        )
    }
}

// A blocking script must never hold up Home, power or playback. The UI
// admits a single outstanding event and ignores replies from old launches.
pub fn launch(events: SyncSender<Event>, id: u32, app: Origin) -> Result<SyncSender<Value>> {
    let (sender, input) = mpsc::sync_channel(1);
    thread::Builder::new()
        .spawn(move || {
            let task = || -> Result<()> {
                let mut process = Process::start()?;
                while let Ok(message) = input.recv() {
                    let reply = process.exchange(message, app)?;
                    if events.send(Event::Web(id, Ok(reply))).is_err() {
                        break;
                    }
                }
                Ok(())
            };
            if let Err(reason) = task() {
                let _ = events.send(Event::Web(id, Err(reason)));
            }
        })
        .map_err(|_| FAILED)?;
    Ok(sender)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn frame_fields_and_requests_are_bound_to_the_document() {
        let mut frame = json!({"action":null,"focus":0,"title":"Test","hint":"Play",
            "rows":[{"kind":"button","label":"Title","style":{"color":123}}]});
        assert!(decode(frame.clone(), Origin::Page, 1).is_ok());
        frame["action"] = json!({"type":"play","item":0,"quality":720});
        assert!(decode(frame.clone(), Origin::Page, 1).is_err());
        assert_eq!(
            decode(frame.clone(), Origin::Jellyfin, 1).unwrap().action,
            Action::Play(0, 720)
        );
        assert!(decode(frame.clone(), Origin::Watchlist, 1).is_err());
        frame["action"] = json!({"type":"save","value":"ok"});
        assert!(decode(frame.clone(), Origin::Jellyfin, 1).is_err());
        assert!(decode(frame.clone(), Origin::Page, 1).is_err());
        assert!(decode(frame.clone(), Origin::Watchlist, 1).is_ok());
        frame["action"] = json!({"type":"preview"});
        assert!(decode(frame.clone(), Origin::Jellyfin, 1).is_err());
        for (name, value) in [
            ("focus", json!(1)),
            ("accent", json!(0x1000000)),
            ("hint", json!("a\nb")),
            ("rows", json!([])),
        ] {
            let mut bad = frame.clone();
            bad[name] = value;
            assert!(decode(bad, Origin::Page, 1).is_err());
        }
    }
}
