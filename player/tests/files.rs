// SPDX-License-Identifier: GPL-2.0-or-later
//! Generated files, independent packet boundaries and presentation
//! times. Run separately with make check-player-files.
use lumo_player::library::Data;
use lumo_player::matroska::Movie;
use ring::digest::{SHA256, digest};
use std::{fs, io::Cursor, path::Path, process::Command, time::Duration};

struct Film(std::path::PathBuf);
impl Drop for Film {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

type Record = (i64, bool, String);
fn reference(path: &Path) -> Vec<Record> {
    let result = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_packets",
            "-show_entries",
            "packet=pts_time,flags,data_hash",
            "-show_data_hash",
            "sha256",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(result.status.success());
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    data["packets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            let time = v["pts_time"].as_str().unwrap().parse::<f64>().unwrap();
            let key = v["flags"].as_str().unwrap().contains('K');
            let hash = v["data_hash"]
                .as_str()
                .unwrap()
                .strip_prefix("SHA256:")
                .unwrap();
            ((time * 1e9).round() as i64, key, hash.to_owned())
        })
        .collect()
}

fn packet_hash(bytes: &[u8]) -> String {
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .fold(String::new(), |mut out, byte| {
            use std::fmt::Write;
            write!(out, "{byte:02x}").unwrap();
            out
        })
}

fn read(movie: &mut Movie) -> Vec<Record> {
    let mut seen = Vec::new();
    while let Some(packet) = movie.packet().unwrap() {
        let hash = packet_hash(packet.bytes());
        seen.push((packet.pts, packet.key, hash));
        assert!(seen.len() <= 256);
    }
    seen
}

fn compare(expected: &[Record], seen: &[Record]) {
    assert_eq!(seen.len(), expected.len());
    for (n, (reference, got)) in expected.iter().zip(seen).enumerate() {
        assert_eq!(reference, got, "packet {n}");
    }
}

fn generate(name: &str, codec: &str) -> (Film, std::path::PathBuf) {
    make_file(name, codec, "video.mkv", &[])
}

fn make_file(
    name: &str,
    codec: &str,
    filename: &str,
    options: &[&str],
) -> (Film, std::path::PathBuf) {
    // Two tests can want the same name at the same time.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("player-{}-{next}-{name}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let room = Film(root);
    let source = room.0.join(filename);
    let mut command = Command::new("ffmpeg");
    command.args([
        "-v",
        "error",
        "-nostdin",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x180:rate=24:duration=10",
        "-an",
        "-c:v",
        codec,
        "-threads",
        "2",
        "-preset",
        "veryfast",
        "-g",
        "48",
        "-sc_threshold",
        "0",
    ]);
    if codec == "libx265" {
        command.args(["-x265-params", "log-level=error:pools=2:frame-threads=2"]);
    }
    assert!(
        command
            .args(options)
            .arg(&source)
            .status()
            .unwrap()
            .success()
    );
    (room, source)
}

