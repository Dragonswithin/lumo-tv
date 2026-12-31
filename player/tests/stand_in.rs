// SPDX-License-Identifier: GPL-2.0-or-later
//! Whether the stand-in server says the same as the sample, and is as strict as a real server.
//! The tests speak to it over loopback, each to one of its own.
#[path = "support/server.rs"]
mod server;

use lumo_player::library::{Item, Library};
use lumo_player::sample::{CODE, Sample};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;

const KEY: &str = "5a3b1e00000000000000000000000004";

struct Room {
    address: SocketAddr,
    films: PathBuf,
}

impl Room {
    fn new(name: &str) -> Self {
        let name = format!("lumo-player-{name}-{}", std::process::id());
        let films = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&films).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let folder = films.clone();
        std::thread::spawn(move || server::serve(listener, &folder));
        Self { address, films }
    }

    /// One question on a connection of its own: the head of the answer and its data.
    fn ask(&self, first: &str, fields: &str, body: &str) -> (String, Vec<u8>) {
        let mut stream = TcpStream::connect(self.address).unwrap();
        let length = body.len();
        let head = format!("{first} HTTP/1.0\r\n{fields}Content-Length: {length}\r\n\r\n");
        stream.write_all((head + body).as_bytes()).unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        let end = answer
            .windows(4)
            .position(|end| end == b"\r\n\r\n")
            .unwrap();
        let data = answer.split_off(end + 4);
        (String::from_utf8(answer).unwrap(), data)
    }

    fn post(&self, path: &str, body: &Value) -> Value {
        let fields = format!("Authorization: MediaBrowser Client=\"Test\", Token=\"{KEY}\"\r\n");
        let method = if body.is_null() { "GET" } else { "POST" };
        let (head, data) = self.ask(&format!("{method} {path}"), &fields, &body.to_string());
        assert!(head.starts_with("HTTP/1.1 20"), "{path}: {head}");
        serde_json::from_slice(&data).unwrap_or_default()
    }

    fn get(&self, path: &str) -> Value {
        self.post(path, &Value::Null)
    }

    /// The names of a list are those of the sample.
    fn compare(&self, path: &str, items: &[Item]) {
        let list = self.get(path);
        let ids = list["Items"].as_array().unwrap().iter();
        let ids: Vec<_> = ids.map(|item| item["Id"].as_str().unwrap()).collect();
        let expected: Vec<_> = items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, expected, "{path}");
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.films).unwrap();
    }
}

#[test]
fn a_code_leads_to_the_key() {
    let room = Room::new("code");
    let public = room.ask("GET /System/Info/Public", "", "");
    assert!(public.0.contains("200 OK"));
    for path in ["/UserViews", "/Items", "/lab/reports"] {
        assert!(room.ask(&format!("GET {path}"), "", "").0.contains("401"));
    }
    let start = room.post("/QuickConnect/Initiate", &json!({}));
    assert_eq!(start["Code"], CODE);
    let secret = json!({"Secret": start["Secret"]});
    let sign_in = "POST /Users/AuthenticateWithQuickConnect";
    // The real one also refuses before somebody has confirmed it.
    assert!(room.ask(sign_in, "", &secret.to_string()).0.contains("401"));
    let look = format!(
        "/QuickConnect/Connect?secret={}",
        start["Secret"].as_str().unwrap()
    );
    let looks = std::iter::repeat_with(|| room.get(&look)["Authenticated"] == true);
    assert_eq!(
        looks.take(10).position(|is_confirmed| is_confirmed),
        Some(3)
    );
    let account = room.post("/Users/AuthenticateWithQuickConnect", &secret);
    assert_eq!(account["AccessToken"], KEY);
}

