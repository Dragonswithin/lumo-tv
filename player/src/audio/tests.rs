// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::feed::song::Song as Reader;
use lumo_line::cast::media::Kind;
use std::{
    fs::{self, File},
    path::Path,
    process::Command,
};

struct Folder(std::path::PathBuf);
impl Folder {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!("music-{label}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn open(path: &Path, from: Duration) -> Result<Reader> {
    let kind = Music::kind(path.extension().unwrap().to_str().unwrap()).unwrap();
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    Reader::new(kind.open(file, len, from)?, from, 3)
}

#[test]
#[ignore = "generates mono and stereo Ogg Opus with FFmpeg"]
fn opus_clock_gain_and_trim() {
    let dir = Folder::new("opus");
    for (name, channels, gain) in [
        ("long.opus", "2", "-1536"),
        ("mono.ogg", "1", "0"),
        ("short.oga", "2", "0"),
    ] {
        let duration = if name == "short.oga" {
            "0.315"
        } else {
            "6.315"
        };
        let path = dir.0.join(name);
        run(ffmpeg()
            .args([
                "-f",
                "lavfi",
                "-i",
                "aevalsrc=0.23*sin(2*PI*(233*t+164*t*t))|0.19*sin(2*PI*(1103*t-70*t*t)):s=48000",
                "-t",
                duration,
                "-ac",
                channels,
                "-c:a",
                "libopus",
                "-b:a",
                "128k",
                "-bsf:a",
                &format!("opus_metadata=gain={gain}"),
                "-f",
                "ogg",
            ])
            .arg(&path));
        let mut reference = ffmpeg();
        reference.args(["-c:a", "libopus", "-i"]).arg(&path);
        if channels == "1" {
            reference.args(["-af", "pan=stereo|c0=c0|c1=c0"]);
        }
        let expected = run(reference.args(["-ar", "48000", "-ac", "2", "-f", "s16le", "-"]));
        assert_eq!(
            expected.len(),
            if name == "short.oga" { 315 } else { 6315 } * 48 * 4
        );
        for ms in [0, 175, 305, 1400, 5800, 6190, 6305] {
            if ms * 48 * 4 >= expected.len() {
                continue;
            }
            let file = File::open(&path).unwrap();
            let len = file.metadata().unwrap().len();
            let kind = Music::server(path.extension().unwrap().to_str().unwrap()).unwrap();
            let mut song = kind
                .open(file, len, Duration::from_millis(ms as u64))
                .unwrap();
            let mut got = Vec::new();
            song.stream.read_to_end(&mut got).unwrap();
            let want = &expected[ms * 48 * 4..];
            assert_eq!(got.len(), want.len(), "{name} seek to {ms}");
            let error = difference(&samples(want), &samples(&got), 0);
            eprintln!(
                "{name} seek {ms} ms, {} pairs, relative error {error:.5}",
                got.len() / 4
            );
            assert!(error < 0.025, "{name} seek {ms} error {error}");
        }
    }
}

#[test]
fn do_not_turn_file_names_or_tags_into_stereo() {
    let dir = Folder::new("invalid");
    for ext in ["mp3", "flac", "wav", "wave", "m4a", "adts", "aac"] {
        let path = dir.0.join(format!("wrong.{ext}"));
        for bytes in [
            b"ID3\x04\x00\x00\x7f\x7f\x7f\x7f".as_slice(),
            b"fLaC\x80\x00\x00\x22",
            b"RIFF\xff\xff\xff\xffWAVE",
            b"\0\0\0\x10ftypM4A \0\0\0\0\0\0\0\x08pssh",
            &[0xaa; 300],
        ] {
            fs::write(&path, bytes).unwrap();
            assert!(open(&path, Duration::ZERO).is_err());
        }
    }
}

// Tiny 48 kHz mono PCM file without another decoder or an audio device.
fn wave(values: &[i16]) -> Vec<u8> {
    let n = (2 * values.len()) as u32;
    let mut data = b"RIFF".to_vec();
    data.extend((36 + n).to_le_bytes());
    data.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    data.extend(48_000u32.to_le_bytes());
    data.extend(96_000u32.to_le_bytes());
    data.extend(b"\x02\0\x10\0data");
    data.extend(n.to_le_bytes());
    data.extend(values.iter().flat_map(|n| n.to_le_bytes()));
    data
}

#[test]
fn mono_wave_keeps_the_sample_clock_and_an_aac_song_can_follow() {
    let dir = Folder::new("mono");
    let path = dir.0.join("mono.wave");
    let samples = [i16::MIN, 0, 121, -203, 32767].repeat(960);
    fs::write(&path, wave(&samples)).unwrap();
    let mut track = open(&path, Duration::ZERO).unwrap();
    assert_eq!(track.message().unwrap().unwrap().kind, Kind::Start);
    let mut pcm = Vec::new();
    let mut end = 0;
    while let Some(part) = track.message().unwrap() {
        assert_eq!(part.pts, (pcm.len() / 4) as i64 * 1_000_000 / 48_000);
        match part.kind {
            Kind::Sound => pcm.extend(part.data),
            Kind::SoundEnd => end = part.pts,
            _ => panic!("unexpected message"),
        }
    }
    assert_eq!(end, 100_000);
    let expected: Vec<_> = samples
        .iter()
        .flat_map(|v| v.to_le_bytes().repeat(2))
        .collect();
    assert_eq!(pcm, expected);
    let next = dir.0.join("next.aac");
    fs::write(&next, crate::feed::song::tests::sound(2)).unwrap();
    let mut second = open(&next, Duration::ZERO).unwrap();
    second.follow(end);
    let first = second.message().unwrap().unwrap();
    assert_eq!((first.kind, first.pts), (Kind::Frame, end));
}

fn run(cmd: &mut Command) -> Vec<u8> {
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn ffmpeg() -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-v", "error"]);
    cmd
}

fn samples(data: &[u8]) -> Vec<f32> {
    data.as_chunks::<2>()
        .0
        .iter()
        .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])))
        .collect()
}

