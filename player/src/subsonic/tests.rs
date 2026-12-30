// SPDX-License-Identifier: GPL-2.0-or-later
//! The music server's side in a few lines. The real one runs in `make check-player-navidrome`.
use super::names::Top;
use super::*;
use crate::logins::tests::Room;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::Mutex;

/// It answers each question by its name and its query, and remembers both.
struct Host {
    address: SocketAddr,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Host {
    fn new(answer: impl Fn(&str, &str) -> Value + Send + 'static) -> Self {
        Self::with_stream(answer, |_| None)
    }

    fn with_stream(
        answer: impl Fn(&str, &str) -> Value + Send + 'static,
        sound: impl Fn(&str) -> Option<Vec<u8>> + Send + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let all = asked.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut head = [0; 4096];
                let mut count = 0;
                while !head[..count].ends_with(b"\r\n\r\n") {
                    let n = stream.read(&mut head[count..]).unwrap();
                    assert!(n > 0);
                    count += n;
                }
                let head = String::from_utf8(head[..count].to_vec()).unwrap();
                assert!(!head.contains("Authorization"));
                let target = head.split(' ').nth(1).unwrap();
                let (call, query) = target.split_once('?').unwrap();
                let call = call.strip_prefix("/rest/").unwrap();
                let (_, fields) = query.split_once("&f=json").unwrap();
                all.lock().unwrap().push(format!("{call}{fields}"));
                if call == "stream"
                    && let Some(bytes) = sound(&head)
                {
                    stream.write_all(&bytes).unwrap();
                    continue;
                }
                let mut reply = answer(call, query);
                reply["type"] = "navidrome".into();
                if reply["status"].is_null() {
                    reply["status"] = "ok".into();
                }
                let body = json!({"subsonic-response":reply}).to_string();
                let length = body.len();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{body}"
                )
                .unwrap();
            }
        });
        Self { address, asked }
    }

    fn login(&self) -> Login {
        Login {
            address: self.address.to_string(),
            name: "Nora & Vale".into(),
            password: "lantern ü".into(),
        }
    }

    fn signed_in(&self) -> Subsonic {
        let mut music = Subsonic::new(roots());
        music.sign_in(&self.login()).unwrap();
        self.asked();
        music
    }

    /// Since the last time.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

fn roots() -> Arc<RootCertStore> {
    RootCertStore::empty().into()
}

fn failed(code: i64) -> Value {
    json!({"status":"failed","error":{"code":code,"message":"Its own words"}})
}

#[test]
fn the_login_stays_without_the_password() {
    let room = Room::new("music-login");
    let file = room.0.join("music.json");
    let open = || {
        let [_, place, _] = room.places();
        Subsonic::saved(place, roots())
    };
    // As the server checks it.
    let host = Host::new(|_, query| {
        let field = |name: &str| {
            let mut all = query.split('&').filter_map(|field| field.split_once('='));
            all.find(|(key, _)| *key == name).unwrap().1.to_owned()
        };
        assert_eq!(field("u"), "Nora%20%26%20Vale");
        let is_right = md5::md5(&("lantern ü".to_owned() + &field("s"))) == field("t");
        if is_right { json!({}) } else { failed(40) }
    });
    let mut music = open();
    let mut login = host.login();
    login.password.push(' ');
    assert_eq!(music.sign_in(&login), Err(WRONG));
    assert!(!file.exists());
    music.sign_in(&host.login()).unwrap();
    let account = music.account();
    let expected = Account::SignedIn {
        server: "Navidrome".into(),
        user: "Nora & Vale".into(),
    };
    assert_eq!(account, expected);
    assert!(music.sign_in(&host.login()).is_err());
    drop(music);

    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(!saved.contains("lantern"));
    let mut music = open();
    assert_eq!(music.account(), account);
    assert_eq!(music.home(true).unwrap().folders.len(), Top::ALL.len());
    drop(music);
    // Another version of Player can have written something else. Films go on without it.
    for other in ["{}", "nothing", &saved.replace("http://", "http:/")] {
        std::fs::write(&file, other).unwrap();
        assert_eq!(open().account(), Account::Nobody, "{other}");
    }
    std::fs::write(&file, &saved).unwrap();
    let mut music = open();
    music.sign_out().unwrap();
    assert_eq!(music.account(), Account::Nobody);
    assert!(!file.exists());
}