#[test]
fn it_says_the_same_as_the_sample() {
    let room = Room::new("lists");
    let mut sample = Sample::default();
    let home = sample.home().unwrap();
    room.compare("/UserViews?userId=1", &home.folders);
    room.compare("/UserItems/Resume", &home.begun);
    room.compare("/Shows/NextUp", &home.next);
    let [films, shows, ..] = &home.folders[..] else {
        panic!()
    };
    let films = sample.list(&films.id).unwrap();
    let folder = format!("/Items?parentId={}", home.folders[0].id);
    room.compare(&folder, &films);
    room.compare(&format!("{folder}&startIndex=80&limit=2"), &films[80..82]);
    room.compare(
        "/Items?searchTerm=low%20tide",
        &sample.search("low tide").unwrap(),
    );
    let shows = sample.list(&shows.id).unwrap();
    let seasons = sample.list(&shows[0].id).unwrap();
    room.compare(&format!("/Shows/{}/Seasons", shows[0].id), &seasons);
    let path = format!("/Shows/{}/Episodes?seasonId={}", shows[0].id, seasons[1].id);
    room.compare(&path, &sample.list(&seasons[1].id).unwrap());

    let blue = room.get(&format!("/Items/{}", home.begun[0].id));
    assert_eq!(
        (&blue["Name"], &blue["Type"]),
        (&"Blue Hour".into(), &"Movie".into())
    );
    assert_eq!(
        blue["UserData"]["PlaybackPositionTicks"],
        43 * 60 * 10_000_000_u64
    );
    let streams = blue["MediaStreams"].as_array().unwrap();
    let codecs: Vec<_> = streams.iter().map(|stream| &stream["Codec"]).collect();
    let expected = ["hevc", "eac3", "aac", "subrip", "subrip", "PGSSUB"];
    assert_eq!(codecs, expected);
    assert_eq!(
        room.get(&format!("/Items/{}", shows[0].id))["Type"],
        "Series"
    );
    let subtitles = format!(
        "GET /Videos/{0}/{0}/Subtitles/3/Stream.srt",
        home.begun[0].id
    );
    let key = format!("Authorization: MediaBrowser Token=\"{KEY}\"\r\n");
    let (_, text) = room.ask(&subtitles, &key, "");
    let text = String::from_utf8(text).unwrap();
    assert!(text.contains("\r\n00:43:10,000 --> 00:43:14,000\r\nFrom 00:43:10\r\n"));
}

#[test]
fn a_film_comes_as_the_file_or_as_the_server_makes_it() {
    let room = Room::new("films");
    let mut sample = Sample::default();
    let [blue, night] = ["Blue", "Night"].map(|name| sample.search(name).unwrap().remove(0).id);
    let ask = |id: &str, subtitles: Value| {
        let profile = json!({"SubtitleStreamIndex": subtitles, "DeviceProfile": {"DirectPlayProfiles": [
            {"Type": "Video", "Container": "mkv", "VideoCodec": "h264,hevc", "AudioCodec": "aac,ac3,eac3"},
        ]}});
        room.post(&format!("/Items/{id}/PlaybackInfo"), &profile)
    };
    // The subtitles of its disc are on until somebody says something else.
    for (subtitles, is_file) in [(Value::Null, false), (5.into(), false), (3.into(), true)] {
        let source = &ask(&blue, subtitles)["MediaSources"][0];
        assert_eq!(source["SupportsDirectPlay"], is_file);
    }
    let form = |id: &str| {
        let source = &ask(id, (-1).into())["MediaSources"][0];
        let url = source["TranscodingUrl"].as_str().map(str::to_owned);
        (source["SupportsDirectPlay"] == true, url)
    };
    assert_eq!(form(&blue), (true, None));
    let (is_file, url) = form(&night);
    assert!(!is_file);

    let data: Vec<u8> = (0..10_000_u32).map(|i| i as u8).collect();
    std::fs::write(room.films.join(format!("{blue}.mkv")), &data).unwrap();
    std::fs::write(room.films.join(format!("{night}-60.mkv")), &data).unwrap();
    let key = format!("Authorization: MediaBrowser Token=\"{KEY}\"\r\n");
    let ask = |path: &str, range: &str| {
        let (head, data) = room.ask(&format!("GET {path}"), &format!("{key}{range}"), "");
        (head.split(' ').nth(1).unwrap().to_owned(), head, data)
    };
    let file = format!("/Videos/{blue}/stream?static=true&mediaSourceId={blue}");
    let (status, _, all) = ask(&file, "");
    assert_eq!((status.as_str(), &all), ("200", &data));
    let (status, head, part) = ask(&file, "Range: bytes=9990-\r\n");
    assert_eq!((status.as_str(), &part[..]), ("206", &data[9990..]));
    assert!(head.contains("Content-Range: bytes 9990-9999/10000"));
    let (status, _, part) = ask(&file, "Range: bytes=256-511\r\n");
    assert_eq!((status.as_str(), &part[..]), ("206", &data[256..512]));
    assert_eq!(ask(&file, "Range: bytes=10000-\r\n").0, "416");
    let made = url.unwrap();
    assert_eq!(ask(&made, "").0, "404");
    let (status, _, all) = ask(&format!("{made}&StartTimeTicks=600000000"), "");
    assert_eq!((status.as_str(), &all), ("200", &data));
}

#[test]
fn it_keeps_what_a_client_reports() {
    let room = Room::new("reports");
    let night = Sample::default().search("Night").unwrap().remove(0).id;
    let report = |event: &str, minutes: u64, is_paused: bool| {
        let ticks = minutes * 60 * 10_000_000;
        let body = json!({"ItemId": night, "PositionTicks": ticks, "IsPaused": is_paused});
        room.post(&format!("/Sessions/Playing{event}"), &body);
    };
    report("", 0, false);
    report("/Progress", 9, true);
    report("/Stopped", 10, false);
    let first = &room.get("/UserItems/Resume")["Items"][0];
    assert_eq!(first["Id"], night);
    assert_eq!(
        first["UserData"]["PlaybackPositionTicks"],
        6_000_000_000_u64
    );
    let events = room.get("/lab/reports");
    let events = events
        .as_array()
        .unwrap()
        .iter()
        .map(|report| &report["event"]);
    assert_eq!(
        events.collect::<Vec<_>>(),
        ["playing", "progress", "stopped"]
    );
}