fn difference(reference: &[f32], got: &[f32], skip: usize) -> f64 {
    let (mut signal, mut error) = (0., 0.);
    for (&a, &b) in reference.iter().zip(&got[skip..]) {
        signal += f64::from(a).powi(2);
        error += f64::from(a - b).powi(2);
    }
    (error / signal).sqrt()
}

#[test]
fn id3_tags_and_padding_stay_outside_the_sound() {
    let tag = b"ID3\x04\0\0\0\0\0\x03abc";
    let mut flac = [0; 44];
    flac[..8].copy_from_slice(b"fLaC\x80\0\0\x22");
    let frame = b"\xff\xfb\x90\x64\x01\x02\x03\x04\x05\x06";
    for (kind, padding, data) in [
        (Music::Flac, &[][..], flac.as_slice()),
        (Music::Mp3, b"\0\0\0\0", frame.as_slice()),
        (Music::Mp3, b"\0padding\0", frame.as_slice()),
    ] {
        let file = [tag.as_slice(), padding, data].concat();
        let len = file.len() as u64;
        let mut input = input::Input::open(Cursor::new(file), len, kind).unwrap();
        let mut got = vec![];
        input.read_to_end(&mut got).unwrap();
        assert_eq!(got, data);
    }
    let aac = crate::feed::song::tests::sound(3);
    let file = [tag.as_slice(), &aac].concat();
    let len = file.len() as u64;
    let mut song = input::adts(Cursor::new(file), len).unwrap();
    let mut got = vec![];
    song.stream.read_to_end(&mut got).unwrap();
    assert_eq!(got, aac);
    assert!(input::adts(Cursor::new(vec![0; 30]), 30).is_err());
}

