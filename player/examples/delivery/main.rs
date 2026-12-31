// SPDX-License-Identifier: GPL-2.0-or-later
//! Driver for lab/player.py, lab/navidrome.py and lab/immich.py. Only the lab's private namespace.
mod books;
mod immich;
mod listen;
mod music;
mod navidrome;
mod pictures;

use lumo_line::player::skip::{Part, Skip};
use lumo_player::jellyfin::Jellyfin;
use lumo_player::library::{Account, Data, Item, Library, Medium, Moment, Track, Wish};
use lumo_player::subtitles::Subtitles;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::Arc;
use std::time::Duration;

fn main() {
    assert_eq!(
        std::env::var("LUMO_TEST_LIBRARY").as_deref(),
        Ok("isolated")
    );
    assert_eq!(
        std::env::current_dir().unwrap(),
        std::path::Path::new("/work")
    );
    if std::env::var("LUMO_PLAYER_CHECK").as_deref() == Ok("navidrome") {
        return navidrome::check();
    }
    if std::env::var("LUMO_PLAYER_CHECK").as_deref() == Ok("immich") {
        return immich::check();
    }
    let mut library = Jellyfin::new("lumo-test".into(), Arc::new(rustls::RootCertStore::empty()));
    library.sign_in("127.0.0.1:8096").expect("initiate");
    let Account::Code { code, .. } = library.account().expect("code") else {
        panic!("code not ready")
    };
    // A pipe to the temporary second client. No log or argument holds the code.
    println!("{code}");
    io::stdout().flush().unwrap();
    let mut ready = String::new();
    io::stdin().read_line(&mut ready).unwrap();
    assert_eq!(ready.trim(), "ok");
    assert!(
        matches!(library.account().expect("login"),Account::SignedIn{user,..} if user=="Guest")
    );
    if std::env::var("LUMO_PLAYER_CHECK").as_deref() == Ok("uhd") {
        return uhd(&mut library);
    }
    if std::env::var("LUMO_PLAYER_CHECK").as_deref() == Ok("versions") {
        return versions(&mut library);
    }
    if std::env::var("LUMO_PLAYER_CHECK").as_deref() == Ok("vp9") {
        return vp9(&mut library);
    }
    if std::env::var("LUMO_PLAYER_CHECK").as_deref() == Ok("mp4") {
        return mp4(&mut library);
    }
    if std::env::var("LUMO_PLAYER_CHECK").as_deref() == Ok("conversion") {
        return conversion(&mut library, false);
    }
    if std::env::var("LUMO_PLAYER_CHECK").as_deref() == Ok("portrait") {
        return conversion(&mut library, true);
    }
    if std::env::var("LUMO_PLAYER_CHECK").as_deref() == Ok("library") {
        return households(&mut library);
    }
    if std::env::var("LUMO_PLAYER_CHECK").as_deref() == Ok("music") {
        return music::check(&mut library);
    }
    if std::env::var("LUMO_PLAYER_CHECK").as_deref() == Ok("books") {
        return books::check(&mut library);
    }
    if std::env::var("LUMO_PLAYER_CHECK").as_deref() == Ok("pictures") {
        return pictures::check(&mut library);
    }
    let home = library.home().expect("home");
    assert_eq!(home.folders.len(), 1);
    let list = library.list(&home.folders[0].id).expect("movies");
    assert_eq!(list.len(), 2);
    let first = library.search("Fog").expect("search").remove(0);
    let title = library.title(&first.id).expect("details");
    assert!(title.picture.is_original);
    let subtitle = title
        .tracks
        .iter()
        .find(|t| t.medium == Medium::Subtitles)
        .expect("subtitle");
    let text = library
        .subtitles(&first.id, subtitle.number)
        .expect("read caption");
    assert!(text.contains("Follow the coast."));
    let wish = Wish {
        video_only: false,
        id: first.id.clone(),
        from: Duration::ZERO,
        sound: None,
        drawn: None,
    };
    let Data::File {
        mut file,
        sound: None,
    } = library.open(&wish).expect("original file")
    else {
        panic!("wanted a direct file")
    };
    let mut header = [0; 4];
    file.read_exact(&mut header).unwrap();
    assert_eq!(header, [0x1a, 0x45, 0xdf, 0xa3]);
    file.seek(SeekFrom::End(-64)).unwrap();
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).unwrap();
    assert_eq!(tail.len(), 64);
    std::fs::write("tail", tail).unwrap();
    drop(file);
    let position = Duration::from_millis(4500);
    library
        .report(Moment::Begins, Duration::ZERO)
        .expect("start");
    library.report(Moment::Paused, position).expect("pause");
    library.report(Moment::Ends, position).expect("end");
    let title = library.title(&first.id).expect("progress");
    assert_eq!(title.item.position, position);
    assert!(
        library
            .home()
            .unwrap()
            .begun
            .iter()
            .any(|item| item.id == first.id && item.position == position)
    );
    let second = library.search("Rain").unwrap().remove(0);
    let wish = Wish {
        video_only: false,
        id: second.id,
        from: position,
        sound: None,
        drawn: None,
    };
    let Data::Stream {
        stream,
        zero,
        video_converted: false,
        pace: None,
    } = library.open(&wish).expect("MP4 in Matroska")
    else {
        panic!("wanted a stream")
    };
    assert_eq!(zero, Duration::ZERO);
    let mut out = std::fs::File::create("remux.mkv").unwrap();
    let bytes = io::copy(&mut stream.take(2_000_000), &mut out).unwrap();
    assert!((1024..2_000_000).contains(&bytes));
    library.sign_out().expect("sign out");
    assert!(matches!(library.account().unwrap(), Account::Nobody));
    assert!(library.home().is_err());
}