#[test]
fn a_connection_stays_and_lists_come_in_chunks() {
    let room = Room::new("chunks");
    let mut stream = TcpStream::connect(room.address).unwrap();
    let ask = format!(
        "GET /Items?searchTerm=e HTTP/1.1\r\nAuthorization: MediaBrowser Token=\"{KEY}\"\r\n\r\n"
    );
    // The second one is there before the first one has its answer.
    stream.write_all(ask.repeat(2).as_bytes()).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let answers: Vec<_> = answer.split("HTTP/1.1 200 OK").skip(1).collect();
    assert_eq!(answers.len(), 2);
    for answer in answers {
        let (head, mut rest) = answer.split_once("\r\n\r\n").unwrap();
        assert!(head.contains("Transfer-Encoding: chunked"));
        let mut chunks = 0;
        let mut json = String::new();
        loop {
            let (length, more) = rest.split_once("\r\n").unwrap();
            let length = usize::from_str_radix(length, 16).unwrap();
            json += &more[..length];
            rest = &more[length + 2..];
            if length == 0 {
                break;
            }
            chunks += 1;
        }
        assert!(chunks > 1 && rest.is_empty());
        let json: Value = serde_json::from_str(&json).unwrap();
        let count = Sample::default().search("e").unwrap().len();
        assert_eq!(json["TotalRecordCount"], count);
    }
}

fn connected(room: &Room) -> lumo_player::jellyfin::Jellyfin {
    use lumo_player::{
        library::Account,
        sample::{LOOKS, SERVER},
    };
    let mut library = lumo_player::jellyfin::Jellyfin::new(
        "test-device".into(),
        std::sync::Arc::new(rustls::RootCertStore::empty()),
    );
    assert_eq!(library.account().unwrap(), Account::Nobody);
    assert!(library.home().is_err());
    library.sign_in(&room.address.to_string()).unwrap();
    for _ in 0..LOOKS {
        assert_eq!(
            library.account().unwrap(),
            Account::Code {
                server: SERVER.into(),
                code: CODE.into()
            }
        );
    }
    assert_eq!(
        library.account().unwrap(),
        Sample::default().account().unwrap()
    );
    assert!(library.sign_in("other").is_err());
    library
}

#[test]
fn a_missed_answer_keeps_the_code_on_the_screen() {
    use lumo_line::{
        page::{Order, Page, Value},
        player::address,
    };
    use lumo_player::{pages::Visit, sample::LOOKS};
    let room = Room::new("missed");
    let mut library = lumo_player::jellyfin::Jellyfin::new(
        "test-device".into(),
        std::sync::Arc::new(rustls::RootCertStore::empty()),
    );
    library.sign_in(&room.address.to_string()).unwrap();
    let mut visit = Visit::new(6);
    let root = address(6, "home");
    let mut look = || {
        let order = Order::Page(root.clone());
        let reply = visit.request(&mut library, &order, false).unwrap();
        Page::read(&reply.lines, &root).unwrap().rows.remove(0)
    };
    let flag = room.films.join("starting");
    std::fs::write(&flag, []).unwrap();
    let missed = look();
    // Base asks again only while a row has this name.
    assert_eq!(missed.id, "code");
    assert_eq!(missed.value, Value::Fact(CODE.into()));
    assert!(
        missed
            .help
            .starts_with("The server could not complete this request.")
    );
    std::fs::remove_file(flag).unwrap();
    for _ in 0..LOOKS {
        assert_eq!(look().id, "code");
    }
    assert_eq!(look().id, "refresh");
}

#[test]
fn a_refused_code_ends_and_a_missed_answer_does_not() {
    use lumo_player::library::Account;
    let room = Room::new("refused");
    let flag = room.films.join("refuse-code");
    for status in ["401", "403", "404"] {
        let mut library = lumo_player::jellyfin::Jellyfin::new(
            "test-device".into(),
            std::sync::Arc::new(rustls::RootCertStore::empty()),
        );
        library.sign_in(&room.address.to_string()).unwrap();
        std::fs::write(&flag, "503").unwrap();
        while library.account().is_ok() {}
        assert!(matches!(library.identity(), Account::Code { .. }));
        std::fs::write(&flag, status).unwrap();
        let why = library.account().unwrap_err();
        assert_eq!(library.identity(), Account::Nobody, "{status}");
        let reason = if status == "404" {
            "This code has expired."
        } else {
            "The server refused this code."
        };
        assert_eq!(
            why,
            format!("{reason} Get a new code for this server."),
            "{status}"
        );
    }
}

