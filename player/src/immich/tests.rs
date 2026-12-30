// SPDX-License-Identifier: GPL-2.0-or-later
//! The photo server's side in a few lines. The real one runs in `make check-player-immich`.
use super::*;
use crate::library::{Item, Kind, Wish};
use crate::logins::tests::Room;
use std::fs::Permissions;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex;

const KEY: &str = "Lh4bDkEy0";
const A: &str = "0c9d1c70-e0f3-4b5d-831b-a5725ef81b12";
const B: &str = "2425e53e-dd21-49d1-a0a5-99321ba7b392";

/// It answers each question by its path and its body, and remembers both.
struct Host {
    address: SocketAddr,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Host {
    fn new(answer: impl Fn(&str, &Value) -> (u16, Value) + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let all = asked.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut text = Vec::new();
                let (head, body) = loop {
                    let mut part = [0; 4096];
                    let count = stream.read(&mut part).unwrap();
                    text.extend(&part[..count]);
                    let sent = String::from_utf8(text.clone()).unwrap();
                    let Some((head, body)) = sent.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("Content-Length: "));
                    if body.len() == length.map_or(0, |length| length.parse().unwrap()) {
                        break (head.to_owned(), body.to_owned());
                    }
                };
                let path = head
                    .split(' ')
                    .nth(1)
                    .unwrap()
                    .strip_prefix("/api")
                    .unwrap();
                all.lock().unwrap().push(format!("{path}{body}"));
                let key = format!("Authorization: Bearer {KEY}");
                let is_known = head.lines().any(|line| line == key)
                    || ["/server/version", "/server/features", "/auth/login"].contains(&path);
                let body = serde_json::from_str(&body).unwrap_or_default();
                let (status, reply) = match is_known {
                    true => answer(path, &body),
                    false => (401, json!({"message":"Its own words"})),
                };
                let reply = reply.to_string();
                let length = reply.len();
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {length}\r\n\r\n{reply}"
                )
                .unwrap();
            }
        });
        Self { address, asked }
    }

    fn login(&self) -> Login {
        Login {
            address: self.address.to_string(),
            name: " ada@example.org ".into(),
            password: "lantern ü".into(),
        }
    }

    fn signed_in(&self) -> Immich {
        let mut photos = Immich::new(roots());
        photos.sign_in(&self.login()).unwrap();
        self.asked();
        photos
    }

    /// Since the last time.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

fn roots() -> Arc<RootCertStore> {
    RootCertStore::empty().into()
}

/// The answers of a server that has let somebody in.
fn usual(path: &str) -> (u16, Value) {
    match path {
        "/server/version" => (200, json!({"major":3,"minor":2,"patch":0})),
        "/auth/login" => (
            201,
            json!({"accessToken":KEY,"name":"Ada","userEmail":"ada@example.org"}),
        ),
        "/users/me" => (200, json!({"id":A})),
        "/auth/logout" => (200, json!({"successful":true})),
        _ => (400, json!({"message":"Not found or no album.read access"})),
    }
}

fn taken(id: &str, time: &str, kind: &str) -> Value {
    json!({"id":id,"type":kind,"originalFileName":"one.jpg","localDateTime":time,"exifInfo":null})
}

fn rows(items: &[Item]) -> Vec<(&str, Option<&str>)> {
    items
        .iter()
        .map(|item| (item.name.as_str(), item.note.as_deref()))
        .collect()
}