#[test]
#[ignore = "generates local audio files using FFmpeg"]
fn generated_usb_songs_and_seeks() {
    let dir = Folder::new("generated");
    for (name, codec, sample_rate, channels) in [
        ("radio.mp3", "libmp3lame", "44100", "2"),
        ("mono.flac", "flac", "96000", "1"),
        ("studio.flac", "flac", "88200", "2"),
        ("duet.wav", "pcm_s24le", "48000", "2"),
        ("album.m4a", "aac", "44100", "2"),
    ] {
        let path = dir.0.join(name);
        run(ffmpeg().args(["-f","lavfi","-i",
            "aevalsrc=0.23*sin(2*PI*(233*t+164*t*t))|0.19*sin(2*PI*(1103*t-70*t*t)):s=48000:d=3",
            "-ar",sample_rate,"-ac",channels,"-c:a",codec]).arg(&path));
        let compressed = codec == "aac";
        let mut reference = ffmpeg();
        reference.arg("-i").arg(&path);
        if compressed {
            reference.args(["-c:a", "copy", "-f", "adts"]);
        } else {
            if channels == "1" {
                reference.args(["-af", "pan=stereo|c0=c0|c1=c0"]);
            }
            reference.args(["-ar", "48000", "-ac", "2", "-f", "s16le"]);
        }
        let expected = run(reference.arg("-"));
        // Compare the tagged files to the same decoded songs before
        // adding the extra metadata. Make the padding unambiguously
        // outside the MP3 tag, including any tag written by FFmpeg.
        if matches!(codec, "flac" | "libmp3lame") {
            let original = fs::read(&path).unwrap();
            let mut tagged = b"ID3\x04\0\0\0\0\0\x03abc".to_vec();
            let mut start = 0;
            if codec == "libmp3lame" {
                if original.starts_with(b"ID3") {
                    start = 10
                        + original[6..10]
                            .iter()
                            .fold(0, |n, &b| n * 128 + usize::from(b));
                }
                tagged.extend_from_slice(b"\0\0padding\0\0");
            }
            tagged.extend_from_slice(&original[start..]);
            fs::write(&path, tagged).unwrap();
        }
        for ms in [0, 1400] {
            let from = Duration::from_millis(ms);
            let mut reader = open(&path, from).unwrap_or_else(|e| panic!("{name} {ms}: {e}"));
            let first = reader.message().unwrap().unwrap();
            assert_eq!((first.kind, first.pts), (Kind::Start, ms as i64 * 1000));
            let mut got = Vec::new();
            let mut end = 0;
            while let Some(message) = reader.message().unwrap() {
                if message.kind == Kind::SoundEnd {
                    end = message.pts;
                    break;
                }
                if compressed {
                    assert_eq!(message.kind, Kind::Frame);
                } else {
                    assert_eq!(message.kind, Kind::Sound);
                    assert_eq!(
                        message.pts,
                        first.pts + (got.len() / 4) as i64 * 1_000_000 / 48_000
                    );
                }
                got.extend(message.data);
            }
            eprintln!("{name} from {ms} ms, {} bytes, end {end} us", got.len());
            assert!(end.abs_diff(3_000_000) < if compressed { 24_000 } else { 50 });
            if compressed {
                assert!(expected.ends_with(&got));
                assert!(got.len() > 4096);
                continue;
            }
            let reference = samples(&expected[ms as usize * 48 * 4..]);
            let actual = samples(&got);
            assert!(reference.len().abs_diff(actual.len()) <= 2);
            let (lag, error) = (0..=48)
                .map(|lag| (lag, difference(&reference, &actual, 2 * lag)))
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .unwrap();
            eprintln!("  lag {lag} pairs, relative RMS {error:.5}");
            assert_eq!(lag, 0, "sample-rate conversion shifted {name}");
            assert!(error < 0.01, "{name} signal changed");
        }
    }
}

#[test]
fn the_filter_returns_even_the_last_pair_without_padding_the_clock() {
    for rate in [8_000u32, 22_050, 44_100, 88_200, 96_000] {
        for count in [1, 12, 26, 233, 4410] {
            let mut filter = Filter::new(rate);
            let mut data = Vec::new();
            for i in 0..count {
                let sample = if i == count - 1 { 0.75 } else { 0. };
                filter.convert(std::iter::once([sample, -sample]), &mut data);
            }
            filter.finish(&mut data);
            let pairs = (count * 48_000u32).div_ceil(rate);
            assert_eq!(data.len(), pairs as usize * 4, "{rate} Hz, {count} pairs");
            assert!(samples(&data).into_iter().any(|v| v.abs() > 2048.0));
        }
    }
}