#[test]
fn recently_added_does_not_wait_behind_resume() {
    let room = Room::new("together");
    let mut library = connected(&room);
    std::fs::write(room.films.join("together"), []).unwrap();
    assert_eq!(library.home().unwrap(), Sample::default().home().unwrap());
}

#[test]
fn a_server_that_looks_long_for_new_films_only_costs_their_row() {
    let room = Room::new("slow");
    let mut library = connected(&room);
    let flag = room.films.join("slow-latest");
    std::fs::write(&flag, []).unwrap();
    let start = std::time::Instant::now();
    let home = library.home().unwrap();
    assert!(start.elapsed() < std::time::Duration::from_millis(3500));
    let mut expected = Sample::default().home().unwrap();
    let added = std::mem::take(&mut expected.added);
    assert_eq!(home, expected);
    std::fs::remove_file(flag).unwrap();
    assert_eq!(library.home().unwrap().added, added);
}

#[test]
fn client_matches_every_kind_of_page() {
    let room = Room::new("client-pages");
    let mut library = connected(&room);
    let mut sample = Sample::default();
    let home = library.home().unwrap();
    assert_eq!(home, sample.home().unwrap());
    let mut folders = home.folders;
    let mut total = 0;
    while let Some(folder) = folders.pop() {
        let entries = library.list(&folder.id).unwrap();
        total += entries.len();
        assert_eq!(entries, sample.list(&folder.id).unwrap());
        folders.extend(entries.into_iter().filter(|entry| !entry.kind.plays()));
    }
    assert!(total > 90);
    for terms in ["Blue", "Überfahrt", "Radio", "Low", "Everything & the rest"] {
        assert_eq!(
            library.search(terms).unwrap(),
            sample.search(terms).unwrap()
        );
    }
    // The last episodes of a season and of the show.
    let radio = sample.search("Radio").unwrap().remove(0).id;
    let seasons = sample.list(&radio).unwrap();
    let ends: Vec<_> = seasons
        .iter()
        .map(|season| sample.list(&season.id).unwrap().pop().unwrap())
        .collect();
    for entry in home
        .begun
        .iter()
        .chain(&home.next)
        .chain(&sample.search("Night").unwrap())
        .chain(&sample.search("Clock").unwrap())
        .chain(&ends)
    {
        assert_eq!(
            library.title(&entry.id).unwrap(),
            sample.title(&entry.id).unwrap()
        );
    }
    let blue = &home.begun[0].id;
    // The covers go another way than all lists.
    let [mut found, mut bare] = [0; 2];
    let [theirs, ours] = [library.pictures().unwrap(), sample.pictures().unwrap()];
    for name in ["Blue", "Low Water", "Radio", "Upstairs", "Street Recording"] {
        match sample.search(name).unwrap().remove(0).art {
            Some(art) => {
                let picture = theirs.picture(&art);
                assert!(picture.is_some() && picture == ours.picture(&art), "{name}");
                found += 1;
            }
            None => bare += 1,
        }
    }
    assert_eq!((found, bare), (4, 1));
    assert!(theirs.picture(&"f".repeat(32)).is_none() && theirs.picture("..").is_none());
    assert_eq!(
        library.subtitles(blue, 3).unwrap(),
        sample.subtitles(blue, 3).unwrap()
    );
    // The server draws these. It has no text for them.
    assert!(library.subtitles(blue, 5).is_err());
    assert!(library.title("..").is_err());
    library.sign_out().unwrap();
    assert!(library.list(blue).is_err());
    assert!(library.search("Night").is_err());
}

#[test]
fn client_marks_a_film_and_takes_it_back() {
    let room = Room::new("client-marks");
    let mut library = connected(&room);
    let film = library.home().unwrap().begun.remove(0);
    assert!(!film.is_seen && !film.position.is_zero());
    for is_seen in [true, false] {
        library.mark(&film.id, is_seen).unwrap();
        let now = library.title(&film.id).unwrap().item;
        assert_eq!(
            (now.is_seen, now.position),
            (is_seen, std::time::Duration::ZERO)
        );
        let begun = library.home().unwrap().begun;
        assert!(begun.iter().all(|item| item.id != film.id));
    }
    assert!(library.mark(&"f".repeat(32), true).is_err());
    assert!(library.mark("..", true).is_err());
}