#[test]
fn the_password_goes_once_to_the_server_and_never_to_the_card() {
    let host = Host::new(|path, _| usual(path));
    let room = Room::new("immich");
    let open = || {
        let [_, _, place] = room.places();
        Immich::saved(place, roots())
    };
    let mut photos = open();
    assert_eq!(photos.account(), Account::Nobody);
    assert_eq!(photos.home(true), Err(GONE));
    photos.sign_in(&host.login()).unwrap();
    let ada = Account::SignedIn {
        server: "Immich".into(),
        user: "Ada".into(),
    };
    assert_eq!(photos.account(), ada);
    assert_eq!(
        host.asked(),
        [
            "/server/version",
            "/auth/login{\"email\":\"ada@example.org\",\"password\":\"lantern ü\"}"
        ]
    );
    let file = std::fs::read_to_string(room.0.join("photos.json")).unwrap();
    assert!(file.contains(KEY) && !file.contains("lantern"), "{file}");
    drop(photos);
    let mut photos = open();
    assert_eq!(photos.account(), ada);
    let home = photos.home(false).unwrap();
    assert_eq!((home.folders.len(), &*home.folders[0].id), (1, "pm"));
    assert_eq!(
        photos.home(true).unwrap().folders,
        photos.list("pm").unwrap()
    );
    // The key ends there, too.
    host.asked();
    photos.sign_out().unwrap();
    assert_eq!(host.asked(), ["/auth/logout{}"]);
    assert_eq!(photos.account(), Account::Nobody);
    assert!(!room.0.join("photos.json").exists());
    // Somebody has changed the file.
    let other_key = file.replace(KEY, "a\\r\\nb");
    let other_address = file.replace("http://", "http://x@");
    for file in ["{}", "", &other_key, &other_address] {
        let path = room.0.join("photos.json");
        std::fs::write(&path, file).unwrap();
        std::fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
        drop(photos);
        photos = open();
        assert_eq!(photos.account(), Account::Nobody, "{file}");
    }
    std::fs::write(room.0.join("photos.json"), &file).unwrap();
    drop(photos);
    assert_eq!(open().account(), ada);
}

#[test]
fn every_failed_sign_in_says_what_to_do() {
    let version = |major: u32, minor: u32| json!({"major":major,"minor":minor,"patch":0});
    let login = |status: u16, reply: Value, is_open: bool| {
        move |path: &str, _: &Value| match path {
            "/auth/login" => (status, reply.clone()),
            "/server/features" => (200, json!({"passwordLogin":is_open})),
            _ => usual(path),
        }
    };
    let hosts = [
        (Host::new(login(401, json!({}), true)), WRONG),
        (Host::new(login(400, json!({}), true)), WRONG),
        (Host::new(login(401, json!({}), false)), CLOSED),
        (
            Host::new(login(201, json!({"accessToken":"a b"}), true)),
            BAD,
        ),
        (Host::new(login(500, json!({}), true)), failure::SERVER),
        (Host::new(|_, _| (503, json!({}))), failure::SERVER),
        (Host::new(move |_, _| (200, version(3, 1))), OLD),
        (Host::new(move |_, _| (200, version(2, 9))), OLD),
        (Host::new(|_, _| (200, json!({"name":"else"}))), OTHER),
        (Host::new(|_, _| (404, json!({}))), OTHER),
    ];
    for (host, why) in &hosts {
        let mut photos = Immich::new(roots());
        assert_eq!(photos.sign_in(&host.login()), Err(*why));
        assert_eq!(photos.account(), Account::Nobody);
        // The page has room for so much.
        assert!(why.chars().count() <= 80, "{why}");
    }
    let nobody = Login {
        address: "a b".into(),
        ..hosts[0].0.login()
    };
    assert_eq!(Immich::new(roots()).sign_in(&nobody), Err(ADDRESS));
}