// Only in the private lab. Read the same messages as Base, without
// running a compositor, speaker or display. Keep timing separate from
// the second pass in which FFmpeg compares the resulting pictures.
fn uhd(library: &mut Jellyfin) {
    use lumo_line::cast::media::Kind;
    use lumo_player::feed::Feed;
    use std::time::Instant;
    let wish = Wish {
        video_only: false,
        id: library.search("Coast").unwrap().remove(0).id,
        from: Duration::ZERO,
        sound: None,
        drawn: None,
    };
    let mut film = io::BufWriter::new(std::fs::File::create("received.hevc").unwrap());
    let mut times = Vec::new();
    let start = Instant::now();
    let data = library.open(&wish).expect("direct 4K file");
    assert!(matches!(&data, Data::Mp4(_)));
    let mut feed = Feed::new(data, Duration::ZERO, 1).unwrap();
    assert!(feed.can_seek() && !feed.converted());
    let mut first = None;
    let mut end = None;
    let mut size = None;
    let mut delays = Vec::new();
    let mut last = start;
    let mut bytes = 0;
    while let Some(message) = feed.message().unwrap() {
        assert!(end.is_none());
        match message.kind {
            Kind::Start => {}
            Kind::VideoShape => {
                if message.first().is_some() {
                    assert_eq!(message.code(), Some(lumo_line::cast::video::Code::Hevc));
                } else {
                    size = message.shape();
                }
            }
            Kind::Picture => {
                assert_eq!(size, Some([3840, 2160]));
                let now = Instant::now();
                if first.is_none() {
                    first = Some(now - start);
                } else {
                    delays.push(now - last);
                }
                last = now;
                times.push(message.pts);
                film.write_all(&message.data).unwrap();
                bytes += message.data.len();
            }
            Kind::VideoEnd => end = Some(message.pts),
            kind => panic!("unexpected message {kind:?}"),
        }
    }
    film.flush().unwrap();
    let total = start.elapsed();
    assert_eq!(times.len(), 960);
    assert!(end.unwrap().abs_diff(40_000_000) <= 2);
    let mut pts = std::fs::File::create("present").unwrap();
    for time in times {
        writeln!(pts, "{time}").unwrap();
    }
    delays.sort();
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let peak = status.lines().find(|l| l.starts_with("VmPeak:")).unwrap();
    let report = format!(
        "Direct, 960 pictures, {bytes} bytes, first {:?}, elapsed {total:?}, p95 {:?}, max {:?}, end {:?} us, {peak}",
        first.unwrap(),
        delays[delays.len() * 95 / 100],
        delays.last().unwrap(),
        end.unwrap()
    );
    std::fs::write("measure", report).unwrap();
    library.sign_out().unwrap();
}