#[test]
fn client_hears_a_song_while_the_next_one_opens() {
    use lumo_player::library::Moment;
    use std::time::Duration;
    let room = Room::new("client-songs");
    let mut library = connected(&room);
    let mut sample = Sample::default();
    let mut find = |name| library.search(name).unwrap().remove(0).id;
    let [first, second, film] = ["Unfolded", "North of Here", "Blue Hour"].map(&mut find);
    for from in [0, 100, 232].map(Duration::from_secs) {
        let mut song = library.song(&first, from).unwrap();
        // The real one does not begin in the last five seconds.
        let start = from.min(Duration::from_secs(233 - 5));
        assert_eq!(song.from, start);
        let mut data = [Vec::new(), Vec::new()];
        song.stream.read_to_end(&mut data[0]).unwrap();
        let mut expected = sample.song(&first, start).unwrap();
        expected.stream.read_to_end(&mut data[1]).unwrap();
        assert!(!data[0].is_empty() && data[0] == data[1]);
    }
    assert!(library.song(&film, Duration::ZERO).is_err());
    let at = Duration::from_secs(60);
    assert!(library.report(Moment::Plays, at).is_err());
    library.report(Moment::Begins, Duration::ZERO).unwrap();
    library.song(&second, Duration::ZERO).unwrap();
    library.report(Moment::Plays, at).unwrap();
    library.report(Moment::Ends, at).unwrap();
    library.report(Moment::Begins, Duration::ZERO).unwrap();
    let reports = room.get("/lab/reports");
    let reports: Vec<_> = reports.as_array().unwrap().iter().collect();
    let events: Vec<_> = reports
        .iter()
        .map(|report| (&report["event"], &report["body"]["ItemId"]))
        .collect();
    let [first, second] = [first, second].map(Value::from);
    let [playing, progress, stopped] = ["playing", "progress", "stopped"].map(Value::from);
    assert_eq!(
        events,
        [
            (&playing, &first),
            (&progress, &first),
            (&stopped, &first),
            (&playing, &second)
        ]
    );
}

#[test]
fn a_failed_conversion_is_a_server_reply_and_keeps_the_sign_in() {
    use lumo_player::library::{Account, Wish};
    use std::time::Duration;
    let room = Room::new("server-reply");
    let mut library = connected(&room);
    let id = library.search("Blue").unwrap().remove(0).id;
    let wish = Wish {
        video_only: false,
        id: id.clone(),
        from: Duration::ZERO,
        sound: None,
        drawn: None,
    };
    let flag = room.films.join("failed-conversion");
    std::fs::write(&flag, []).unwrap();
    let why = library
        .convert(&wish)
        .err()
        .expect("server refused the stream");
    assert_eq!(
        why,
        "Jellyfin could not prepare this video. Check playback on the server."
    );
    assert!(matches!(library.identity(), Account::SignedIn { .. }));
    std::fs::remove_file(flag).unwrap();
    std::fs::write(room.films.join(format!("{id}-0.mkv")), b"video").unwrap();
    assert!(library.convert(&wish).is_ok());
}

#[test]
fn client_selects_ranges_remux_and_resume() {
    use lumo_player::library::{Data, Moment, Wish};
    use std::io::{Seek, SeekFrom};
    use std::time::Duration;
    let room = Room::new("client-data");
    let mut library = connected(&room);
    let id = library.search("Blue").unwrap().remove(0).id;
    let source = b"just test bytes";
    std::fs::write(room.films.join(format!("{id}.mkv")), source).unwrap();
    let wish = Wish {
        video_only: false,
        id: id.clone(),
        from: Duration::ZERO,
        sound: None,
        drawn: None,
    };
    let Data::File { mut file, .. } = library.open(&wish).unwrap() else {
        panic!("expected an unchanged file")
    };
    file.seek(SeekFrom::End(-5)).unwrap();
    let mut part = String::new();
    file.read_to_string(&mut part).unwrap();
    assert_eq!(part, "bytes");
    drop(file);
    let position = Duration::from_secs(1264);
    library.report(Moment::Begins, Duration::ZERO).unwrap();
    library.report(Moment::Paused, position).unwrap();
    library.report(Moment::Ends, position).unwrap();
    assert!(library.report(Moment::Plays, position).is_err());
    let last = library.home().unwrap().begun.remove(0);
    assert_eq!(last.id, id);
    assert_eq!(last.position, position);
    let events = room.get("/lab/reports");
    assert_eq!(events.as_array().unwrap().len(), 3);
    assert_eq!(events[1]["body"]["IsPaused"], true);
    std::fs::write(room.films.join(format!("{id}-60.mkv")), source).unwrap();
    let seek = Wish {
        from: Duration::from_secs(60),
        ..wish
    };
    let Data::Stream {
        mut stream,
        zero,
        video_converted: true,
        pace: Some(_),
    } = library.convert(&seek).unwrap()
    else {
        panic!("expected a new stream")
    };
    assert_eq!(zero, Duration::ZERO);
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, source);
}

#[test]
fn a_revoked_viewer_cannot_return_to_the_library() {
    let room = Room::new("revoked");
    let mut library = connected(&room);
    room.post("/Sessions/Logout", &json!({}));
    assert!(library.home().is_err());
    assert_eq!(
        library.account().unwrap(),
        lumo_player::library::Account::Nobody
    );
    assert!(library.search("Fog").is_err());
}