#[test]
fn an_album_comes_in_its_own_order_with_its_videos() {
    let host = Host::new(|path, wish| match path {
        "/albums" => (
            200,
            json!([
                {"id":A,"albumName":"Empty","albumThumbnailAssetId":null},
                {"id":B,"albumName":"Old","startDate":"2019-01-02T00:00:00.000Z","endDate":"2020-01-02T00:00:00.000Z"},
                {"id":A,"albumName":"Harbor","albumThumbnailAssetId":B,
                 "startDate":"2024-06-01T00:00:00.000Z","endDate":"2024-06-02T00:00:00.000Z"},
                {"id":"../x","albumName":"Strange"},
            ]),
        ),
        _ if path == format!("/albums/{A}") => {
            (200, json!({"id":A,"albumName":"Harbor","order":"asc"}))
        }
        "/search/metadata" if wish["cursor"].is_null() => {
            let mut one = taken(A, "2024-06-01T09:05:00.000Z", "IMAGE");
            one["exifInfo"] =
                json!({"description":"At the pier","city":"Lisbon","country":"Portugal"});
            // It moves for a moment.
            one["duration"] = 2900.into();
            let mut two = taken(B, "2024-06-01T09:06:00.000Z", "VIDEO");
            two["duration"] = 72_500.into();
            let sound = taken(B, "2024-06-01T09:06:30.000Z", "AUDIO");
            (
                200,
                json!({"assets":{"items":[one,two,sound],"nextCursor":"more"}}),
            )
        }
        "/search/metadata" => {
            let mut three = taken(B, "", "IMAGE");
            three["exifInfo"] = json!({"description":"","city":null,"country":"Portugal"});
            let strange = taken("x", "2024-06-01T09:07:00.000Z", "IMAGE");
            (
                200,
                json!({"assets":{"items":[three,strange],"nextCursor":null}}),
            )
        }
        _ => usual(path),
    });
    let mut photos = host.signed_in();
    let albums = photos.list("pm-albums").unwrap();
    let names: Vec<_> = albums
        .iter()
        .map(|album| (&*album.name, album.year))
        .collect();
    assert_eq!(
        names,
        [("Harbor", Some(2024)), ("Old", Some(2019)), ("Empty", None)]
    );
    assert_eq!(albums[0].art, Some(format!("ps-{B}")));
    host.asked();
    let found = photos.list(&albums[0].id).unwrap();
    assert_eq!(
        rows(&found),
        [
            ("June 1, 2024, 9:05", Some("At the pier · Lisbon, Portugal")),
            ("June 1, 2024, 9:06", None),
            ("one.jpg", Some("Portugal"))
        ]
    );
    assert_eq!(found[0].kind, Kind::Photo);
    assert_eq!(found[0].id, format!("pi-{A}"));
    assert_eq!(found[0].art, Some(format!("ps-{A}")));
    assert_eq!(found[0].length, Duration::ZERO);
    assert_eq!(
        (found[1].kind, &*found[1].id),
        (Kind::Video, &*format!("pv-{B}"))
    );
    assert_eq!(found[1].art, Some(format!("ps-{B}")));
    assert_eq!(found[1].length, Duration::from_millis(72_500));
    let asked = host.asked();
    assert_eq!(asked.len(), 3);
    assert!(asked[1].contains("\"direction\":\"asc\"") && asked[1].contains("archive"));
    assert!(!asked[1].contains("cursor") && asked[2].contains("\"cursor\":\"more\""));
    assert!(asked[2].contains(&format!("\"albumIds\":{{\"any\":[\"{A}\"]}}")));
    // Somebody has deleted it.
    assert_eq!(photos.list(&format!("pa-{B}")), Err(GONE));
}

#[test]
fn only_a_video_has_a_page_and_plays() {
    let host = Host::new(|path, _| match path {
        _ if path == format!("/assets/{A}") => (200, taken(A, "", "IMAGE")),
        _ if path == format!("/assets/{B}") => (200, taken(B, "", "VIDEO")),
        // No range, and no video either.
        _ if path.ends_with("/video/playback") => (200, json!({})),
        _ => usual(path),
    });
    let mut photos = host.signed_in();
    let wish = |id: String| Wish {
        video_only: false,
        id,
        from: Duration::ZERO,
        sound: None,
        drawn: None,
    };
    for id in [format!("pi-{A}"), format!("pa-{A}"), "pm".into()] {
        assert_eq!(photos.title(&id), Err(GONE));
        assert_eq!(photos.open(&wish(id)).err(), Some(GONE));
    }
    assert!(host.asked().is_empty());
    // Its name says video, and the server says photo.
    assert_eq!(photos.title(&format!("pv-{A}")), Err(GONE));
    assert_eq!(host.asked().len(), 1);
    assert_eq!(photos.title(&format!("pv-{B}")), Err(BAD));
    for why in [videos::TURNED, UNFIT] {
        assert!(why.chars().count() <= 80, "{why}");
    }
}