fn mp4(library: &mut Jellyfin) {
    use ring::digest::{SHA256, digest};
    let from = Duration::from_millis(4500);
    let id = library.search("Rain").unwrap().remove(0).id;
    let wish = Wish {
        video_only: false,
        id: id.clone(),
        from,
        sound: None,
        drawn: None,
    };
    let Data::Mp4(mut file) = library.open(&wish).expect("open MP4") else {
        panic!("expected a direct MP4")
    };
    library.report(Moment::Begins, from).unwrap();
    for position in [4500, 8300, 0] {
        file.seek(Duration::from_millis(position)).unwrap();
        let mut output = std::fs::File::create(format!("seek-{position}")).unwrap();
        while let Some(packet) = file.packet().unwrap() {
            write!(output, "{} ", packet.pts).unwrap();
            for byte in digest(&SHA256, packet.bytes()).as_ref() {
                write!(output, "{byte:02x}").unwrap();
            }
            writeln!(output).unwrap();
        }
    }
    drop(file);
    library.report(Moment::Paused, from).unwrap();
    library.report(Moment::Ends, from).unwrap();
    assert_eq!(library.title(&id).unwrap().item.position, from);

    let id = library.search("Clouds").unwrap().remove(0).id;
    let wish = Wish {
        video_only: false,
        id,
        from,
        sound: None,
        drawn: None,
    };
    let Data::Stream {
        stream,
        zero,
        video_converted: false,
        pace: None,
    } = library.open(&wish).expect("remux another MP4")
    else {
        panic!("a file with two media regions needs Matroska")
    };
    assert_eq!(zero, Duration::ZERO);
    let mut output = std::fs::File::create("remux.mkv").unwrap();
    let n = io::copy(&mut stream.take(2_000_000), &mut output).unwrap();
    assert!((1024..2_000_000).contains(&n));
    library.report(Moment::Begins, from).unwrap();
    library.report(Moment::Ends, from).unwrap();
    library.sign_out().unwrap();
}

fn vp9(library: &mut Jellyfin) {
    use lumo_line::cast::{media::Kind, sound, video::Code};
    use lumo_player::feed::Feed;
    for name in ["Shore", "Beach", "Tide", "Cove"] {
        let direct = matches!(name, "Shore" | "Beach");
        let convert = name == "Cove";
        let id = library.search(name).unwrap().remove(0).id;
        assert_eq!(library.title(&id).unwrap().picture.is_original, !convert);
        let wish = Wish {
            video_only: false,
            id,
            from: Duration::ZERO,
            sound: None,
            drawn: None,
        };
        let mut feed = Feed::open(library, &wish, 5).unwrap();
        assert_eq!(feed.converted(), convert);
        assert_eq!(feed.can_seek(), direct);
        library.report(Moment::Begins, Duration::ZERO).unwrap();
        for number in 5..=6 {
            let target = Duration::from_millis(2375);
            if number == 6 {
                if !direct {
                    break;
                }
                feed.seek(number, target).unwrap();
            }
            let mut out = std::fs::File::create(format!("{name}.{number}")).unwrap();
            let mut codec = None;
            let mut frames = 0;
            let mut audio = 0;
            let mut end = None;
            let mut first = None;
            while let Some(m) = feed.message().unwrap() {
                assert_eq!(m.number, number);
                match m.kind {
                    Kind::VideoShape if m.code().is_some() => codec = m.code(),
                    Kind::Picture => {
                        assert_eq!(codec, Some(if convert { Code::H264 } else { Code::Vp9 }));
                        first.get_or_insert(m.pts);
                        if !convert {
                            out.write_all(&m.pts.to_le_bytes()).unwrap();
                            out.write_all(&(m.data.len() as u32).to_le_bytes()).unwrap();
                        }
                        out.write_all(&m.data).unwrap();
                        frames += 1;
                    }
                    Kind::Frame => {
                        sound::Frame::read(&m.data).expect("complete sound frame");
                        audio += 1;
                    }
                    Kind::VideoEnd => end = Some(m.pts),
                    _ => {}
                }
            }
            assert!((3_950_000..4_050_000).contains(&end.unwrap()));
            if number == 5 {
                assert_eq!(frames, 96);
                if name == "Tide" {
                    assert!(audio > 0);
                } else {
                    assert_eq!(audio, 0);
                }
            } else {
                assert!((1..96).contains(&frames));
                assert!((1..=2_375_000).contains(&first.unwrap()));
            }
            eprintln!("{name} pass {number} sent {frames} pictures and {audio} sound frames.");
        }
        library
            .report(Moment::Ends, Duration::from_secs(4))
            .unwrap();
    }
    library.sign_out().unwrap();
}