mod saved {
    use super::*;
    use lumo_player::library::Account;
    use lumo_player::logins::Allowed;
    use lumo_player::sample::LOOKS;
    use lumo_player::servers::Servers;
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    struct Test {
        room: Room,
        folder: PathBuf,
        base: PathBuf,
        file: PathBuf,
    }

    impl Test {
        fn new(name: &str) -> Self {
            let room = Room::new(name);
            let base = room.films.join("base");
            let folder = room.films.join("player");
            let file = folder.join("session.json");
            fs::create_dir(&base).unwrap();
            fs::create_dir(&folder).unwrap();
            fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
            Self {
                room,
                folder,
                base,
                file,
            }
        }
        fn open(&self) -> std::io::Result<Servers> {
            Allowed::after_reset(&self.base)?
                .saved(&self.folder, rustls::RootCertStore::empty().into())
        }
        fn login(&self) -> Servers {
            let mut library = self.open().unwrap();
            assert_eq!(library.account().unwrap(), Account::Nobody);
            library.sign_in(&self.room.address.to_string()).unwrap();
            for _ in 0..LOOKS {
                assert!(matches!(library.account().unwrap(), Account::Code { .. }));
                assert!(!self.file.exists());
            }
            assert_eq!(
                library.account().unwrap(),
                Sample::default().account().unwrap()
            );
            assert_eq!(fs::metadata(&self.file).unwrap().mode() & 0o777, 0o600);
            library
        }
        fn another(&self, offline: bool) -> std::thread::JoinHandle<()> {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let mut data: Value = serde_json::from_slice(&fs::read(&self.file).unwrap()).unwrap();
            data["address"] = format!("http://{}", listener.local_addr().unwrap()).into();
            fs::write(&self.file, serde_json::to_vec(&data).unwrap()).unwrap();
            std::thread::spawn(move || {
                let mut stream = listener.accept().unwrap().0;
                let mut input = [0; 4096];
                let n = stream.read(&mut input).unwrap();
                let head = std::str::from_utf8(&input[..n]).unwrap();
                assert!(head.starts_with("GET /System/Info/Public "));
                assert!(!head.contains(KEY));
                if !offline {
                    let body = json!({"Id":"b".repeat(32)}).to_string();
                    write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",body.len(),body).unwrap();
                }
            })
        }
    }

    #[test]
    fn restart_reset_and_sign_out() {
        let test = Test::new("restart");
        let mut first = test.open().unwrap();
        first.sign_in(&test.room.address.to_string()).unwrap();
        drop(first);
        let library = test.login();
        assert!(test.open().is_err());
        drop(library);
        let marker = test.base.join(lumo_line::reset::MARK);
        fs::write(&marker, []).unwrap();
        assert!(test.open().is_err());
        assert!(test.file.exists());
        fs::remove_file(marker).unwrap();
        let mut library = test.open().unwrap();
        assert_eq!(
            library.account().unwrap(),
            Sample::default().account().unwrap()
        );
        assert_eq!(library.home().unwrap(), Sample::default().home().unwrap());
        library.sign_out().unwrap();
        drop(library);
        assert!(!test.file.exists());
        assert_eq!(test.open().unwrap().account().unwrap(), Account::Nobody);
    }

    #[test]
    fn an_address_with_a_capital_scheme_opens_again() {
        let test = Test::new("capital");
        let mut library = test.open().unwrap();
        let address = format!("Http://{}", test.room.address);
        library.sign_in(&address).unwrap();
        while matches!(library.account().unwrap(), Account::Code { .. }) {}
        drop(library);
        let saved: Value = serde_json::from_slice(&fs::read(&test.file).unwrap()).unwrap();
        assert_eq!(saved["address"], address.to_lowercase());
        let account = test.open().unwrap().account().unwrap();
        assert!(matches!(account, Account::SignedIn { .. }));
    }

    #[test]
    fn worker_uses_only_the_directory_opened_at_start() {
        let test = Test::new("moved");
        let mut library = test.open().unwrap();
        let saved = test.room.films.join("moved");
        fs::rename(&test.folder, &saved).unwrap();
        fs::create_dir(&test.folder).unwrap();
        fs::write(&test.file, "unrelated").unwrap();
        let address = test.room.address.to_string();
        let mut library = std::thread::spawn(move || {
            library.sign_in(&address).unwrap();
            for _ in 0..LOOKS {
                assert!(matches!(library.account().unwrap(), Account::Code { .. }));
            }
            assert!(matches!(
                library.account().unwrap(),
                Account::SignedIn { .. }
            ));
            library
        })
        .join()
        .unwrap();
        let file = saved.join("session.json");
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
        assert!(!saved.join("session.new").exists());
        library.sign_out().unwrap();
        assert!(!file.exists());
        assert_eq!(fs::read_to_string(&test.file).unwrap(), "unrelated");
    }