#[test]
fn a_month_is_the_one_of_the_place() {
    let host = Host::new(|path, _| match path {
        "/timeline/buckets?visibility=timeline" => (
            200,
            json!([{"timeBucket":"2024-06-01","count":2},{"timeBucket":"x","count":1}]),
        ),
        "/search/metadata" => (
            200,
            json!({"assets":{"items":[
                taken(A, "2024-05-31T23:59:00.000Z", "IMAGE"),
                taken(B, "2024-06-01T00:00:00.000Z", "IMAGE"),
                taken(A, "2024-07-01T00:00:00.000Z", "IMAGE"),
            ]}}),
        ),
        _ => usual(path),
    });
    let mut photos = host.signed_in();
    let months = photos.list("pm-months").unwrap();
    assert_eq!((months.len(), &*months[0].name), (1, "June 2024"));
    host.asked();
    let found = photos.list(&months[0].id).unwrap();
    assert_eq!(rows(&found), [("June 1, 2024, 0:00", None)]);
    let asked = host.asked().concat();
    assert!(
        asked.contains("2024-05-28T00") && asked.contains("2024-07-03T00"),
        "{asked}"
    );
    photos.list("pt-2024-01").unwrap();
    photos.list("pt-2023-12").unwrap();
    let asked = host.asked();
    assert!(asked[0].contains("2023-12-28T00") && asked[0].contains("2024-02-03T00"));
    assert!(asked[1].contains("2023-11-28T00") && asked[1].contains("2024-01-03T00"));
}

#[test]
fn this_day_is_the_one_of_the_tv_and_of_the_photo() {
    let host = Host::new(|path, _| match path {
        "/search/metadata" => (
            200,
            json!({"assets":{"items":[
                taken(A, "2019-02-28T08:00:00.000Z", "IMAGE"),
                taken(A, "2024-02-27T23:59:00.000Z", "IMAGE"),
                taken(A, "2024-02-28T00:00:00.000Z", "IMAGE"),
                taken(B, "2024-02-28T23:59:00.000Z", "VIDEO"),
                taken(A, "2024-02-29T00:00:00.000Z", "IMAGE"),
            ]}}),
        ),
        _ => usual(path),
    });
    let mut photos = host.signed_in();
    let has_day = |photos: &mut Immich| {
        let lists = photos.list("pm").unwrap();
        lists.iter().any(|list| list.id == "pm-day")
    };
    // The TV does not know the time yet.
    assert!(!has_day(&mut photos));
    assert_eq!(photos.list("pm-day"), Err(GONE));
    assert!(host.asked().is_empty());
    photos.set_day(Day::new(2026, 2, 28));
    assert!(has_day(&mut photos));
    let found = photos.list("pm-day").unwrap();
    // The last year first, and each day from its morning on.
    let names = [
        "February 28, 2024, 0:00",
        "February 28, 2024, 23:59",
        "February 28, 2019, 8:00",
    ];
    assert_eq!(rows(&found), names.map(|name| (name, None)));
    let years = |asked: &str| asked.matches("\"gte\"").count();
    let asked = host.asked().concat();
    assert_eq!(years(&asked), 30);
    assert!(asked.contains(
        r#"{"takenAt":{"gte":"2025-02-28T00:00:00.000+14:00","lte":"2025-02-28T23:59:59.999-12:00"}}"#
    ));
    assert!(!asked.contains("2026") && asked.contains("1996") && asked.contains("trashedAt"));
    // The server would refuse a day that a year does not have.
    photos.set_day(Day::new(2028, 2, 29));
    assert_eq!(photos.list("pm-day").unwrap().len(), 1);
    let asked = host.asked().concat();
    assert_eq!(years(&asked), 7);
    assert!(asked.contains("2024-02-29") && !asked.contains("2023"));
}