fn conversion(library: &mut Jellyfin, portrait: bool) {
    use lumo_line::cast::{h264, media::Kind, video::Code, video::hevc};
    use lumo_player::feed::Feed;
    let (avc, hevc) = (Code::H264, Code::Hevc);
    let cases = if portrait {
        vec![
            ("Turned", "turned.h264", 5, avc, false),
            ("Upright", "upright.hevc", 6, hevc, true),
        ]
    } else {
        vec![
            ("Dense", "converted.h264", 5, avc, true),
            ("Fog", "next.h264", 6, avc, false),
            ("Wide", "large.hevc", 7, hevc, true),
            ("Wide", "full.h264", 8, avc, true),
        ]
    };
    for (name, out, number, code, must_convert) in cases {
        let id = library.search(name).unwrap().remove(0).id;
        let wish = Wish {
            video_only: false,
            id: id.clone(),
            from: Duration::ZERO,
            sound: None,
            drawn: None,
        };
        // The film on its side comes as the file itself, because the TV turns it. The ones that
        // are too large come with new pictures. What is wrong with "Dense" shows only in the file.
        assert_eq!(
            library.title(&id).unwrap().picture.is_original,
            !must_convert || name == "Dense"
        );
        if out == "full.h264" {
            // As if the server had been too slow for the one before.
            let Data::Stream { pace: Some(p), .. } = library.convert(&wish).unwrap() else {
                panic!("expected a picture in 4K")
            };
            p.give_up();
        }
        let mut feed = Feed::open(library, &wish, number).expect("open with conversion");
        assert_eq!(feed.converted(), must_convert);
        assert_eq!(feed.can_seek(), !must_convert);
        let mut output = std::fs::File::create(out).unwrap();
        let mut orientation = None;
        let mut headers = 0;
        let mut frames = 0;
        let mut finished = None;
        while let Some(message) = feed.message().expect("read pictures") {
            assert_eq!(message.number, number);
            match message.kind {
                Kind::Start => library.report(Moment::Begins, Duration::ZERO).unwrap(),
                Kind::VideoShape => {
                    if let Some(first) = message.first() {
                        assert_eq!((first, message.code()), (number, Some(code)));
                    } else if let Some(video) = message.turned() {
                        assert!(orientation.replace(video).is_none());
                    }
                }
                Kind::Picture => {
                    if code == Code::Hevc {
                        headers += hevc::headers(&message.data).flatten().count();
                    }
                    for set in h264::headers(&message.data).filter(|_| code == Code::H264) {
                        let info = set.unwrap();
                        assert!(info.fits());
                        headers += 1;
                        if headers == 1 {
                            eprintln!(
                                "{name} delivered {:?}, {} references, converted {must_convert}",
                                info.coded, info.references
                            );
                        }
                    }
                    output.write_all(&message.data).unwrap();
                    frames += 1;
                }
                Kind::VideoEnd => finished = Some(Duration::from_micros(message.pts as u64)),
                other => panic!("Unexpected {other:?}"),
            }
        }
        let rotated = (number, avc, 270);
        assert_eq!(orientation, (name == "Turned").then_some(rotated));
        assert!(headers > 0 && frames > 0);
        library.report(Moment::Ends, finished.unwrap()).unwrap();
    }
    library.sign_out().unwrap();
}

