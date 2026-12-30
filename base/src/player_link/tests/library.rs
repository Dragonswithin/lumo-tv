// SPDX-License-Identifier: GPL-2.0-or-later
//! Home through resume with the normal Hub, Player and library server.
//! Only the panel and its decoder clock are replaced, within the lab.
use super::*;
use lumo_base::{
    guest::Guests,
    keys::Key,
    screen::scene,
    settings::{
        Settings,
        general::{HUB, NETWORK, PLAYER},
    },
    view::Hub,
};
use lumo_line::{
    cast::media::{Kind, Link, Message as Packet},
    page::Value,
    player::State,
};
use std::sync::mpsc::RecvTimeoutError;

const LIMIT: Duration = Duration::from_secs(12);

struct Set {
    tv: Tv,
    client: Player,
    events: Receiver<Event>,
    guests: Guests,
    film: Option<Link>,
}

impl Set {
    fn new() -> Self {
        let (sender, events) = channel();
        let mut tv = Tv::new(Settings::default(), Instant::now());
        tv.found(vec![&HUB, &NETWORK, &PLAYER]);
        let client = Player::new(sender.clone());
        let guests = Guests::start(
            vec![
                (&HUB, "/work/hub-run".into()),
                (&PLAYER, "/work/run".into()),
            ],
            move |reply| sender.send(Event::Guest(reply)).is_ok(),
        )
        .unwrap();
        Self {
            tv,
            client,
            events,
            guests,
            film: None,
        }
    }
    fn frame(&self) -> Box<Hub> {
        scene(&self.tv, false).hub.expect("Hub closed")
    }
    fn focus(&self) -> String {
        let frame = self.frame();
        frame.page.rows[frame.focus.unwrap()].id.clone()
    }

    fn step(&mut self) {
        let now = Instant::now();
        self.tv.pass(now);
        for ask in self.tv.asks() {
            self.guests.ask(ask);
        }
        if self.tv.needs_web_offers() {
            self.tv.web_offers(None);
        }
        self.tv.check_player_server();
        self.client.connect(
            &mut self.tv,
            now,
            Path::new("/work/run"),
            Path::new("/work/pictures"),
            user(),
        );
        self.tv.presented(&scene(&self.tv, false));
    }