#[test]
fn a_search_works_without_the_machine_learning() {
    let answer = |is_smart: bool| {
        move |path: &str, wish: &Value| match path {
            "/albums" => (
                200,
                json!([{"id":A,"albumName":"Harbor"},{"id":B,"albumName":"Hills"}]),
            ),
            "/people?withHidden=false&size=500" => (
                200,
                json!({"people":[{"id":A,"name":"Harbert"},{"id":B,"name":""}]}),
            ),
            "/search/smart" if is_smart => {
                assert_eq!(wish["query"], "harb");
                let one = taken(A, "2024-06-01T09:05:00.000Z", "IMAGE");
                (200, json!({"assets":{"items":[one]}}))
            }
            _ => usual(path),
        }
    };
    let names = |is_smart| {
        let host = Host::new(answer(is_smart));
        let found = host.signed_in().search(" harb ").unwrap();
        found.into_iter().map(|item| item.name).collect::<Vec<_>>()
    };
    assert_eq!(names(false), ["Harbor", "Harbert"]);
    assert_eq!(names(true), ["Harbor", "Harbert", "June 1, 2024, 9:05"]);
}

#[test]
fn a_key_that_has_ended_is_said_and_forgotten() {
    // Somebody has ended it in the settings of Immich.
    let host = Host::new(|path, _| match path {
        "/server/version" | "/auth/login" => usual(path),
        _ => (401, json!({})),
    });
    let mut photos = host.signed_in();
    assert_eq!(photos.home(true), Err(PASSWORD));
    assert!(matches!(photos.account(), Account::SignedIn { .. }));
    assert_eq!(photos.sign_out(), Ok(()));
    assert_eq!(photos.account(), Account::Nobody);
}

#[test]
fn short_videos_exclude_stills_unknown_lengths_and_long_films() {
    let host = Host::new(|path, wish| match path {
        "/search/metadata" => {
            assert_eq!(wish["filter"]["type"]["in"], json!(["VIDEO"]));
            assert_eq!(wish["filter"]["visibility"]["eq"], "timeline");
            assert_eq!(wish["filter"]["trashedAt"], json!({"eq":null}));
            let clip = |id, kind, ms: u32| {
                let mut asset = taken(id, "2024-01-01T01:23:45.000Z", kind);
                asset["duration"] = ms.into();
                asset
            };
            let items = [
                clip(A, "IMAGE", 50),
                clip(B, "VIDEO", 60_000),
                clip(A, "VIDEO", 60_001),
                clip(A, "VIDEO", 0),
                taken(A, "2024-01-02T01:23:45.000Z", "VIDEO"),
            ];
            (200, json!({"assets":{"items":items}}))
        }
        _ => usual(path),
    });
    let mut photos = host.signed_in();
    let clips = photos.list("pm-short").unwrap();
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].id, format!("pv-{B}"));
    assert_eq!(photos.list("pm-videos").unwrap().len(), 4);
}

#[test]
fn phone_art_does_not_use_the_tv_picture_cache_or_keep_a_second_one() {
    let host = Host::new(|path, _| {
        if path.starts_with("/assets/") {
            // Not a JPEG. We only need to count file requests.
            (200, json!("sample"))
        } else {
            usual(path)
        }
    });
    let tv = host.signed_in();
    let mut phone = tv.reader(true);
    phone.isolate();
    let id = names::Name::Small(A).write().unwrap();
    let fetch = |source: &Immich| {
        assert!(source.pictures().unwrap().picture(&id).is_none());
        host.asked().len()
    };
    assert_eq!(fetch(&tv), 1);
    assert_eq!(fetch(&phone), 1);
    assert_eq!(fetch(&phone), 1);
    assert_eq!(fetch(&tv), 0);
}