#[test]
fn a_large_tag_never_enters_the_decoder_and_a_damaged_stream_cannot_search_forever() {
    use std::io::{Seek, SeekFrom, Write};
    let dir = Folder::new("metadata");
    let path = dir.0.join("tagged.mp3");
    let mut f = File::create(&path).unwrap();
    f.write_all(b"ID3\x04\0\0\x04\0\0\0").unwrap();
    // Size is a syncsafe integer, 4 * 2^21 bytes.
    f.seek(SeekFrom::Start(10 + (8 << 20))).unwrap();
    let header = [0xff, 0xfb, 0x90, 0x64, 0, 0, 0, 0, 0, 0, 0, 0];
    f.write_all(&header).unwrap();
    let len = f.metadata().unwrap().len();
    drop(f);
    let mut input = input::Input::open(File::open(path).unwrap(), len, Music::Mp3).unwrap();
    let mut read = Vec::new();
    input.read_to_end(&mut read).unwrap();
    assert_eq!(&read, &header);
    input.rewind().unwrap();
    *input.until.lock().unwrap() = Instant::now();
    assert_eq!(
        input.read(&mut read).unwrap_err().kind(),
        ErrorKind::TimedOut
    );
}

// Stand in only for the music server. Verify the actual Player request
// and have FFmpeg make the first second of the requested copy on demand.
fn remote_minute_fifty(path: &Path) -> Vec<u8> {
    use crate::{library::Login, subsonic::Subsonic};
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let source = path.to_owned();
    let server = std::thread::spawn(move || {
        let mut sent = 0;
        for name in ["ping", "getSong", "getOpenSubsonicExtensions", "stream"] {
            let (mut socket, _) = listener.accept().unwrap();
            let mut lines = BufReader::new(&socket).lines();
            let request = lines.next().unwrap().unwrap();
            assert!(request.starts_with(&format!("GET /rest/{name}?")));
            for line in lines {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                assert!(!line.starts_with("Range:"));
            }
            let body = if name == "stream" {
                assert!(request.contains("&format=aac&"));
                assert!(request.contains("&timeOffset=3000 "));
                run(ffmpeg()
                    .args(["-ss", "3000", "-i"])
                    .arg(&source)
                    .args(["-t", "1", "-c:a", "aac", "-b:a", "320k", "-f", "adts", "-"]))
            } else {
                let mut data = match name {
                    "getSong" => json!({"song":{"id":"hour","title":"Hour","suffix":"mp3",
                        "duration":3600,"channelCount":2,"samplingRate":44100}}),
                    "getOpenSubsonicExtensions" => {
                        json!({"openSubsonicExtensions":[{"name":"transcodeOffset","versions":[1]}]})
                    }
                    _ => json!({}),
                };
                data["status"] = "ok".into();
                serde_json::to_vec(&json!({"subsonic-response":data})).unwrap()
            };
            sent += body.len();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                body.len()
            )
            .unwrap();
            socket.write_all(&body).unwrap();
        }
        sent
    });
    let mut music = Subsonic::new(Arc::new(rustls::RootCertStore::empty()));
    music
        .sign_in(&Login {
            address,
            name: "sample".into(),
            password: "sample".into(),
        })
        .unwrap();
    let from = Duration::from_secs(3000);
    let start = Instant::now();
    let song = music.song("st-hour", from).unwrap();
    let mut stream = Reader::new(song, from, 1).unwrap();
    assert_eq!(stream.message().unwrap().unwrap().kind, Kind::Start);
    let first = stream.message().unwrap().unwrap();
    let elapsed = start.elapsed();
    assert_eq!((first.kind, first.pts), (Kind::Frame, 3_000_000_000));
    let mut aac = first.data;
    while let Some(message) = stream.message().unwrap() {
        if message.kind == Kind::Frame {
            aac.extend(message.data);
        }
    }
    let sent = server.join().unwrap();
    eprintln!(
        "First frame {elapsed:?}, {sent} body bytes including metadata and a full second of AAC, no raw range"
    );
    assert!(sent < 2_000_000);
    aac
}