#[test]
fn entries_keep_what_a_page_needs_and_leave_out_what_has_no_name() {
    let host = Host::new(|call, _| match call {
        "getAlbum" => json!({"album":{"id":"Al1","name":"The Tides","song":[
            {"id":"S1","title":" Low\n","artist":"One","displayArtist":"One & Two","album":"The Tides",
             "coverArt":"dc-Al1:1","duration":61,"year":2023,"samplingRate":96000,"genres":[{"name":"x"}]},
            {"id":"S2","title":"\u{200b}","duration":5},
            {"id":"S3","title":"A film","isVideo":true},
            {"id":"","title":"No id"},
            {"id":"S4","title":"High","artist":"One","duration":-1,"year":0},
        ]}}),
        "getArtist" => json!({"artist":{"id":"Ar1","name":"One","album":[
            {"id":"Al2","name":"Later","year":2024},{"id":"Al1","name":"First","artistId":"Ar1"}]}}),
        "getPlaylist" | "ping" => json!({}),
        _ => failed(70),
    });
    let mut music = host.signed_in();
    let songs = music.list("sb--al1").unwrap();
    assert_eq!(host.asked(), ["getAlbum&id=Al1"]);
    let [low, high] = &songs[..] else {
        panic!("{songs:?}")
    };
    assert_eq!((&*low.id, &*low.name), ("st--s1", "Low"));
    assert_eq!(low.artist.as_deref(), Some("One & Two"));
    assert_eq!(
        (low.length, low.year),
        (Duration::from_secs(61), Some(2023))
    );
    assert_eq!(low.art.as_deref(), Some("sc-dc-2d-al1-3a1"));
    assert_eq!((high.length, high.year), (Duration::ZERO, None));

    let albums = music.list("sa--ar1").unwrap();
    let names: Vec<_> = albums.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, ["First", "Later", "Songs"]);
    // The second album belongs to somebody else, and nothing says that this artist plays in it.
    let all = music.list(&albums[2].id).unwrap();
    assert_eq!(all, songs);
    assert_eq!(music.list("sp-1"), Err(BAD));
    assert_eq!(music.list("sm-recent"), Err(GONE));
    assert_eq!(music.list("st--s1"), Err(GONE));
}

#[test]
fn a_long_list_comes_in_steps_and_ends_with_a_server_that_repeats_itself() {
    let album = |number: usize| json!({"id":number.to_string(),"name":format!("Album {number}")});
    let host = Host::new(move |_, query| {
        let (_, from) = query.split_once("offset=").unwrap_or(("", "0"));
        let from: usize = from.parse().unwrap();
        let list: Vec<_> = (from..1200).take(500).map(album).collect();
        json!({"albumList2":{"album":list}})
    });
    assert_eq!(host.signed_in().list("sm-albums").unwrap().len(), 1200);
    assert_eq!(host.asked().len(), 4); // One size probe, then three pages.
    let list: Vec<_> = (0..500).map(album).collect();
    let host = Host::new(move |_, _| json!({"albumList2":{"album":list}}));
    assert_eq!(host.signed_in().list("sm-albums").unwrap().len(), 500);
}

#[test]
fn a_song_begins_where_the_server_can() {
    for can_jump in [true, false] {
        let host = Host::new(move |call, _| match call {
            "getSong" => json!({"song":{"id":"S1","title":"Low","duration":10}}),
            "getOpenSubsonicExtensions" if can_jump => {
                json!({"openSubsonicExtensions":[{"name":"transcodeOffset","versions":[1]}]})
            }
            "getOpenSubsonicExtensions" => failed(0),
            _ => json!({}),
        });
        let mut music = host.signed_in();
        let mut song = |from: u64| {
            let song = music.song("st--s1", Duration::from_millis(from)).unwrap();
            let asked = host.asked();
            (song.from.as_millis(), asked.last().unwrap().clone())
        };
        let plain = "stream&id=S1&format=aac&maxBitRate=320".to_string();
        assert_eq!(song(0), (0, plain.clone()));
        if can_jump {
            assert_eq!(song(3900), (3000, plain.clone() + "&timeOffset=3"));
            // There would be nothing left at the very end.
            assert_eq!(song(9990), (8000, plain + "&timeOffset=8"));
        } else {
            assert_eq!(song(3900), (0, plain));
        }
    }
}

#[test]
fn a_song_counts_after_half_of_it_also_while_the_next_one_is_open() {
    let host = Host::new(|call, query| match call {
        "getSong" => {
            let seconds = if query.contains("id=S1") { 100 } else { 3600 };
            json!({"song":{"id":"S","title":"Low","duration":seconds}})
        }
        _ => json!({}),
    });
    let mut music = host.signed_in();
    let seconds = Duration::from_secs;
    let mut play = |name: &str, heard: u64| {
        music.song(name, Duration::ZERO).unwrap();
        music.report(Moment::Begins, Duration::ZERO).unwrap();
        // The next one is ready by now.
        music.song("st-9", Duration::ZERO).unwrap();
        host.asked();
        music.report(Moment::Plays, seconds(heard)).unwrap();
        music.report(Moment::Ends, seconds(heard)).unwrap();
        host.asked()
    };
    assert_eq!(play("st--s1", 49), [""; 0]);
    assert_eq!(play("st--s1", 50), ["scrobble&id=S1&submission=true"]);
    assert_eq!(play("st--s2", 239), [""; 0]);
    assert_eq!(play("st--s2", 240), ["scrobble&id=S2&submission=true"]);
}