/// A new client lands on a search result without going through Continue Watching.
fn versions(library: &mut Jellyfin) {
    use lumo_line::cast::media::Kind;
    use lumo_player::feed::Feed;

    let result = library.search("Channel").unwrap().remove(0);
    assert!(result.position.is_zero());
    let title = library.title(&result.id).unwrap();
    let at = Duration::from_millis(4500);
    assert_eq!((title.item.position, title.picture.width), (at, 320));
    let wish = Wish {
        video_only: false,
        id: result.id.clone(),
        from: title.item.position,
        sound: None,
        drawn: None,
    };
    let mut feed = Feed::open(library, &wish, 1).unwrap();
    assert!(feed.can_seek() && !feed.converted());
    let text = title
        .tracks
        .iter()
        .find(|t| t.medium == Medium::Subtitles)
        .unwrap();
    let cues = Subtitles::read(&library.subtitles(&result.id, text.number).unwrap());
    assert_eq!(cues.at(at).0, ["Small boat."]);
    let mut first = None;
    let mut start = None;
    while let Some(message) = feed.message().unwrap() {
        match message.kind {
            Kind::Start => start = Some(message.pts),
            Kind::Picture => {
                first = Some(message.pts);
                break;
            }
            _ => {}
        }
    }
    assert_eq!((start, first), (Some(4_500_000), Some(4_000_000)));
    library.report(Moment::Begins, at).unwrap();
    library.report(Moment::Ends, at).unwrap();
    library.mark(&result.id, true).unwrap();
    assert!(library.home().unwrap().begun.is_empty());
    assert!(library.title(&result.id).unwrap().item.is_seen);
    library.sign_out().unwrap();
}