    #[test]
    fn a_forbidden_title_keeps_the_session_and_other_items_available() {
        let test = Test::new("forbidden");
        let mut library = test.login();
        let saved = fs::read(&test.file).unwrap();
        let message = library.title(&"f".repeat(32)).unwrap_err();
        assert!(matches!(library.identity(), Account::SignedIn { .. }));
        assert_eq!(message, "This account cannot access that item.");
        assert!(test.file.exists() && fs::read(&test.file).unwrap() == saved);
        assert_eq!(library.home().unwrap(), Sample::default().home().unwrap());
        drop(library);
        assert_eq!(
            test.open().unwrap().home().unwrap(),
            Sample::default().home().unwrap()
        );
    }

    #[test]
    fn a_denied_public_identity_check_does_not_revoke_a_saved_session() {
        let test = Test::new("public-denied");
        drop(test.login());
        let flag = test.room.films.join("deny-public");
        fs::write(&flag, []).unwrap();
        let mut library = test.open().unwrap();
        assert!(library.home().is_err());
        assert!(test.file.exists());
        fs::remove_file(flag).unwrap();
        assert_eq!(library.home().unwrap(), Sample::default().home().unwrap());
    }

    #[test]
    fn recently_added_can_be_unavailable_or_report_a_revoked_sign_in() {
        let test = Test::new("recent-denied");
        drop(test.login());
        let mut expected = Sample::default().home().unwrap();
        expected.added.clear();
        let flag = test.room.films.join("refuse-latest");
        for status in ["403", "503"] {
            fs::write(&flag, status).unwrap();
            assert_eq!(test.open().unwrap().home().unwrap(), expected);
            assert!(test.file.exists());
        }
        fs::write(&flag, "401").unwrap();
        let mut library = test.open().unwrap();
        assert!(library.home().is_err());
        assert_eq!(library.identity(), Account::Nobody);
        drop(library);
        assert_eq!(test.open().unwrap().identity(), Account::Nobody);
    }

    #[test]
    fn a_revocation_during_the_audiobook_check_also_closes_the_library() {
        let test = Test::new("books-denied");
        let mut library = test.login();
        fs::write(test.room.films.join("revoke-books"), []).unwrap();
        assert!(library.home().is_err());
        assert_eq!(library.identity(), Account::Nobody);
    }

    #[test]
    fn a_revoked_login_is_forgotten() {
        let test = Test::new("renew");
        drop(test.login());
        test.room.post("/Sessions/Logout", &json!({}));
        assert!(test.open().unwrap().home().is_err());
        assert_eq!(test.open().unwrap().account().unwrap(), Account::Nobody);
    }

    #[test]
    fn server_replaced_at_same_address() {
        let test = Test::new("changed-server");
        drop(test.login());
        let server = test.another(false);
        assert!(test.open().unwrap().home().is_err());
        server.join().unwrap();
        assert_eq!(test.open().unwrap().account().unwrap(), Account::Nobody);
    }

    #[test]
    fn local_sign_out_precedes_server_logout() {
        let test = Test::new("depart");
        drop(test.login());
        let server = test.another(true);
        let message = test.open().unwrap().sign_out().unwrap_err();
        server.join().unwrap();
        assert!(message.starts_with("Signed out here."));
        assert!(!test.file.exists());
        assert_eq!(test.open().unwrap().account().unwrap(), Account::Nobody);
    }

    #[test]
    fn private_single_file_and_incomplete_writes() {
        let test = Test::new("single-file");
        drop(test.login());
        let other = test.base.join("other");
        fs::rename(&test.file, &other).unwrap();
        symlink(&other, &test.file).unwrap();
        assert!(test.open().is_err());
        fs::remove_file(&test.file).unwrap();
        fs::hard_link(&other, &test.file).unwrap();
        assert!(test.open().is_err());
        fs::remove_file(&other).unwrap();
        let set = |path, mode| fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
        set(&test.folder, 0o755);
        assert!(test.open().is_err());
        set(&test.folder, 0o700);
        set(&test.file, 0o644);
        assert!(test.open().is_err());
        set(&test.file, 0o600);
        let new = test.folder.join("session.new");
        fs::rename(&test.file, &new).unwrap();
        assert_eq!(test.open().unwrap().account().unwrap(), Account::Nobody);
        assert!(!new.exists());
        fs::write(&test.file, [b'a'; 4097]).unwrap();
        set(&test.file, 0o600);
        assert!(test.open().is_err());
    }