#[test]
#[ignore = "generates hour-long MP3 files with FFmpeg and serves audio over loopback"]
fn jump_to_minute_fifty_over_http() {
    let dir = Folder::new("long");
    let first_loud = |sound: &[u8]| {
        samples(sound)
            .iter()
            .position(|v| v.abs() > 1500.)
            .expect("missing marker")
    };
    for (name, rate) in [
        ("cbr", ["-b:a", "192k"]),
        ("vbr", ["-q:a", "2"]),
        ("without-index", ["-write_xing", "0"]),
    ] {
        let path = dir.0.join(format!("{name}.mp3"));
        if name == "without-index" {
            run(ffmpeg()
                .arg("-i")
                .arg(dir.0.join("cbr.mp3"))
                .args(["-c:a", "copy"])
                .args(rate)
                .arg(&path));
        } else {
            // One audible marker in the whole hour distinguishes this point
            // from every other second without looking at the reported clock.
            run(ffmpeg().args(["-f","lavfi","-i",
                "sine=997:sample_rate=44100:duration=3600,volume='if(between(t,3000.32,3000.65),1,0.05)':eval=frame",
                "-ac","2","-c:a","libmp3lame","-compression_level","9"
            ]).args(rate).arg(&path));
        }
        eprintln!(
            "{name} MP3, {} bytes total",
            fs::metadata(&path).unwrap().len()
        );
        let converted = dir.0.join("jump.aac");
        fs::write(&converted, remote_minute_fifty(&path)).unwrap();
        let pcm = ["-ac", "1", "-ar", "48000", "-f", "s16le", "-"];
        let heard = run(ffmpeg().arg("-i").arg(&converted).args(pcm));
        // Output seek decodes from the start, independent of any seek table.
        let reference = run(ffmpeg()
            .arg("-i")
            .arg(&path)
            .args(["-ss", "3000", "-t", "1"])
            .args(pcm));
        let shift = first_loud(&heard) as i64 - first_loud(&reference) as i64;
        eprintln!("Marker difference {:.2} ms", shift as f64 / 48.);
        assert!(shift.unsigned_abs() < 4800);
    }
}

// MPEG-1 Layer III at 128 kb/s, 48 kHz, without padding. Silent frames
// have empty spectral data. A count of 511 spectral pairs cannot fit in
// a granule of 576 samples and must be refused by the decoder.
fn reject_mp3(frame: &mut [u8]) {
    frame[8] = 255;
    frame[9] |= 128;
}

#[test]
fn a_bad_start_or_a_second_of_broken_packets_fails_but_separate_losses_do_not_add_up() {
    const SIZE: usize = 384;
    const FRAMES: usize = 80;
    fn song(losses: impl Iterator<Item = usize>) -> Result<Song> {
        let mut frame = [0; SIZE];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x94, 0x00]);
        let mut data = frame.repeat(FRAMES);
        for index in losses {
            reject_mp3(&mut data[index * SIZE..]);
        }
        Music::Mp3.open(Cursor::new(data), (FRAMES * SIZE) as u64, Duration::ZERO)
    }
    assert!(song(0..1).is_err());
    let mut pcm = Vec::new();
    song((1..26).chain(27..52))
        .unwrap()
        .stream
        .read_to_end(&mut pcm)
        .unwrap();
    assert_eq!(pcm.len(), FRAMES * 1152 * 4);
    pcm.clear();
    let mut broken = song(1..60).unwrap();
    assert!(broken.stream.read_to_end(&mut pcm).is_err());
    let lost = pcm.len() / 4 - 1152;
    assert!((48_000 - 1152..48_000).contains(&lost));
}

