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