    #[test]
    fn offline_home_keeps_an_exit_without_disclosing_the_login() {
        use lumo_line::{
            page::{Answer, Choice, Order, Page},
            player::address,
        };
        use lumo_player::pages::Visit;
        let test = Test::new("offline-page");
        drop(test.login());
        let server = test.another(true);
        let mut app = test.open().unwrap();
        let mut visit = Visit::new(6);
        let root = address(6, "home");
        let reply = visit
            .request(&mut app, &Order::Page(root.clone()), false)
            .unwrap();
        let picker = Page::read(&reply.lines, &root).unwrap();
        assert_eq!(picker.summary, "Sources");
        assert_eq!(picker.rows[0].id, "source-jellyfin");
        assert!(!reply.lines.join("").contains(KEY));
        assert!(!server.is_finished());
        let home = address(6, "source-jellyfin");
        let reply = visit
            .request(&mut app, &Order::Page(home.clone()), false)
            .unwrap();
        server.join().unwrap();
        let page = Page::read(&reply.lines, &home).unwrap();
        assert_eq!(
            page.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["retry", "settings"]
        );
        assert!(!reply.lines.join("").contains(KEY));
        let confirm = address(6, "logout");
        visit
            .request(&mut app, &Order::Page(confirm.clone()), false)
            .unwrap();
        let logout = Order::Choose {
            page: confirm.clone(),
            row: "confirm".into(),
            choice: Choice::Action,
        };
        let reply = visit.request(&mut app, &logout, false).unwrap();
        assert_eq!(Answer::read(&reply.lines).go.as_deref(), Some("home"));
        let start = Page::read(&reply.lines, &confirm).unwrap();
        assert_eq!(start.summary, "Sources");
        assert!(start.about.starts_with("Signed out here."));
        assert_eq!(app.identity(), Account::Nobody);
        assert!(!test.file.exists());
    }
}

#[test]
fn client_lets_the_server_draw_the_subtitles_of_a_disc() {
    use lumo_player::library::{Data, Wish};
    use std::time::Duration;
    let room = Room::new("client-drawn");
    let mut library = connected(&room);
    let id = library.search("Blue").unwrap().remove(0).id;
    std::fs::write(room.films.join(format!("{id}.mkv")), "the file").unwrap();
    std::fs::write(room.films.join(format!("{id}-0.mkv")), "converted").unwrap();
    let mut wish = Wish {
        video_only: false,
        id,
        from: Duration::ZERO,
        sound: None,
        drawn: Some(5),
    };
    let Data::Stream {
        mut stream,
        video_converted: true,
        ..
    } = library.open(&wish).unwrap()
    else {
        panic!("expected converted pictures")
    };
    let mut all = String::new();
    stream.read_to_string(&mut all).unwrap();
    assert_eq!(all, "converted");
    // Text, sound and nothing at all are not for the server to draw.
    for other in [3, 1, 9] {
        wish.drawn = Some(other);
        assert!(library.open(&wish).is_err(), "{other}");
    }
    wish.drawn = None;
    assert!(matches!(library.open(&wish), Ok(Data::File { .. })));
}

#[test]
fn a_picture_in_4k_stays_that_large_as_long_as_the_server_keeps_up() {
    use lumo_player::library::{Data, Wish};
    use lumo_player::pace::Pace;
    use std::time::Duration;
    let room = Room::new("client-large");
    let mut library = connected(&room);
    let id = library.search("Blue").unwrap().remove(0).id;
    for (name, text) in [("0", "full"), ("0-hevc", "large")] {
        std::fs::write(room.films.join(format!("{id}-{name}.mkv")), text).unwrap();
    }
    let wish = Wish {
        video_only: false,
        id,
        from: Duration::ZERO,
        sound: None,
        drawn: None,
    };
    let made = |library: &mut dyn Library| -> (String, Option<Pace>) {
        let Data::Stream {
            mut stream,
            video_converted: true,
            pace,
            ..
        } = library.convert(&wish).unwrap()
        else {
            panic!("expected converted pictures")
        };
        let mut all = String::new();
        stream.read_to_string(&mut all).unwrap();
        (all, pace)
    };
    let (picture, pace) = made(&mut library);
    assert_eq!(picture, "large");
    // A jump asks for the same again. The first encoder ends by itself.
    assert_eq!(made(&mut library).0, "large");
    pace.unwrap().give_up();
    for _ in 0..2 {
        let (picture, pace) = made(&mut library);
        assert!(picture == "full" && pace.is_none());
    }
    let reports = room.get("/lab/reports");
    let is_end = |report: &&Value| report["event"] == "encoder";
    assert_eq!(reports.as_array().unwrap().iter().filter(is_end).count(), 1);
    // A server without the encoder says so at once, and is not asked a second time.
    std::fs::write(room.films.join("no-hevc"), "").unwrap();
    let mut library = connected(&room);
    for _ in 0..2 {
        let (picture, pace) = made(&mut library);
        assert!(picture == "full" && pace.is_none());
    }
}