#[test]
#[ignore = "generates local MP3 and FLAC files with FFmpeg and locates packets with ffprobe"]
fn one_bad_packet_leaves_the_next_notes_at_their_original_sample() {
    use symphonia::core::{checksum::Crc16Ansi, io::Monitor};
    const SECOND: usize = 48_000 * 4;
    let dir = Folder::new("damaged");
    for (extension, rate) in [("mp3", 48_000), ("flac", 44_100)] {
        let path = dir.0.join(format!("test.{extension}"));
        run(ffmpeg()
            .args([
                "-f",
                "lavfi",
                "-i",
                &format!("sine=frequency=733:sample_rate={rate}:duration=3"),
                "-ac",
                "2",
            ])
            .arg(&path));
        let decode = || {
            let mut stream = open(&path, Duration::ZERO).unwrap();
            let mut pcm = Vec::new();
            while let Some(message) = stream.message().unwrap() {
                if message.kind == Kind::Sound {
                    assert_eq!(message.pts, (pcm.len() / 4) as i64 * 1_000_000 / 48_000);
                    pcm.extend(message.data);
                }
            }
            pcm
        };
        let clean = decode();
        assert_eq!(clean.len(), 3 * SECOND);
        let info: serde_json::Value = serde_json::from_slice(&run(Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "packet=pos,size,pts_time",
                "-of",
                "json",
            ])
            .arg(&path)))
        .unwrap();
        let packets = info["packets"].as_array().unwrap();
        let packet = packets
            .iter()
            .find(|p| p["pts_time"].as_str().unwrap().parse::<f32>().unwrap() >= 1.35)
            .unwrap();
        let offset = |p: &serde_json::Value| p["pos"].as_str().unwrap().parse::<usize>().unwrap();
        let at = offset(packet);
        let len: usize = packet["size"].as_str().unwrap().parse().unwrap();
        let mut file = fs::read(&path).unwrap();
        if extension == "mp3" {
            // Loss of the padded last frame must not lengthen a gapless song.
            let mut tail = file.clone();
            reject_mp3(&mut tail[offset(packets.last().unwrap())..]);
            fs::write(&path, tail).unwrap();
            let end = decode();
            assert_eq!(end.len(), clean.len());
            assert!(end[end.len() - 256..].iter().all(|&b| b == 0));
        }
        let frame = &mut file[at..at + len];
        if extension == "mp3" {
            reject_mp3(frame);
        } else {
            // Fixed block size, one-byte frame number and no optional
            // fields. The padding bit of a subframe must be 0.
            assert_eq!(&frame[..2], &[0xff, 0xf8]);
            assert!(frame[4] < 128 && !matches!(frame[2] >> 4, 6 | 7) && frame[2] & 15 < 12);
            frame[6] |= 128;
        }
        for repair_crc in [false, true] {
            if repair_crc {
                // With intact framing the decoder itself must reject it.
                // Without, FLAC drops the frame before decoding.
                let mut crc = Crc16Ansi::new(0);
                crc.process_buf_bytes(&file[at..at + len - 2]);
                file[at + len - 2..at + len].copy_from_slice(&crc.crc().to_be_bytes());
            }
            fs::write(&path, &file).unwrap();
            let damaged = decode();
            assert_eq!(damaged.len(), clean.len());
            assert!(damaged[..SECOND] == clean[..SECOND]);
            assert!(
                damaged[SECOND..2 * SECOND]
                    .windows(600 * 4)
                    .any(|p| p.iter().all(|&b| b == 0))
            );
            assert!(clean[2 * SECOND..].iter().any(|&b| b != 0));
            assert!(damaged[2 * SECOND..] == clean[2 * SECOND..]);
            eprintln!(
                "{extension}, corrected frame CRC {repair_crc}, {} pairs, identical final second",
                damaged.len() / 4
            );
            if extension == "mp3" {
                break;
            }
        }
    }
}

