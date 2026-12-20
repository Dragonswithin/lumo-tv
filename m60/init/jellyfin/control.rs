// SPDX-License-Identifier: GPL-2.0-or-later
//! Jellyfin's own Play On protocol. Only commands for the same test
//! viewer and the titles obtained from that viewer's library apply.
use crate::{
    Event, Result, media,
    tv::{Key, Page, Seek, Tv},
};
use serde_json::Value;
use std::{
    io::ErrorKind,
    net::TcpStream,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
        mpsc::SyncSender,
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{
    Message,
    client::{IntoClientRequest, client_with_config},
    protocol::WebSocketConfig,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Play(usize),
    Pause,
    Resume,
    Toggle,
    Seek(Duration),
    Stop,
}

impl Command {
    pub fn apply(self, tv: &mut Tv, now: Instant) {
        if !tv.receiving() {
            return;
        }
        match self {
            Self::Play(row) if tv.page != Page::Download => {
                if let Some(lib) = &mut tv.library
                    && row < lib.titles.len()
                {
                    lib.row = row;
                    tv.page = Page::Download;
                }
            }
            Self::Pause if tv.page == Page::Player => tv.key(Key::Ok, now),
            Self::Resume if tv.page == Page::Paused => tv.key(Key::Ok, now),
            Self::Toggle if tv.in_player() => tv.key(Key::Ok, now),
            Self::Seek(t)
                if tv.in_player()
                    && tv
                        .library
                        .as_ref()
                        .and_then(|lib| lib.titles.get(lib.row))
                        .is_some_and(|film| t < film.timeline.duration()) =>
            {
                tv.seek = Some(Seek::Absolute(t))
            }
            Self::Stop if tv.in_player() || tv.page == Page::Download => tv.key(Key::Back, now),
            _ => {}
        }
    }
}

fn command(message: &Value, viewer: &str, movies: &[String]) -> Option<Command> {
    let data = &message["Data"];
    if data["ControllingUserId"].as_str()? != viewer {
        return None;
    }
    match message["MessageType"].as_str()? {
        "Play" if data["PlayCommand"] == "PlayNow" => {
            let [item] = data["ItemIds"].as_array()?.as_slice() else {
                return None;
            };
            let item = item.as_str()?;
            movies.iter().position(|id| id == item).map(Command::Play)
        }
        "Playstate" => match data["Command"].as_str()? {
            "Pause" => Some(Command::Pause),
            "Unpause" => Some(Command::Resume),
            "PlayPause" => Some(Command::Toggle),
            "Seek" => {
                let t = Duration::from_micros(data["SeekPositionTicks"].as_u64()? / 10);
                (t < Duration::from_secs(media::MAX_SECONDS as u64)).then_some(Command::Seek(t))
            }
            "Stop" => Some(Command::Stop),
            _ => None,
        },
        _ => None,
    }
}

pub struct Listener {
    pub ticket: u32,
    pub active: Arc<AtomicU32>,
    pub events: SyncSender<Event>,
    pub viewer: String,
    pub movies: Vec<String>,
}

impl Listener {
    fn listening(&self) -> bool {
        self.active.load(Ordering::Relaxed) == self.ticket
    }

    pub fn start(self, token: String) {
        thread::spawn(move || {
            while self.listening() {
                let _ = self.connection(&token);
                // Reconnect only while the viewer has the app open.
                for _ in 0..20 {
                    if !self.listening() {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        });
    }

    fn connection(&self, token: &str) -> Result<()> {
        const LOST: &str = "Jellyfin control channel closed";
        let timeout = Duration::from_secs(4);
        let stream = TcpStream::connect_timeout(&([10, 0, 2, 100], 8096).into(), timeout)
            .map_err(|_| LOST)?;
        stream.set_read_timeout(Some(timeout)).map_err(|_| LOST)?;
        stream.set_write_timeout(Some(timeout)).map_err(|_| LOST)?;
        let mut request = "ws://10.0.2.100:8096/socket?deviceId=lumo-tv"
            .into_client_request()
            .map_err(|_| LOST)?;
        let mut auth = tungstenite::http::HeaderValue::from_str(&format!(
            "{}, Token=\"{token}\"",
            super::AUTH
        ))
        .map_err(|_| LOST)?;
        auth.set_sensitive(true);
        request.headers_mut().insert("Authorization", auth);
        let config = WebSocketConfig::default()
            .read_buffer_size(8192)
            .write_buffer_size(4096)
            .max_message_size(Some(128 * 1024))
            .max_frame_size(Some(128 * 1024));
        let (mut channel, _) =
            client_with_config(request, stream, Some(config)).map_err(|_| LOST)?;
        channel
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(250)))
            .map_err(|_| LOST)?;
        let mut next = Instant::now();
        let mut period = Duration::from_secs(4);
        while self.listening() {
            if Instant::now() >= next {
                channel
                    .send(Message::text(r#"{"MessageType":"KeepAlive"}"#))
                    .map_err(|_| LOST)?;
                next = Instant::now() + period;
            }
            let text = match channel.read() {
                Ok(Message::Text(text)) => text,
                Ok(Message::Close(_)) => return Ok(()),
                Ok(_) => continue,
                Err(tungstenite::Error::Io(e))
                    if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
                {
                    continue;
                }
                Err(_) => return Err(LOST),
            };
            let Ok(message) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            if message["MessageType"] == "ForceKeepAlive" {
                let interval = message["Data"].as_u64().unwrap_or(8);
                period = Duration::from_secs((interval / 2).clamp(1, 4));
                next = Instant::now();
            } else if let Some(action) = command(&message, &self.viewer, &self.movies) {
                self.events
                    .send(Event::JellyfinControl(self.ticket, action))
                    .map_err(|_| LOST)?;
            }
        }
        let _ = channel.close(None);
        Ok(())
    }
}

#[test]
fn accepts_only_known_titles_and_valid_commands_for_the_current_viewer() {
    use serde_json::json;
    let movies = ["blue".to_owned(), "light".to_owned()];
    let play = json!({"MessageType":"Play","Data":{"ControllingUserId":"guest","PlayCommand":"PlayNow","ItemIds":["light"]}});
    assert_eq!(command(&play, "guest", &movies), Some(Command::Play(1)));
    assert_eq!(command(&play, "other", &movies), None);
    assert_eq!(command(&play, "guest", &[]), None);
    let mut seek = json!({"MessageType":"Playstate","Data":{"ControllingUserId":"guest","Command":"Seek","SeekPositionTicks":25_000_000}});
    assert_eq!(
        command(&seek, "guest", &movies),
        Some(Command::Seek(Duration::from_millis(2500)))
    );
    seek["Data"]["SeekPositionTicks"] = json!(108_000_000_000_u64);
    assert_eq!(command(&seek, "guest", &movies), None);
}