    fn until(&mut self, why: &str, ok: impl Fn(&Self) -> bool) {
        let end = Instant::now() + LIMIT;
        loop {
            self.step();
            if ok(self) {
                return;
            }
            assert!(Instant::now() < end, "Waiting for {why}");
            let wake = self
                .tv
                .next()
                .into_iter()
                .chain(self.client.next())
                .fold(end, Instant::min);
            let delay = wake.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(delay) {
                Ok(Event::Guest(reply)) => self.tv.hear_guest(&reply, Instant::now()),
                Ok(Event::Player(message)) => {
                    if let Some(film) = message.apply(&mut self.tv, Instant::now()) {
                        self.film = Some(Link::new(film).unwrap());
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                _ => panic!("unexpected event"),
            }
        }
    }

    fn page(&mut self, name: &str) {
        self.until(name, |s| s.tv.hub_ready() && s.frame().name == name);
    }
    fn press(&mut self, key: Key) {
        self.tv.press(key, Instant::now());
        self.tv.release();
        self.step();
    }
    fn choose(&mut self, id: &str) {
        let page = self.frame();
        let current = page.focus.unwrap();
        let index = page
            .page
            .rows
            .iter()
            .position(|r| r.id == id)
            .expect("missing row");
        // Search is above the first group of Jellyfin cards.
        if id == "search" && page.name == "player.source-jellyfin" {
            assert_eq!(current, 0);
            self.press(Key::Up);
            assert_eq!(self.focus(), id);
            self.press(Key::Ok);
            return;
        }
        let key = if index < current { Key::Up } else { Key::Down };
        for _ in 0..index.abs_diff(current) {
            self.press(key);
        }
        assert!(self.focus() == id);
        self.press(Key::Ok);
    }
    fn enter(&mut self, id: &str, text: &str) {
        self.choose(id);
        assert!(self.tv.keyboard().is_some());
        let order = format!(r#"{{"order":"type","text":"{text}"}}"#);
        self.tv.answer(&order, Instant::now());
        self.press(Key::Ok);
    }

    fn open(&mut self) {
        self.press(Key::Home);
        self.page("watch");
        self.press(Key::Down);
        self.press(Key::Down);
        assert_eq!(self.focus(), "apps");
        self.press(Key::Ok);
        self.page("apps");
        self.choose("tv.player");
        self.page("player.home");
        assert_eq!(self.focus(), "source-jellyfin");
        self.choose("source-jellyfin");
    }

    fn title(&mut self) {
        self.enter("search", "Fog");
        self.page("player.found");
        assert_eq!(self.frame().page.rows.len(), 1);
        self.press(Key::Ok);
        self.until("film details", |s| {
            s.tv.hub_ready() && s.frame().name.starts_with("player.title.")
        });
        // From the server through Player's own door to the page.
        self.until("poster", |s| {
            let art = s.frame().art;
            art.is_some_and(|art| art.size[1] == 440 && art.colors[0] > 240)
        });
    }

    fn take(&mut self) -> Packet {
        let link = self.film.as_mut().unwrap();
        let end = Instant::now() + TIMELY;
        loop {
            if let Some(packet) = link.take().unwrap() {
                return packet;
            }
            assert!(Instant::now() < end, "No film data");
            wait(
                &[link.as_fd()],
                end.saturating_duration_since(Instant::now()),
            )
            .unwrap();
        }
    }
    fn tell(&mut self, number: u32, kind: Kind, pts: i64) {
        assert!(
            self.film
                .as_mut()
                .unwrap()
                .send(&Packet::new(number, kind, pts))
                .unwrap()
        );
    }

    fn first(&mut self, choice: &str, at: i64) -> u32 {
        self.choose(choice);
        self.until("film connection", |s| {
            s.film.is_some() && s.tv.player_picture().is_some()
        });
        assert!(!self.tv.player_picture().unwrap().visible);
        let start = self.take();
        assert_eq!((start.kind, start.pts), (Kind::Start, at));
        self.tell(start.number, Kind::VideoTaken, 0);
        start.number
    }
    fn through(&mut self, number: u32, first: bool, until: i64) -> usize {
        let mut seen = 0;
        for _ in 0..240 {
            let packet = self.take();
            assert_eq!(packet.number, number);
            if packet.kind == Kind::Picture {
                if first && seen == 0 {
                    self.tv.film(true);
                    self.tell(number, Kind::VideoReady, 0);
                }
                seen += 1;
                self.tell(number, Kind::Clock, packet.pts);
                if packet.pts >= until {
                    return seen;
                }
            }
        }
        panic!("Incomplete picture sequence")
    }

    fn exit(&mut self) {
        self.press(Key::Exit);
        assert!(!self.tv.hub_selected() && self.tv.player_visit().is_none());
        assert!(self.client.current.is_none() && !Path::new("/work/pictures").exists());
        self.film = None;
        self.tv.film(false);
    }
}

fn signed_in_at_title() -> Set {
    assert_eq!(
        std::env::var("LUMO_TEST_LIBRARY").as_deref(),
        Ok("isolated")
    );
    assert_eq!(std::env::current_dir().unwrap(), Path::new("/work"));
    let mut set = Set::new();
    set.open();
    set.page("player.setup");
    if std::env::var("LUMO_PLAYER_LITEFIN").as_deref() == Ok("1") {
        set.choose("discover");
        set.page("player.servers");
        assert_eq!(set.focus(), "tv.litefin");
        set.press(Key::Ok);
        let frame = scene(&set.tv, false);
        let keyboard = set.tv.keyboard().unwrap().clone();
        assert_eq!(
            keyboard.text().iter().collect::<String>(),
            "https://127.0.0.1:8920"
        );
        let mut canvas = lumo_base::canvas::Canvas::new();
        let mut view = lumo_base::view::View::new();
        let now = Instant::now();
        view.draw(&mut canvas, &frame, now);
        view.draw(&mut canvas, &frame, now + Duration::from_secs(1));
        for seconds in [1, 2] {
            view.draw_with(
                &mut canvas,
                &frame,
                Some(&keyboard),
                now + Duration::from_secs(seconds),
            );
        }
        lumo_base::screen::acknowledge(&mut set.tv, &view, &frame, Some(&keyboard));
        set.press(Key::Ok);
        assert!(set.tv.keyboard().is_none());
    } else {
        set.enter("address", "127.0.0.1:8096");
    }
    set.page("player.home");
    let frame = set.frame();
    let Value::Fact(code) = &frame.page.rows[0].value else {
        panic!("Missing Quick Connect")
    };
    assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
    // The lab approves exactly this code, privately, without logging it.
    UnixStream::connect("/work/confirm")
        .unwrap()
        .write_all(code.as_bytes())
        .unwrap();
    set.until("source picker", |s| {
        s.tv.hub_ready() && s.frame().page.summary == "Sources"
    });
    set.choose("source-jellyfin");
    set.page("player.source-jellyfin");
    set.title();
    set
}

#[test]
#[ignore = "run with make check-player-hub PLAYER_HUB=litefin"]
fn review_the_litefin_server() {
    assert_eq!(std::env::var("LUMO_PLAYER_LITEFIN").as_deref(), Ok("1"));
    let mut set = signed_in_at_title();
    set.exit();
}

#[test]
#[ignore = "run with make check-player-hub PLAYER_HUB=finish"]
fn finish_after_jump_and_play_again() {
    let mut set = signed_in_at_title();
    let title = set.frame().name.clone();
    let first = set.first("play", 0);
    set.through(first, true, 1_500_000);
    set.press(Key::Pause);
    let paused = |s: &Set, taken| {
        s.tv.player_picture()
            .and_then(|p| p.bar)
            .is_some_and(|f| f.taken == taken && f.state == State::Paused)
    };
    set.until("pause", |s| paused(s, 1));
    // Right would overshoot this ten-second film. Base keeps the last second.
    set.press(Key::Right);
    let next = (0..256)
        .map(|_| set.take())
        .find(|p| p.kind == Kind::Start)
        .expect("jump");
    assert_eq!(next.pts, 9_000_000);
    assert_ne!(first, next.number);
    let number = next.number;
    set.tell(number, Kind::VideoTaken, 0);
    // A late end from before the seek cannot close the new stream.
    set.tell(first, Kind::VideoDrained, 0);
    let mut pictures = Vec::new();
    let mut data = std::fs::File::create("/work/final.h264").unwrap();
    let mut playing = false;
    let mut end = None;
    for _ in 0..80 {
        let packet = set.take();
        assert_eq!(packet.number, number);
        match packet.kind {
            Kind::Picture => {
                if pictures.is_empty() {
                    set.tell(number, Kind::VideoReady, 0);
                }
                data.write_all(&packet.data).unwrap();
                pictures.push(packet.pts);
                if !playing && packet.pts == next.pts {
                    set.tell(number, Kind::Held, next.pts);
                    set.until("paused jump", |s| paused(s, 2));
                    assert_eq!(
                        set.tv.player_picture().unwrap().bar.unwrap().position,
                        Duration::from_secs(9)
                    );
                    set.press(Key::Play);
                    playing = true;
                }
            }
            Kind::VideoEnd => {
                end = Some(packet.pts);
                break;
            }
            _ => {}
        }
    }
    assert!(playing);
    pictures.sort_unstable();
    assert_eq!(pictures.len(), 48);
    assert_eq!(pictures[0], 8_000_000);
    assert_eq!(pictures.last(), Some(&9_958_000));
    let end = end.unwrap();
    assert!((9_999_000..=10_001_000).contains(&end));
    for &at in pictures.iter().filter(|&&p| p >= next.pts).step_by(3) {
        set.tell(number, Kind::Clock, at);
    }
    set.tell(number, Kind::Clock, end);
    set.tell(number, Kind::VideoDrained, 0);
    set.until("completed film", |s| s.tv.player_picture().is_none());
    set.film = None;
    set.tv.film(false);
    set.page(&title);
    let rows = &set.frame().page.rows;
    assert!(!rows.iter().any(|r| r.id == "resume"));
    assert!(
        rows.iter()
            .any(|r| r.id == "mark" && r.title == "Mark as Not Watched")
    );
    let again = set.first("play", 0);
    assert_ne!(again, number);
    set.exit();
    println!("After a paused jump to 9 s, 48 pictures from 8 s to {end} us and replay at zero.");
}

#[test]
#[ignore = "run with make check-player-hub PLAYER_HUB=return"]
fn return_from_hdmi_to_resume() {
    let mut set = signed_in_at_title();
    let title = set.frame().name.clone();
    let first = set.first("play", 0);
    assert!(set.through(first, true, 4_500_000) >= 90);
    set.press(Key::Pause);
    set.until("pause before changing input", |s| {
        s.tv.player_picture()
            .and_then(|p| p.bar)
            .is_some_and(|f| f.taken == 1 && f.state == State::Paused)
    });
    let position = set.tv.player_picture().unwrap().bar.unwrap().position;
    assert!((Duration::from_millis(4250)..=Duration::from_millis(4750)).contains(&position));
    // Leave without sending Stop. The new visit has no search history.
    set.press(Key::Socket(lumo_base::input::Input::ALL[0]));
    assert!(!set.tv.hub_selected() && set.tv.player_visit().is_none());
    assert!(set.client.current.is_none() && !Path::new("/work/pictures").exists());
    set.film = None;
    set.tv.film(false);

    set.open();
    set.page(&title);
    assert_eq!(set.focus(), "resume");
    assert!(set.tv.player_picture().is_none() && set.film.is_none());
    let second = set.first("resume", position.as_micros() as i64);
    assert_ne!(first, second);
    println!("HDMI returned to the same title. One OK resumed at {position:?}");
    set.exit();
}

#[test]
#[ignore = "run with make check-player-hub in the isolated Jellyfin lab"]
fn from_home_to_the_same_title() {
    let mut set = signed_in_at_title();
    let title = set.frame().name.clone();
    set.choose("subtitles");
    set.until("subtitle list", |s| {
        s.tv.hub_ready() && s.frame().name.starts_with("player.subtitles.")
    });
    let pick = set
        .frame()
        .page
        .rows
        .iter()
        .find(|r| r.id.starts_with("pick."))
        .unwrap()
        .id
        .clone();
    set.choose(&pick);
    set.page(&title);
    let first = set.first("play", 0);
    assert!(set.through(first, true, 1_500_000) >= 30);
    set.until("visible caption", |s| {
        s.tv.player_picture()
            .is_some_and(|p| p.visible && p.words == ["Follow the coast."])
    });
    assert!(set.through(first, false, 4_500_000) >= 60);
    set.press(Key::Pause);
    set.until("pause confirmation", |s| {
        s.tv.player_picture()
            .and_then(|p| p.bar)
            .is_some_and(|f| f.taken == 1 && f.state == State::Paused)
    });
    let stopped = set.tv.player_picture().unwrap().bar.unwrap().position;
    assert!((Duration::from_millis(4250)..=Duration::from_millis(4750)).contains(&stopped));
    set.press(Key::Back);
    set.until("end of film", |s| s.tv.player_picture().is_none());
    set.page(&title);
    assert!(set.frame().page.rows.iter().any(|r| r.id == "resume"));
    set.press(Key::Back);
    set.page("player.found");
    assert_eq!(set.frame().focus, Some(0));
    set.exit();
    set.open();
    set.page("player.source-jellyfin");
    set.title();
    assert_eq!(set.frame().name, title);
    let second = set.first("resume", stopped.as_micros() as i64);
    println!("From Home through Jellyfin, subtitles, Pause, Back, Exit and resume at {stopped:?}");
    assert_ne!(second, first);
    set.exit();
}

#[test]
#[ignore = "run with make check-player-captions in the isolated Jellyfin lab"]
fn switch_paused_captions() {
    use lumo_line::player::{CAPTIONS, CHOOSE_CAPTIONS};
    use serde_json::{Value as Json, json};
    let mut set = signed_in_at_title();
    let title = set.frame().name.clone();
    set.choose("subtitles");
    set.until("subtitle list", |s| {
        s.tv.hub_ready() && s.frame().name.starts_with("player.subtitles.")
    });
    set.choose("off");
    set.page(&title);
    let stream = set.first("play", 0);
    assert!(set.through(stream, true, 1_500_000) >= 30);
    set.press(Key::Pause);
    let read = |s: &Set| {
        s.tv.player_picture()
            .and_then(|p| p.bar)
            .filter(|f| f.state == State::Paused)
    };
    set.until("paused", |s| {
        read(s).is_some_and(|f| f.taken == 1 && f.captions == Some(false))
    });
    let position = read(&set).unwrap().position;

    let row = |s: &mut Set| {
        let state = s.tv.answer(r#"{"order":"state"}"#, Instant::now()).0;
        let result: Json = serde_json::from_str(&state[0]).unwrap();
        result["state"]["settings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["path"] == CAPTIONS)
            .unwrap()
            .clone()
    };
    let first = row(&mut set);
    let ask = |s: &mut Set, order: Json| {
        let (lines, action) = s.tv.answer(&order.to_string(), Instant::now());
        assert!(action.is_none());
        let status: Json = serde_json::from_str(lines.last().unwrap()).unwrap();
        assert_eq!(status["done"], order["order"]);
    };
    for (taken, on) in [(2, true), (3, false), (4, true)] {
        let (from, to) = if on { ("Off", "On") } else { ("On", "Off") };
        let before = row(&mut set);
        assert_eq!(before["movie"], first["movie"]);
        assert_eq!(before["value"], from);
        ask(
            &mut set,
            json!({"order":"set","path":CAPTIONS,"movie":before["movie"],
                            "from":from,"value":to}),
        );
        set.until("caption acknowledgement", |s| {
            read(s).is_some_and(|f| {
                f.taken == taken && f.captions == Some(on) && f.position == position
            }) && s.tv.player_picture().is_some_and(|p| {
                if on {
                    p.words == ["Follow the coast."]
                } else {
                    p.words.is_empty()
                }
            })
        });
        assert_eq!(row(&mut set)["value"], to);
    }
    ask(
        &mut set,
        json!({"order":"do","path":CHOOSE_CAPTIONS,"value":first["movie"]}),
    );
    set.page("player.tracks");
    set.choose("subtitles");
    set.until("subtitle choice", |s| {
        s.tv.hub_ready() && s.frame().name.starts_with("player.subtitles.")
    });
    let frame = set.frame();
    let chosen = frame
        .page
        .rows
        .iter()
        .filter(|row| matches!(&row.value, Value::Pick { chosen: true, .. }))
        .collect::<Vec<_>>();
    assert_eq!(chosen.len(), 1);
    assert!(chosen[0].id.starts_with("pick."));
    set.exit();
    println!(
        "One Jellyfin stream stayed paused at {position:?}. Cue on, off, on and selection confirmed."
    );
}