#[test]
#[ignore = "generates a stereo Ogg Opus song with FFmpeg"]
fn one_bad_packet_in_opus_preserves_the_next_note_and_the_trimmed_end() {
    use symphonia::core::{checksum::Crc32, io::Monitor};
    const PACKET: usize = 960;
    let original = run(ffmpeg().args([
        "-f", "lavfi", "-i",
        "aevalsrc=if(lt(t\\,1.4)\\,0.2*sin(2*PI*533*t)\\,if(gt(t\\,2)\\,0.2*sin(2*PI*787*t)\\,0)):s=48000:d=2.5",
        "-ac", "2", "-c:a", "libopus", "-b:a", "64k", "-vbr", "off",
        "-frame_duration", "20", "-f", "ogg", "-",
    ]));
    let pre_skip = u16::from_le_bytes(original[38..40].try_into().unwrap()) as usize;
    let song = |lost: fn(usize) -> bool, from| {
        let mut data = original.clone();
        let mut rest = data.as_mut_slice();
        let mut index = 0;
        while !rest.is_empty() {
            assert_eq!(&rest[..4], b"OggS");
            let head = 27 + rest[26] as usize;
            let body: usize = rest[27..head].iter().map(|&n| n as usize).sum();
            let (page, tail) = rest.split_at_mut(head + body);
            rest = tail;
            if page[head..].starts_with(b"Opus") {
                continue;
            }
            // At 64 kb/s each 20 ms packet occupies one Ogg segment.
            assert!(page[27..head].iter().all(|&n| n == 160));
            for packet in page[head..].as_chunks_mut::<160>().0 {
                if lost(index) {
                    // Code 3, one 20 ms frame, more padding than data.
                    packet[..3].copy_from_slice(&[0xff, 0x41, 0xff]);
                }
                index += 1;
            }
            page[22..26].fill(0);
            let mut crc = Crc32::new(0);
            crc.process_buf_bytes(page);
            page[22..26].copy_from_slice(&crc.crc().to_le_bytes());
        }
        Music::Opus.open(Cursor::new(data), original.len() as u64, from)
    };
    let decode = |lost: fn(usize) -> bool| {
        let mut pcm = Vec::new();
        song(lost, Duration::ZERO)
            .unwrap()
            .stream
            .read_to_end(&mut pcm)
            .unwrap();
        pcm
    };
    let clean = decode(|_| false);
    let damaged = decode(|i| matches!(i, 50 | 125));
    assert_eq!(clean.len(), 120_000 * 4);
    assert_eq!(damaged.len(), clean.len());
    let first = (50 * PACKET - pre_skip) * 4;
    let last = first + PACKET * 4;
    assert_eq!(&damaged[..first], &clean[..first]);
    assert!(clean[first..last].iter().any(|&x| x != 0));
    assert!(damaged[first..last].iter().all(|&x| x == 0));
    assert!(damaged[last..last + PACKET * 4].iter().any(|&x| x != 0));
    let end = (125 * PACKET - pre_skip) * 4;
    assert!(damaged[end..].iter().all(|&x| x == 0));
    let note = 95_000 * 4..end;
    assert!(difference(&samples(&clean[note.clone()]), &samples(&damaged[note]), 0) < 0.01);

    assert!(song(|i| i == 0, Duration::ZERO).is_err());
    assert!(song(|i| i == 50, Duration::from_secs(1)).is_err());
    assert_eq!(decode(|i| matches!(i, 1..=30 | 32..=61)).len(), clean.len());
    let mut broken = song(|i| (1..=50).contains(&i), Duration::ZERO).unwrap();
    let mut pcm = Vec::new();
    assert!(broken.stream.read_to_end(&mut pcm).is_err());
    assert_eq!(pcm.len(), first);

    // A short range reply after opening remains fatal, not a lost packet.
    let dir = Folder::new("opus-short-read");
    let path = dir.0.join("short.opus");
    fs::write(&path, &original).unwrap();
    let mut short = Music::Opus
        .open(
            File::open(&path).unwrap(),
            original.len() as u64,
            Duration::ZERO,
        )
        .unwrap();
    fs::write(&path, []).unwrap();
    pcm.clear();
    assert!(short.stream.read_to_end(&mut pcm).is_err());
}