#[test]
fn a_refusal_is_a_sentence_and_ends_no_login() {
    for (code, why) in [(40, PASSWORD), (50, FORBIDDEN), (70, GONE), (0, BAD)] {
        let host = Host::new(move |call, _| match call {
            "ping" => json!({}),
            _ => failed(code),
        });
        let mut music = host.signed_in();
        assert_eq!(music.list("sm-artists"), Err(why));
        assert!(matches!(music.account(), Account::SignedIn { .. }));
        // The page has room for so much.
        assert!(why.chars().count() <= 80, "{why}");
    }
}

#[test]
fn music_letters_cover_every_offset_once_even_when_names_disagree_with_the_server_order() {
    use crate::library::Kind;
    let host = Host::new(|call, query| {
        if call == "ping" {
            return json!({});
        }
        assert_eq!(call, "getAlbumList2");
        let field = |name: &str| {
            query
                .split('&')
                .find_map(|f| f.strip_prefix(name))
                .unwrap()
                .parse::<usize>()
                .unwrap()
        };
        let from = field("offset=");
        let albums: Vec<_> = (from..7189)
            .take(field("size="))
            .map(|i| {
                let name = match i {
                    0..99 => "#",
                    99..5200 => "The Aardvark",
                    5200..5900 => "Boat",
                    5900..6700 => "Zoo",
                    _ => "山",
                };
                let shown = if i == 5550 { "Álbum" } else { name };
                json!({"id":i.to_string(), "name":shown})
            })
            .collect();
        json!({"albumList2":{"album":albums}})
    });
    let mut music = host.signed_in();
    let groups = music.list("sm-albums").unwrap();
    assert_eq!(host.asked().len(), 1);
    assert_eq!(groups.len(), 28);
    let mut ids = Vec::new();
    for group in groups {
        assert_eq!(group.kind, Kind::Folder);
        let page = music.list(&group.id).unwrap();
        if group.name == "A" {
            assert_eq!(page.len(), 3);
        }
        for row in page {
            if row.kind == Kind::Folder {
                assert!(is_own(&row.id));
                ids.extend(music.list(&row.id).unwrap().into_iter().map(|i| i.id))
            } else {
                ids.push(row.id)
            }
        }
    }
    assert_eq!(
        ids,
        (0..7189).map(|n| format!("sb-{n}")).collect::<Vec<_>>()
    );
    host.asked();
    music.list("sm-albums").unwrap();
    assert!(host.asked().is_empty());
    for name in [
        "sm-albums-in-b-part-2",
        "sm-albums-in-aa",
        "sm-songs-in-a",
        "sm-artists-in-b-part-00",
    ] {
        assert!(music.list(name).is_err(), "{name}");
    }
}

#[test]
fn the_artist_index_supplies_the_letters_and_random_songs_replace_a_truncated_list() {
    let host = Host::new(|call, query| match call {
        "ping" => json!({}),
        "search3" => {
            assert!(query.ends_with("songCount=1&songOffset=2048"));
            json!({"searchResult3":{"song":[{"id":"song","title":"One"}]}})
        }
        "getRandomSongs" => {
            assert!(query.ends_with("size=56"));
            json!({"randomSongs":{"song":[{"id":"song","title":"Two"}]}})
        }
        "getArtists" => {
            let entries = |start: usize| {
                (start..start + 1750)
                    .map(|i| json!({"id":i.to_string(),"name":"Name"}))
                    .collect::<Vec<_>>()
            };
            json!({"artists":{"index":[
                {"name":"#","artist":entries(0)},
                {"name":"A","artist":entries(1750)},
                {"name":"X-Z","artist":entries(3500)}
            ]}})
        }
        _ => failed(70),
    });
    let mut music = host.signed_in();
    let home = music.home(true).unwrap();
    assert_eq!(home.folders.last().unwrap().name, "Random Songs");
    assert_eq!(music.list("sm-songs").unwrap()[0].name, "Two");
    host.asked();
    let index = music.list("sm-artists").unwrap();
    assert_eq!(
        index.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
        ["0 – 9 and Signs", "A", "X-Z"]
    );
    let artists = index
        .into_iter()
        .flat_map(|g| music.list(&g.id).unwrap())
        .map(|i| i.id)
        .collect::<Vec<_>>();
    assert_eq!(
        artists,
        (0..5250).map(|n| format!("sa-{n}")).collect::<Vec<_>>()
    );
    assert_eq!(host.asked(), ["getArtists"]);
}