/// The libraries of lab/player_library.py.
fn households(library: &mut Jellyfin) {
    let names = |items: &[Item]| items.iter().map(|i| i.name.clone()).collect::<Vec<_>>();
    let home = library.home().expect("home");
    // They all came at once, so their order says nothing. The three files of a show are one entry,
    // those of a film too, and the photos are not in it.
    let mut added = names(&home.added);
    added.sort();
    assert_eq!(
        added,
        [
            "Amber (2012)",
            "Beach",
            "Birch (2001)",
            "Fog",
            "Harbor",
            "Pool",
            "Rain",
            "Roses",
            "Sand",
            "Signs (1990)",
            "Some Band - Tide",
            "Z Boat"
        ]
    );
    let mut folders = home.folders;
    folders.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(
        names(&folders),
        [
            "Clips",
            "Collections",
            "Films",
            "Generated",
            "Home",
            "Mixed",
            "Music",
            "Playlists",
            "Shows"
        ]
    );
    let [
        clips,
        collections,
        films,
        _,
        home,
        mixed,
        _,
        playlists,
        shows,
    ] = &folders[..]
    else {
        unreachable!()
    };
    let mut inside = |id: &str| library.list(id).expect("folder");
    let home = inside(&home.id);
    assert_eq!(names(&home), ["Garden", "Trip"]);
    assert_eq!(names(&inside(&home[0].id)), ["Roses"]);
    let trip = inside(&home[1].id);
    assert_eq!(names(&trip), ["Z Boat"]);
    assert_eq!(names(&inside(&clips.id)), ["Some Band - Tide"]);
    let holiday = inside(&mixed.id);
    let holiday = inside(&holiday[0].id);
    assert_eq!(names(&holiday), ["Beach", "Pool", "Sand"]);
    // A library goes by the name, a collection by the year, and a playlist as somebody has made it.
    let films = inside(&films.id);
    assert_eq!(
        names(&films),
        ["Amber (2012)", "Birch (2001)", "Signs (1990)"]
    );
    let trees = inside(&collections.id);
    assert_eq!(names(&trees), ["Trees"]);
    let trees = inside(&trees[0].id);
    assert_eq!(names(&trees), ["Birch (2001)", "Amber (2012)"]);
    let evening = inside(&playlists.id);
    assert_eq!(names(&evening), ["Evening", "Songs"]);
    assert_eq!(
        names(&inside(&evening[0].id)),
        ["Pool", "Amber (2012)", "Birch (2001)"]
    );
    let harbor = inside(&shows.id);
    let seasons = inside(&harbor[0].id);
    assert_eq!(names(&seasons), ["Season 1", "Season 2"]);
    let mut episode = inside(&seasons[0].id).first().cloned();
    for (words, name) in [("Boat", "Z Boat"), ("Tide", "Some Band - Tide")] {
        assert_eq!(names(&library.search(words).expect("search")), [name]);
    }
    // The files of its episodes have the name of the show, and nobody looks for these.
    for (words, found) in [
        ("harbor", &["Harbor"][..]),
        ("s01", &["Harbor S01E01", "Harbor S01E02-E03"]),
        ("tree", &["Trees"]),
        ("evening", &["Evening"]),
        ("Season", &[]),
    ] {
        assert_eq!(names(&library.search(words).expect("search")), found);
    }
    let trees_again = library.search("tree").expect("search").remove(0).id;
    assert_eq!(
        names(&library.list(&trees_again).expect("films")),
        names(&trees)
    );
    let wish = |item: &Item| Wish {
        video_only: false,
        id: item.id.clone(),
        from: Duration::ZERO,
        sound: None,
        drawn: None,
    };
    // From the first episode on, each one leads to the next, also into another season.
    let mut seen = Vec::new();
    while let Some(item) = episode {
        seen.push((item.season, item.episode));
        episode = library.title(&item.id).expect("episode").next;
    }
    let numbers = [(1, 1), (1, 2), (2, 1)].map(|(s, e)| (Some(s), Some(e)));
    assert_eq!(seen, numbers);
    // One of these films is in two files. Each can be opened, and only the first knows the other.
    let parts = library.title(&trees[0].id).expect("first part").parts;
    assert_eq!(parts.len(), 1);
    let second = library.title(&parts[0].id).expect("second part");
    assert!(second.parts.is_empty() && second.item.length == Duration::from_secs(3));
    assert!(matches!(library.open(&wish(&parts[0])), Ok(Data::Mp4(_))));
    let whole = library.title(&trees[1].id).expect("details");
    assert!(whole.parts.is_empty());
    // Somebody stops in the middle and does not want to go on.
    library.open(&wish(&trees[1])).map(drop).expect("film");
    let middle = Duration::from_millis(1500);
    for (moment, at) in [(Moment::Begins, Duration::ZERO), (Moment::Ends, middle)] {
        library.report(moment, at).expect("report");
    }
    let state = |library: &mut Jellyfin| {
        let home = library.home().expect("home");
        let item = library.title(&trees[1].id).expect("details").item;
        let is_in = |list: &[Item]| list.iter().any(|one| one.id == item.id);
        // The server leaves out of the new ones what somebody has watched.
        assert_eq!(is_in(&home.added), !item.is_seen);
        (is_in(&home.begun), item.position, item.is_seen)
    };
    assert_eq!(state(library), (true, middle, false));
    for is_seen in [true, false] {
        library.mark(&trees[1].id, is_seen).expect("mark");
        assert_eq!(state(library), (false, Duration::ZERO, is_seen));
        // The second file of a film has a mark of its own.
        library.mark(&parts[0].id, is_seen).expect("mark of a part");
        let part = library.title(&parts[0].id).expect("second part").item;
        assert_eq!(part.is_seen, is_seen);
    }
    let title = library.title(&trip[0].id).expect("details");
    assert!(title.picture.is_original && title.item.length == Duration::from_secs(3));
    assert!(matches!(library.open(&wish(&trip[0])), Ok(Data::Mp4(_))));
    // An .mp4 and an .m4v file, and a .mov file, which begins with the mark of QuickTime. The
    // player leaves those to the server.
    let forms = holiday
        .iter()
        .map(|video| match library.open(&wish(video)) {
            Ok(Data::Mp4(_)) => "direct",
            Ok(Data::Stream {
                video_converted: false,
                ..
            }) => "copied",
            _ => "neither",
        });
    assert_eq!(forms.collect::<Vec<_>>(), ["direct", "direct", "copied"]);
    // The subtitles of a disc are on in this file. Nobody has chosen them.
    let signs = library.open(&wish(&films[2]));
    assert!(matches!(signs, Ok(Data::File { .. })));
    let title = library.title(&films[2].id).expect("details");
    let marks: Vec<_> = title
        .marks
        .iter()
        .map(|(at, name)| (at.as_secs(), name.as_deref()))
        .collect();
    let names = [(0, "Intro"), (5, "Chapter 2"), (10, "Caf\u{e9}")];
    assert_eq!(marks, names.map(|(at, name)| (at, Some(name))));
    // The server has none of its own without a plugin, so this is the chapter with that name.
    let intro = Skip {
        part: Part::Intro,
        from: Duration::ZERO,
        to: Duration::from_secs(5),
    };
    assert_eq!(title.skips, [intro]);
    let tracks = title.tracks;
    for (language, from) in [("eng", 0), ("eng", 2), ("deu", 0), ("ell", 0)] {
        let is_it = |t: &&Track| t.is_drawn && t.language.as_deref() == Some(language);
        let track = tracks.iter().find(is_it).expect(language);
        let wish = Wish {
            video_only: false,
            from: Duration::from_secs(from),
            drawn: Some(track.number),
            ..wish(&films[2])
        };
        drawn(library, &wish, &format!("{language}-{from}"));
    }
    let film = library.search("Fog").expect("search").remove(0);
    let title = library.title(&film.id).expect("details");
    for (language, lines) in [
        ("deu", vec!["Salt & Smoke"]),
        ("spa", vec!["Salt & Smoke"]),
        ("ita", vec!["Salt &", "Smoke"]),
        ("fra", vec!["Caf\u{fffd} & Bar"]),
    ] {
        let is_it =
            |t: &&Track| t.medium == Medium::Subtitles && t.language.as_deref() == Some(language);
        let track = title.tracks.iter().find(is_it).expect(language);
        let text = library.subtitles(&film.id, track.number).expect(language);
        let (shown, _) = Subtitles::read(&text).at(Duration::from_secs(2));
        assert_eq!(shown, lines, "{language}");
    }
}

/// Keep the pictures with their times, for a look at what is in them.
fn drawn(library: &mut Jellyfin, wish: &Wish, name: &str) {
    use lumo_line::cast::media::Kind;
    use lumo_player::feed::Feed;
    let mut feed = Feed::open(library, wish, 9).expect(name);
    assert!(feed.converted());
    let mut pictures = std::fs::File::create(format!("{name}.h264")).unwrap();
    let mut times = Vec::new();
    while let Some(message) = feed.message().expect("read pictures") {
        if message.kind == Kind::Picture {
            pictures.write_all(&message.data).unwrap();
            times.push(message.pts);
        }
    }
    // The decoder gives them back in the order in which they are shown.
    times.sort();
    let times: Vec<_> = times.iter().map(i64::to_string).collect();
    std::fs::write(format!("{name}.times"), times.join("\n")).unwrap();
}