fn mp4_file(name: &str, codec: &str, options: &[&str]) {
    use lumo_player::mp4;
    let (_room, source) = make_file(name, codec, "video.mp4", options);
    let expected = reference(&source);
    assert_eq!(expected.len(), 240);
    let file = fs::File::open(&source).unwrap();
    let length = file.metadata().unwrap().len();
    let mut movie = mp4::Movie::open(Box::new(file), length, None).unwrap();
    for ms in [None, Some(8300), Some(4500), Some(1999), Some(0)] {
        let mut first = 0;
        if let Some(ms) = ms {
            movie.seek(Duration::from_millis(ms)).unwrap();
            first = expected
                .iter()
                .rposition(|r| r.1 && r.0 <= ms as i64 * 1_000_000)
                .unwrap();
        }
        for (i, (pts, key, hash)) in expected.iter().enumerate().skip(first) {
            let packet = movie.packet().unwrap().unwrap();
            assert_eq!(*key, packet.key, "{name} key flag {i}");
            assert_eq!(hash, &packet_hash(packet.bytes()), "{name} bytes {i}");
            // ffprobe writes times to six decimal places.
            assert!(
                pts.abs_diff(packet.pts) <= 501,
                "{name} sample {i} {} vs {pts}",
                packet.pts
            );
        }
        assert!(movie.packet().unwrap().is_none());
        println!("{name} at {ms:?} ms matched all packets from {first}");
    }
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn mp4_avc_index_first() {
    mp4_file("mp4-avc", "libx264", &["-movflags", "+faststart"]);
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn mp4_hevc_index_last() {
    mp4_file("mp4-hevc", "libx265", &[]);
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn mp4_signed_offsets_at_ntsc_rate() {
    mp4_file(
        "mp4-signed",
        "libx264",
        &["-r", "24000/1001", "-movflags", "+negative_cts_offsets"],
    );
}

fn file_test(name: &str, codec: &str) {
    let (room, source) = generate(name, codec);
    let expected = reference(&source);
    assert_eq!(expected.len(), 240);
    let mut movie = Movie::open(Data::File {
        file: Box::new(fs::File::open(&source).unwrap()),
        sound: None,
    })
    .unwrap();
    compare(&expected, &read(&mut movie));
    for ms in [8300, 4500, 0] {
        movie.seek(Duration::from_millis(ms)).unwrap();
        let seen = read(&mut movie);
        let first = seen.first().unwrap();
        assert!(first.1);
        let start = expected.iter().position(|frame| frame == first).unwrap();
        let target = ms as i64 * 1_000_000;
        let preceding = expected.iter().rposition(|r| r.1 && r.0 <= target).unwrap();
        assert_eq!(start, preceding);
        compare(&expected[start..], &seen);
        println!(
            "{name} at {ms} ms started with packet {start} at {} ms",
            first.0 / 1_000_000
        );
    }
    let stream = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(&source)
        .args(["-an", "-c:v", "copy", "-f", "matroska", "pipe:1"])
        .output()
        .unwrap();
    assert!(stream.status.success());
    let running = room.0.join("stream.mkv");
    fs::write(&running, &stream.stdout).unwrap();
    let mut movie = Movie::open(Data::Stream {
        stream: Box::new(Cursor::new(stream.stdout)),
        video_converted: false,
        zero: Duration::ZERO,
        pace: None,
    })
    .unwrap();
    let expected = reference(&running);
    assert_eq!(expected.len(), 240);
    compare(&expected, &read(&mut movie));
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn avc_file_and_stream() {
    file_test("avc", "libx264");
}

#[test]
#[ignore = "requires ffmpeg and ffprobe"]
fn hevc_file_and_stream() {
    file_test("hevc", "libx265");
}

fn images(path: &Path) -> Vec<String> {
    let result = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-threads", "2", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-fps_mode",
            "passthrough",
            "-threads",
            "1",
            "-f",
            "framehash",
            "-hash",
            "sha256",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(result.status.success());
    String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .filter(|s| !s.starts_with('#'))
        .map(|s| s.rsplit_once(',').unwrap().1.trim().to_owned())
        .collect()
}

fn delivered(name: &str, codec: &str, code: lumo_line::cast::video::Code, mp4: bool) {
    use lumo_line::cast::media::Kind;
    use lumo_player::feed::Feed;
    use std::io::Write;
    let (room, source) = if mp4 {
        make_file(&format!("direct-{name}"), codec, "video.mp4", &[])
    } else {
        generate(name, codec)
    };
    let reference = images(&source);
    assert_eq!(reference.len(), 240);
    let file = fs::File::open(&source).unwrap();
    let data = if mp4 {
        let n = file.metadata().unwrap().len();
        Data::Mp4(Box::new(
            lumo_player::mp4::Movie::open(Box::new(file), n, None).unwrap(),
        ))
    } else {
        Data::File {
            file: Box::new(file),
            sound: None,
        }
    };
    let mut feed = Feed::new(data, Duration::ZERO, 17).unwrap();
    assert!(feed.can_seek() && !feed.converted());
    for (n, ms, key) in [(17, 0, 0), (18, 8300, 192), (19, 4500, 96)] {
        if n != 17 {
            feed.seek(n, Duration::from_millis(ms)).unwrap();
        }
        let begin = feed.message().unwrap().unwrap();
        assert_eq!(begin.kind, Kind::Start);
        assert_eq!(begin.number, n);
        assert_eq!(begin.pts, ms as i64 * 1000);
        let what = feed.message().unwrap().unwrap();
        assert_eq!(what.first(), Some(17));
        assert_eq!(what.code(), Some(code));
        let size = feed.message().unwrap().unwrap();
        if code == lumo_line::cast::video::Code::H264 {
            use lumo_line::player::FilmRate;
            assert_eq!(FilmRate::read(&size), Some((FilmRate::Cinema, [320, 180])));
        } else {
            assert_eq!(size.shape(), Some([320, 180]));
        }
        let path = room.0.join(format!("output-{n}.{name}"));
        let mut out = fs::File::create(&path).unwrap();
        let mut end = None;
        while let Some(message) = feed.message().unwrap() {
            assert_eq!(message.number, n);
            assert!(end.is_none());
            match message.kind {
                Kind::Picture => out.write_all(&message.data).unwrap(),
                Kind::VideoEnd => end = Some(message.pts),
                other => panic!("unexpected {other:?}"),
            }
        }
        drop(out);
        assert!(end.unwrap().abs_diff(10_000_000) < 1500);
        let decoded = images(&path);
        assert_eq!(decoded.len(), reference.len() - key);
        let diff = decoded
            .iter()
            .zip(&reference[key..])
            .position(|(x, y)| x != y);
        assert_eq!(diff, None, "first different picture in {name} at {ms} ms");
        println!(
            "{name} from {ms} ms, {} equal pictures, {} in the first four seconds, end {} us",
            decoded.len(),
            decoded.len().min(96),
            end.unwrap()
        );
    }
}

#[test]
#[ignore = "requires ffmpeg"]
fn a_server_stream_with_a_duration_is_still_allowed_to_change_speed() {
    use lumo_player::feed::Feed;
    let (_room, path) = generate("variable", "libx264");
    let stream = Box::new(fs::File::open(&path).unwrap());
    let mut feed = Feed::new(
        Data::Stream {
            stream,
            video_converted: true,
            zero: Duration::ZERO,
            pace: None,
        },
        Duration::ZERO,
        3,
    )
    .unwrap();
    for _ in 0..2 {
        feed.message().unwrap().unwrap();
    }
    assert!(feed.converted());
    let size = feed.message().unwrap().unwrap();
    assert_eq!(size.shape(), Some([320, 180]));
    assert!(lumo_line::player::FilmRate::read(&size).is_none());
}

/// A server that falls silent for longer than a film can wait.
struct Silent {
    file: fs::File,
    left: usize,
    pause: Duration,
}

impl std::io::Read for Silent {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 {
            std::thread::sleep(std::mem::take(&mut self.pause));
            return self.file.read(out);
        }
        let most = out.len().min(self.left);
        let n = self.file.read(&mut out[..most])?;
        self.left -= n;
        Ok(n)
    }
}

#[test]
#[ignore = "requires ffmpeg"]
fn only_a_late_picture_in_4k_gives_up() {
    use lumo_player::{feed::Feed, pace::Pace};
    let (_room, path) = generate("late", "libx265");
    let half = fs::metadata(&path).unwrap().len() as usize / 2;
    let read = |pace: Option<Pace>| {
        let stream = Box::new(Silent {
            file: fs::File::open(&path).unwrap(),
            left: half,
            pause: Duration::from_secs(12),
        });
        let data = Data::Stream {
            stream,
            video_converted: true,
            zero: Duration::ZERO,
            pace,
        };
        let mut feed = Feed::new(data, Duration::ZERO, 3).unwrap();
        let mut count = 0;
        while feed.message()?.is_some() {
            count += 1;
        }
        std::io::Result::Ok(count)
    };
    let pace = Pace::default();
    // The first half is five seconds, and nobody has used them up yet.
    assert!(read(Some(pace.clone())).is_err() && !pace.keeps_up());
    assert_eq!(read(None).unwrap(), 244);
}

#[test]
#[ignore = "requires ffmpeg"]
fn h264_as_sent_to_base() {
    delivered("h264", "libx264", lumo_line::cast::video::Code::H264, false);
}

#[test]
#[ignore = "requires ffmpeg"]
fn hevc_as_sent_to_base() {
    delivered("hevc", "libx265", lumo_line::cast::video::Code::Hevc, false);
}

#[test]
#[ignore = "requires ffmpeg"]
fn mp4_h264_as_sent_to_base() {
    delivered("h264", "libx264", lumo_line::cast::video::Code::H264, true);
}

#[test]
#[ignore = "requires ffmpeg"]
fn mp4_hevc_as_sent_to_base() {
    delivered("hevc", "libx265", lumo_line::cast::video::Code::Hevc, true);
}

// The peer supplies a synthetic display clock only. No player, screen
// or speakers on this computer are involved.
mod transport {
    use super::*;
    use lumo_line::{
        cast::media::{Kind, Link, Message},
        player::{News, Order, State},
        wait,
    };
    use lumo_player::{
        feed::Feed,
        library::Library,
        pages::{Selection, Start},
        playback::Event,
        sample::Sample,
        transport::Transport,
    };
    use std::{
        io::{Read, Seek},
        os::fd::AsFd,
        os::unix::net::UnixStream,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::{self, Receiver, Sender},
        },
        time::Instant,
    };

    fn begin(t: &mut Transport) -> (Link, u32) {
        begin_for(t, Duration::from_secs(10))
    }

    fn begin_for(t: &mut Transport, length: Duration) -> (Link, u32) {
        let (movie, base) = UnixStream::pair().unwrap();
        let mut s = Sample::default();
        let id = s.search("First Light").unwrap().remove(0).id;
        let mut title = s.title(&id).unwrap();
        title.item.length = length;
        let start = Start {
            video_only: false,
            title,
            from: Duration::ZERO,
            selected: Selection::default(),
        };
        t.start(movie, start, Instant::now()).unwrap();
        assert!(matches!(t.next_event(), Some(Event::Tell(News::Film(_)))));
        let Some(Event::Open { number, .. }) = t.next_event() else {
            panic!()
        };
        (Link::new(base).unwrap(), number)
    }

    fn feed(source: &Path, n: u32) -> Feed {
        let data = Data::File {
            file: Box::new(fs::File::open(source).unwrap()),
            sound: None,
        };
        Feed::new(data, Duration::ZERO, n).unwrap()
    }

    fn say(peer: &mut Link, number: u32, kind: Kind, pts: i64) {
        assert!(peer.send(&Message::new(number, kind, pts)).unwrap());
    }

    fn turn(t: &mut Transport, peer: &Link, end: Instant) {
        assert!(Instant::now() < end, "media reply timed out");
        let files: Vec<_> = t.files().chain([peer.as_fd()]).collect();
        wait(&files, Duration::from_millis(2)).unwrap();
        t.run(Instant::now());
    }

    // Exercise the real finish decision as well as the timestamps.
    // Advance on delivered sound after the final compressed picture.
    pub(super) fn finish_tail(feed: Feed) {
        let mut t = Transport::new().unwrap();
        let (mut peer, n) = begin_for(&mut t, Duration::from_secs(14));
        assert_eq!(n, 1);
        t.loaded(n, Ok(feed));
        let limit = Instant::now() + Duration::from_secs(5);
        let mut visible = false;
        let mut drained = false;
        while t.playing().is_some() {
            turn(&mut t, &peer, limit);
            if t.playing().is_none() {
                break;
            }
            while let Some(m) = peer.take().unwrap() {
                match m.kind {
                    Kind::VideoShape if m.code().is_some() => {
                        say(&mut peer, n, Kind::VideoTaken, 0)
                    }
                    Kind::Picture if !visible => {
                        say(&mut peer, n, Kind::VideoReady, 0);
                        visible = true;
                    }
                    Kind::Frame if visible => say(&mut peer, n, Kind::Clock, m.pts),
                    Kind::VideoEnd => {
                        say(&mut peer, n, Kind::Clock, m.pts);
                        say(&mut peer, n, Kind::VideoDrained, 0);
                        drained = true;
                    }
                    _ => {}
                }
            }
        }
        assert!(drained);
        assert!(
            std::iter::from_fn(|| t.next_event())
                .any(|e| matches!(e, Event::Over { finished: true, .. }))
        );
    }

    #[test]
    #[ignore = "generated silent file"]
    fn clocks_and_a_paused_seek_over_the_socket() {
        let (_room, source) = generate("socket", "libx264");
        let mut t = Transport::new().unwrap();
        for jump in [false, true] {
            let (mut peer, first) = begin(&mut t);
            t.loaded(first, Ok(feed(&source, first)));
            let end = Instant::now() + Duration::from_secs(5);
            let mut paused = false;
            let mut resumed = false;
            let mut stream = first;
            let mut pictures = 0;
            let mut starts = 0;
            let mut drained = false;
            while t.playing().is_some() {
                turn(&mut t, &peer, end);
                if t.playing().is_none() {
                    break;
                }
                if paused && !resumed && t.playing().unwrap().film().state == State::Paused {
                    assert_eq!(
                        t.playing().unwrap().film().position,
                        Duration::from_millis(4500)
                    );
                    t.order(Order::Play, Instant::now());
                    resumed = true;
                }
                while let Some(m) = peer.take().unwrap() {
                    if m.number != stream {
                        continue;
                    }
                    match m.kind {
                        Kind::Start => {
                            starts += 1;
                            assert_eq!(m.pts, if stream == first { 0 } else { 4_500_000 });
                        }
                        Kind::VideoShape if m.code().is_some() => {
                            assert_eq!(m.first(), Some(first));
                            say(&mut peer, stream, Kind::VideoTaken, 0);
                        }
                        Kind::Picture => {
                            pictures += 1;
                            if pictures == 1 {
                                say(&mut peer, stream, Kind::VideoReady, 0);
                            }
                            if paused && !resumed {
                                say(&mut peer, stream, Kind::Held, 4_500_000);
                            } else {
                                say(&mut peer, stream, Kind::Clock, m.pts);
                            }
                            if jump && stream == first && pictures == 24 {
                                t.order(Order::Pause, Instant::now());
                                t.order(Order::Seek(Duration::from_millis(4500)), Instant::now());
                                stream += 1;
                                pictures = 0;
                            }
                        }
                        Kind::Pause => paused = true,
                        Kind::VideoEnd => {
                            say(&mut peer, stream, Kind::Clock, m.pts);
                            say(&mut peer, stream, Kind::VideoDrained, 0);
                            drained = true;
                        }
                        Kind::VideoShape | Kind::Resume => {}
                        _ => panic!("unexpected {:?}", m.kind),
                    }
                }
            }
            let mut clean = false;
            while let Some(event) = t.next_event() {
                if let Event::Over { finished, .. } = event {
                    clean = finished;
                }
            }
            assert!(clean && drained);
            assert_eq!(pictures, if jump { 144 } else { 240 });
            assert_eq!(starts, if jump { 2 } else { 1 });
            assert_eq!(jump, resumed);
            eprintln!(
                "Silent socket, {starts} starts, {pictures} pictures on final stream, clean drain."
            );
        }
    }

    #[test]
    #[ignore = "generated AVC sequence change"]
    fn a_new_sequence_beyond_the_decoder_limit_converts_at_the_display_clock() {
        let (room, _) = make_file(
            "change",
            "libx264",
            "first.mp4",
            &["-bf", "0", "-t", "2", "-x264-params", "repeat-headers=1"],
        );
        let (_tall, second) = make_file(
            "tall",
            "libx264",
            "second.mp4",
            &[
                "-bf",
                "0",
                "-t",
                "2",
                "-x264-params",
                "repeat-headers=1",
                "-vf",
                "scale=720:1280,setsar=1",
            ],
        );
        fs::copy(second, room.0.join("second.mp4")).unwrap();
        fs::write(room.0.join("list"), "file first.mp4\nfile second.mp4\n").unwrap();
        assert!(
            Command::new("ffmpeg")
                .current_dir(&room.0)
                .args([
                    "-v", "error", "-nostdin", "-f", "concat", "-i", "list", "-c:v", "copy",
                    "film.mkv"
                ])
                .status()
                .unwrap()
                .success()
        );
        let mut t = Transport::new().unwrap();
        let (mut peer, first) = begin_for(&mut t, Duration::from_secs(4));
        t.loaded(first, Ok(feed(&room.0.join("film.mkv"), first)));
        let end = Instant::now() + Duration::from_secs(5);
        let mut pictures = 0;
        loop {
            turn(&mut t, &peer, end);
            while let Some(event) = t.next_event() {
                match event {
                    Event::Open {
                        number,
                        wish,
                        convert,
                    } => {
                        assert!(convert);
                        assert_eq!(number, first + 1);
                        assert_eq!(wish.from, Duration::from_secs(1));
                        assert!(pictures >= 24);
                        t.order(Order::Stop, Instant::now());
                        return;
                    }
                    Event::Over { .. } => panic!("the sequence change ended the film"),
                    _ => {}
                }
            }
            while let Some(m) = peer.take().unwrap() {
                if m.kind == Kind::Picture {
                    assert!(m.pts < 2_000_000, "oversized picture reached Base");
                    pictures += 1;
                    if pictures == 1 {
                        say(&mut peer, first, Kind::VideoReady, 0);
                    }
                    // Let the reader reach the new header at two seconds
                    // while the display remains at one second.
                    if pictures == 24 {
                        say(&mut peer, first, Kind::Clock, 1_000_000);
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "generated silent file without Matroska cues"]
    fn a_long_jump_without_an_index_asks_the_server_once_and_stays_paused() {
        let (_room, source) = make_file(
            "no-cues",
            "libx264",
            "live.mkv",
            &["-vf", "tpad=stop_mode=clone:stop_duration=20", "-live", "1"],
        );
        let mut t = Transport::new().unwrap();
        let (mut peer, first) = begin_for(&mut t, Duration::from_secs(30));
        t.loaded(first, Ok(feed(&source, first)));
        let id = t.playing().unwrap().id().to_string();
        t.order(Order::Pause, Instant::now());
        let end = Instant::now() + Duration::from_secs(4);
        for target in [5, 20] {
            let to = Duration::from_secs(target);
            t.order(Order::Seek(to), Instant::now());
            let jump = t.playing().unwrap().number();
            let mut stream = jump;
            let mut paused = false;
            let mut picture = false;
            loop {
                turn(&mut t, &peer, end);
                while let Some(event) = t.next_event() {
                    match event {
                        Event::Open {
                            number,
                            wish,
                            convert,
                        } => {
                            assert_eq!(target, 20);
                            assert_eq!(stream, jump, "more than one server request");
                            assert_eq!(number, jump + 1);
                            assert!(convert);
                            assert_eq!(wish.id, id);
                            assert_eq!(wish.from, to);
                            stream = number;
                            // Synthetic converted delivery starts at this
                            // offset. Its own clock starts again at zero.
                            let data = Data::Stream {
                                stream: Box::new(fs::File::open(&source).unwrap()),
                                video_converted: true,
                                zero: to,
                                pace: None,
                            };
                            t.loaded(number, Ok(Feed::new(data, to, number).unwrap()));
                        }
                        Event::Over { .. } => panic!("jump to {target} ended the film"),
                        _ => {}
                    }
                }
                if t.playing().unwrap().film().state == State::Paused {
                    break;
                }
                while let Some(m) = peer.take().unwrap() {
                    if m.number != stream {
                        continue;
                    }
                    match m.kind {
                        Kind::Start => assert_eq!(m.pts, to.as_micros() as i64),
                        Kind::Pause => paused = true,
                        Kind::VideoShape if m.code().is_some() => {
                            let movie = if target == 5 { first } else { stream };
                            assert_eq!(m.first(), Some(movie));
                            say(&mut peer, stream, Kind::VideoTaken, 0);
                        }
                        Kind::Picture if !picture => {
                            picture = true;
                            assert!(paused);
                            say(&mut peer, stream, Kind::VideoReady, 0);
                            say(&mut peer, stream, Kind::Held, to.as_micros() as i64);
                        }
                        _ => {}
                    }
                }
            }
            assert!(picture);
            assert_eq!(stream != jump, target == 20);
            let status = t.playing().unwrap().film();
            assert_eq!(status.position, to);
            assert_eq!(status.taken, if target == 5 { 2 } else { 3 });
        }
        t.order(Order::Stop, Instant::now());
        assert!(t.playing().is_none());
    }

    struct Gate {
        file: fs::File,
        hold: Arc<AtomicBool>,
        blocked: Sender<()>,
        release: Receiver<()>,
    }
    impl Read for Gate {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.hold.swap(false, Ordering::AcqRel) {
                let _ = self.blocked.send(());
                let _ = self.release.recv_timeout(Duration::from_secs(5));
            }
            self.file.read(buf)
        }
    }
    impl Seek for Gate {
        fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
            self.file.seek(pos)
        }
    }

    fn blocked_read(source: &Path) -> (Transport, Link, u32, Sender<()>) {
        let mut t = Transport::new().unwrap();
        let (mut peer, n) = begin(&mut t);
        let (unlock, release) = mpsc::channel();
        let (blocked, busy) = mpsc::channel();
        let hold = Arc::new(AtomicBool::new(false));
        let reader = Gate {
            file: fs::File::open(source).unwrap(),
            hold: hold.clone(),
            blocked,
            release,
        };
        let f = Feed::new(
            Data::File {
                file: Box::new(reader),
                sound: None,
            },
            Duration::ZERO,
            n,
        )
        .unwrap();
        hold.store(true, Ordering::Release);
        t.loaded(n, Ok(f));
        let end = Instant::now() + Duration::from_secs(3);
        while busy.try_recv().is_err() {
            turn(&mut t, &peer, end);
            while let Some(m) = peer.take().unwrap() {
                if m.kind == Kind::Picture {
                    say(&mut peer, n, Kind::VideoReady, 0);
                    say(&mut peer, n, Kind::Clock, m.pts);
                }
            }
        }
        (t, peer, n, unlock)
    }

    #[test]
    #[ignore = "generated silent file"]
    fn held_skips_while_blocked_reach_only_the_last_position() {
        let (_room, source) = generate("held-skips", "libx264");
        let (mut t, mut peer, first, unlock) = blocked_read(&source);
        let now = Instant::now();
        for step in 1..=45 {
            t.order(Order::Seek(Duration::from_millis(100 * step)), now);
            assert!(t.playing().is_some(), "movie ended on jump {step}");
        }
        let last = first + 45;
        let mut started = false;
        assert_eq!(t.playing().unwrap().number(), last);
        unlock.send(()).unwrap();
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            turn(&mut t, &peer, end);
            assert!(t.playing().is_some());
            while let Some(m) = peer.take().unwrap() {
                if m.number == first {
                    continue;
                }
                assert_eq!(m.number, last);
                if m.kind == Kind::Start {
                    assert!(!started);
                    started = true;
                    assert_eq!(m.pts, 4_500_000);
                } else if m.kind == Kind::VideoShape && m.code().is_some() {
                    assert_eq!(m.first(), Some(first));
                    say(&mut peer, last, Kind::VideoTaken, 0);
                } else if m.kind == Kind::Picture {
                    assert!(started);
                    t.order(Order::Stop, Instant::now());
                    assert!(t.playing().is_none());
                    return;
                }
            }
        }
    }

    #[test]
    #[ignore = "generated silent file"]
    fn stop_while_a_read_is_stuck_then_disconnect_and_open_again() {
        let (_room, source) = generate("stuck", "libx264");
        let (mut t, _peer, n, unlock) = blocked_read(&source);
        let end = Instant::now() + Duration::from_secs(3);
        let now = Instant::now();
        t.order(Order::Stop, now);
        assert!(t.playing().is_none());
        assert!(now.elapsed() < Duration::from_millis(150));
        while t.next_event().is_some() {}
        unlock.send(()).unwrap();
        let (base, number) = begin(&mut t);
        assert!(number > n);
        drop(base);
        t.run(Instant::now());
        assert!(matches!(
            t.next_event(),
            Some(Event::Tell(News::Nothing(Some(_))))
        ));
        assert!(matches!(
            t.next_event(),
            Some(Event::Over {
                finished: false,
                ..
            })
        ));
        let (mut peer, last) = begin(&mut t);
        t.loaded(number, Err("stale"));
        t.loaded(last, Ok(feed(&source, last)));
        loop {
            turn(&mut t, &peer, end);
            if let Some(m) = peer.take().unwrap() {
                assert_eq!((m.number, m.kind), (last, Kind::Start));
                break;
            }
        }
        t.leave(Instant::now());
        assert!(t.playing().is_none());
    }
}

/// The next display time is part of the sample table. The previous
/// gap is a poor guess for a still held at the end of the file.
#[test]
#[ignore = "requires ffmpeg"]
fn mp4_held_last_picture_plays_through_a_seek_into_the_hold() {
    // The long last sample is presented just before the final B-frame
    // group ends in the reordered case. Its end still comes last.
    held_last_picture("0", 11_958_333);
    held_last_picture("3", 11_916_666);
}

fn held_last_picture(b_frames: &str, expected_end: i64) {
    use lumo_line::cast::media::Kind;
    use lumo_player::feed::Feed;
    use lumo_player::mp4;

    let (_room, source) = make_file(
        "tail",
        "libx264",
        "tail.mp4",
        &[
            "-bf",
            b_frames,
            "-x264-params",
            "b-adapt=0",
            "-bsf:v",
            "setts=pts=PTS:dts=DTS:duration='if(eq(N,239),48,DURATION)'",
            "-video_track_timescale",
            "24000",
        ],
    );
    let file = fs::File::open(&source).unwrap();
    let size = file.metadata().unwrap().len();
    let movie = mp4::Movie::open(Box::new(file), size, None).unwrap();
    assert!(movie.tracks.video.duration.is_none());
    let mut feed = Feed::new(Data::Mp4(Box::new(movie)), Duration::ZERO, 1).unwrap();
    let mut original = Vec::new();
    for (number, from, expected) in [
        (1, 0, 240),
        (2, 11_000_000, 48),
        (3, 9_950_000, 48),
        (4, expected_end - 1, 48),
        (5, expected_end, 48),
    ] {
        if number != 1 {
            feed.seek(number, Duration::from_micros(from as u64))
                .unwrap();
        }
        let mut pictures = 0;
        let mut visible = Vec::new();
        let mut end = None;
        while let Some(m) = feed.message().unwrap() {
            assert_eq!(m.number, number);
            match m.kind {
                Kind::Picture => {
                    pictures += 1;
                    if m.pts >= from {
                        visible.push((m.pts, packet_hash(&m.data)));
                    }
                }
                Kind::VideoEnd => end = Some(m.pts),
                Kind::Start => assert_eq!(m.pts, from),
                _ => {}
            }
        }
        assert_eq!(pictures, expected);
        if number == 1 {
            original = visible;
            original.sort_unstable();
            assert_eq!(original.len(), 240);
            assert_eq!(original.last().unwrap().0, 9_958_333);
        } else if from < expected_end {
            let (pts, hash) = original.last().unwrap();
            assert_eq!(visible, [((*pts).max(from), hash.clone())]);
        } else {
            assert!(visible.is_empty());
        }
        assert_eq!(end, Some(expected_end));
    }
}

#[test]
#[ignore = "requires ffmpeg"]
fn mp4_audio_tail() {
    audio_tail("mp4");
}

#[test]
#[ignore = "requires ffmpeg"]
fn matroska_audio_tail() {
    audio_tail("mkv");
}

fn audio_tail(extension: &str) {
    use lumo_line::cast::media::Kind;
    use lumo_player::feed::Feed;
    let (room, video) = make_file(
        "sound-tail",
        "libx264",
        "source.mp4",
        &["-bf", "3", "-x264-params", "b-adapt=0"],
    );
    let file = room.0.join(format!("movie.{extension}"));
    let mut make = Command::new("ffmpeg");
    make.args(["-nostdin", "-v", "error", "-i"])
        .arg(video)
        .args([
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=stereo:d=14",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-threads",
            "1",
        ]);
    if extension == "mp4" {
        make.args(["-movflags", "+faststart"]);
    }
    assert!(make.arg(&file).status().unwrap().success());
    let open = || {
        let input = fs::File::open(&file).unwrap();
        let len = input.metadata().unwrap().len();
        let data = if extension == "mp4" {
            Data::Mp4(Box::new(
                lumo_player::mp4::Movie::open(Box::new(input), len, Some(1)).unwrap(),
            ))
        } else {
            Data::File {
                file: Box::new(input),
                sound: Some(1),
            }
        };
        Feed::new(data, Duration::ZERO, 1).unwrap()
    };
    let mut feed = open();
    let mut last = None;
    // A normal seek, the start of the audio tail, and Forward's final second.
    for (n, from) in [(1, 0), (2, 8_500_000), (3, 11_500_000), (4, 13_000_000)] {
        if n != 1 {
            feed.seek(n, Duration::from_micros(from as u64)).unwrap();
        }
        let mut visible = Vec::new();
        let mut sound = None;
        let mut end = None;
        let mut frames = 0;
        while let Some(m) = feed.message().unwrap() {
            match m.kind {
                Kind::Picture => {
                    assert!(end.is_none());
                    if m.pts >= from {
                        visible.push((m.pts, packet_hash(&m.data)));
                    }
                }
                Kind::Frame => {
                    if n >= 3 && m.pts > from + 1_000_000 {
                        assert!(end.is_some(), "the last picture must be free to drain");
                    }
                    frames += 1;
                }
                Kind::SoundEnd => sound = Some(m.pts),
                Kind::VideoEnd => end = Some(m.pts),
                Kind::Start => assert_eq!(m.pts, from),
                _ => {}
            }
        }
        assert!(frames >= 46);
        assert!(sound.unwrap().abs_diff(14_000_000) < 50_000);
        assert_eq!(end, sound, "movie clock must cover the delivered sound");
        visible.sort_unstable();
        if n == 1 {
            assert_eq!(visible.len(), 240);
            last = Some(visible.last().unwrap().1.clone());
        } else if n == 2 {
            assert!(visible.len() >= 35);
            assert_eq!(&visible.last().unwrap().1, last.as_ref().unwrap());
        } else {
            assert_eq!(visible, [(from, last.clone().unwrap())]);
        }
    }

    transport::finish_tail(open());

    // A real I/O failure still cannot turn a cutoff into a complete film.
    let mut broken = open();
    let len = file.metadata().unwrap().len();
    fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_len(len / 2)
        .unwrap();
    loop {
        match broken.message() {
            Ok(Some(m)) => assert_ne!(m.kind, Kind::VideoEnd),
            Ok(None) => panic!("accepted a truncated {extension}"),
            Err(_) => break,
        }
    }
}