#[test]
fn a_bad_range_never_turns_into_a_transcode_but_an_unsupported_format_can() {
    let host = Host::new(|call, query| match call {
        "getSong" => {
            let channels = if query.ends_with("&id=wide") { 6 } else { 2 };
            json!({"song":{"id":"id","title":"Two","suffix":"FLAC","channelCount":channels,"duration":12}})
        }
        // No Content-Range. This is a server error when Player asks for the original.
        _ => json!({}),
    });
    let mut music = host.signed_in();
    assert!(music.song("st-small", Duration::ZERO).is_err());
    assert_eq!(
        host.asked(),
        ["getSong&id=small", "stream&id=small&format=raw"]
    );
    assert!(music.song("st-wide", Duration::ZERO).is_ok());
    assert_eq!(
        host.asked(),
        [
            "getSong&id=wide",
            "stream&id=wide&format=aac&maxBitRate=320"
        ]
    );
}

/// The MP3 reader looks for a trailer 128 bytes before the end, then
/// returns to the header. Each range is valid on its own.
fn damaged_mp3(length: usize, tag: &'static str) -> Host {
    Host::with_stream(
        |call, _| match call {
            "getSong" => json!({"song":{"id":"one","title":"Low","suffix":"mp3","duration":12}}),
            _ => json!({}),
        },
        move |head| {
            let Some((_, range)) = head.split_once("Range: bytes=") else {
                let data = crate::feed::song::tests::sound(2);
                let mut reply =
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", data.len())
                        .into_bytes();
                reply.extend(data);
                return Some(reply);
            };
            let at: usize = range.split_once('-').unwrap().0.parse().unwrap();
            let (total, tag) = if at == 0 {
                (256, "first")
            } else {
                (length, tag)
            };
            let mut reply = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {at}-{}/{total}\r\nContent-Length: {}\r\nETag: \"{tag}\"\r\n\r\n",
                total - 1, total - at
            ).into_bytes();
            reply.resize(reply.len() + total - at, 0);
            Some(reply)
        },
    )
}

#[test]
fn a_damaged_original_header_can_use_the_servers_aac() {
    let host = damaged_mp3(256, "first");
    let mut song = host.signed_in().song("st-one", Duration::ZERO).unwrap();
    let mut data = Vec::new();
    song.stream.read_to_end(&mut data).unwrap();
    assert_eq!(data, crate::feed::song::tests::sound(2));
    let raw = "stream&id=one&format=raw";
    assert_eq!(
        host.asked(),
        [
            "getSong&id=one",
            raw,
            raw,
            raw,
            "stream&id=one&format=aac&maxBitRate=320"
        ]
    );
}

#[test]
fn a_changed_length_or_tag_while_opening_the_original_never_asks_for_aac() {
    for (length, tag) in [(257, "first"), (256, "second")] {
        let host = damaged_mp3(length, tag);
        assert!(host.signed_in().song("st-one", Duration::ZERO).is_err());
        let raw = "stream&id=one&format=raw";
        assert_eq!(host.asked(), ["getSong&id=one", raw, raw]);
    }
}

#[test]
fn a_refused_range_remains_a_server_refusal() {
    let host = Host::with_stream(
        |call, _| match call {
            "getSong" => json!({"song":{"id":"one","title":"Low","suffix":"mp3","duration":12}}),
            _ => json!({}),
        },
        |head| {
            if head.contains("Range: bytes=0-") {
                let mut reply = b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-255/256\r\nContent-Length: 256\r\n\r\n".to_vec();
                reply.resize(reply.len() + 256, 0);
                Some(reply)
            } else {
                Some(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".to_vec())
            }
        },
    );
    let result = host.signed_in().song("st-one", Duration::ZERO);
    assert_eq!(result.err(), Some(crate::failure::FORBIDDEN));
    let raw = "stream&id=one&format=raw";
    assert_eq!(host.asked(), ["getSong&id=one", raw, raw]);
}

#[test]
fn a_far_mp3_jump_asks_for_the_time_instead_of_scanning_the_original() {
    let host = Host::new(|call, _| match call {
        "getSong" => json!({"song":{"id":"one","title":"Low","suffix":"mp3","duration":3600}}),
        "getOpenSubsonicExtensions" => {
            json!({"openSubsonicExtensions":[{"name":"transcodeOffset","versions":[1]}]})
        }
        _ => json!({}),
    });
    let at = Duration::from_secs(3000);
    let song = host.signed_in().song("st-one", at).unwrap();
    assert_eq!(song.from, at);
    assert_eq!(
        host.asked(),
        [
            "getSong&id=one",
            "getOpenSubsonicExtensions",
            "stream&id=one&format=aac&maxBitRate=320&timeOffset=3000",
        ]
    );
}
