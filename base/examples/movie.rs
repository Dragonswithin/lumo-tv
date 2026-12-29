// SPDX-License-Identifier: GPL-2.0-or-later
//! A lab tool that takes the place of `lumo-cast` in the emulator and sends movies from files to the
//! base, in the way of the receiver. It is never part of a TV.
//!
//! `parts` starts it with the private connection as its standard input and puts its words into the
//! log. First it tells the base that nobody casts, as the receiver does. Without that, the base takes it
//! for a receiver that never started and leaves the input after 30 s. Then it waits for orders, one line
//! each, at the end of the file `ORDERS`:
//!
//!   CODE SIZES FILE [from=SECONDS] [until=SECONDS] [sound[=FILE]] [slow=MS] [rate=PERCENT]
//!       [gap=SECONDS,MS] [live=MS] [still=SECONDS,SECONDS] [endless] [ahead=MS,MS] [again]
//!       [sealed=SECONDS] [sealed-sound=SECONDS] [late=SECONDS,MS] [ends=SECONDS] [sticks=SECONDS]
//!
//! - `CODE`: `h264`, `hevc`, `vp9` or `vp8`, or `none` for sound alone. Then `SIZES` and `FILE` are `-`.
//! - `SIZES`: `1280x720`, with further ones as `1280x720,90:1920x1080` from the picture 90 on.
//! - `FILE`: for each picture its length and its time in ticks of 90 kHz, both in 32 bits, and
//!   then its bytes: Annex B, a piece of an IVF file with its head, or a plain picture of VP8.
//!   Behind the first picture of H.264, all others begin with the short start code, as from Google's
//!   receiver.
//! - `from` begins there, with the pictures from the last one that stands for itself. `until` ends
//!   with a stop, as if somebody closed the app.
//! - `sound` adds a silent track, or the one in a file of the same form. Its pieces are frames of a
//!   format that the TV decodes, or else plain samples of 48 kHz with two sides of 16 bits. Both
//!   can be in one file, as in a film with another kind of sound after its advertisement.
//! - `slow` waits after each picture, like a bad network. `rate` gives both tracks only with this part
//!   of the movie's own speed, like a receiver without enough time. With `gap`, a network at the
//!   movie's own speed brings nothing from there on for so long, and then all of that at once.
//! - `live` is a tab of a browser that somebody mirrors: each piece comes only so long before its time.
//!   With `still`, nothing moves between two times, and no pictures come until the next one after that
//!   which stands for itself. `endless` never says that the sound is over.
//! - `ahead` is a sender with other leads than the receiver's, first that of the sound.
//! - `again` is a seek in the movie before. Without it, this is another movie.
//! - `sealed` is a protected movie: from there on its pictures are locked, see `locked`, which also takes
//!   the place of the sealed side of the processor. `sealed-sound` locks the frames of its sound, with or
//!   without the pictures. Plain samples stay as they are. The other three are what goes wrong there at one
//!   time of the movie: the key comes so much too late, the program with the keys ends, or it never
//!   answers again. That is the key of a picture, or of the sound if only that is locked. A line with
//!   the counts of `locked` follows each movie.
//!
//! The lines `pause`, `go` and `volume QUARTERS` count for the movie that runs, and any new movie ends
//! it. The volume is so many quarter decibels below the full one, for frames. As in the receiver, a
//! track gets another piece as long as less than a second of pictures or 350 ms of sound are ahead
//! of the clock.
mod locked;

use locked::{Fault, Safe, Side, What};
use lumo_line::cast::media::{Kind, Link, Message, PICTURE};
use lumo_line::cast::seal::{OPENER, adopt};
use lumo_line::cast::sound::{self, Frame, pack};
use lumo_line::cast::video::Code;
use lumo_line::client::Client;
use std::error::Error;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const ORDERS: &str = "/dev/shm/lumo-probe/orders";
/// Where the base takes orders, as in `cast/src/main.rs`.
const BASE: &str = "/tmp/lumo-base";
const PATIENCE: Duration = Duration::from_secs(3);
const PICTURES_AHEAD: i64 = 1_000_000;
const LEAST_PICTURES: usize = 18;
/// Large pictures count by their bytes, but the decoder gets so many in any case.
const LEAST_OF_4K: usize = 10;
const SOUND_AHEAD: i64 = 350_000;
/// The bytes of a frame of AAC that everybody can read in a protected movie: its head.
const AAC_HEAD: usize = 7;
/// Stereo of 20 ms.
const PACKET: (i64, usize) = (20_000, 3840);

struct Picture {
    pts: i64,
    data: Vec<u8>,
    is_key: bool,
}

/// A piece of sound with its time.
type Piece = (i64, Vec<u8>);

struct Movie {
    code: Option<Code>,
    sizes: Vec<(usize, [u16; 2])>,
    pictures: Vec<Picture>,
    from: i64,
    until: i64,
    /// Whether it has a silent track, or the pieces of another one.
    silence: bool,
    sound: Vec<Piece>,
    slow: Duration,
    net: Net,
    is_endless: bool,
    /// How far the sound and the pictures go ahead of the clock, if not as in the receiver.
    ahead: Option<[i64; 2]>,
    again: bool,
    /// From where on its pictures are locked, if they are, and what goes wrong with the keys.
    sealed: Option<i64>,
    /// The same for its sound.
    sealed_sound: Option<i64>,
    fault: Option<(i64, What)>,
}

/// How the movie comes to the receiver.
#[derive(Clone, Default)]
struct Net {
    /// Its speed in percent of the movie's own.
    rate: Option<i64>,
    /// Nothing comes from this time on, for so long.
    gap: Option<(i64, Duration)>,
    /// How far everything is ahead of its time at most, in microseconds.
    live: Option<i64>,
}

impl Net {
    /// Up to where it has come at this time after the start at `from`.
    fn reach(&self, from: i64, since: Duration) -> i64 {
        let is_real = self.gap.is_some() || self.live.is_some();
        let Some(rate) = self.rate.or(is_real.then_some(100)) else {
            return i64::MAX;
        };
        let lead = self.live.unwrap_or(PICTURES_AHEAD);
        let ahead = |since: Duration| from + lead + since.as_micros() as i64 * rate / 100;
        let reach = ahead(since);
        match self.gap {
            Some((at, long)) if reach > at && ahead(since.saturating_sub(long)) < at => at,
            _ => reach,
        }
    }
}

/// Whether the receiver sends no picture after these for now.
fn are_enough(sent: &[Picture], clock: i64) -> bool {
    let are_ahead = |count| {
        sent.len() >= count
            && sent
                .iter()
                .rev()
                .take(count)
                .all(|picture| picture.pts >= clock)
    };
    let ahead = || {
        sent.iter()
            .rev()
            .take(72)
            .filter(|picture| picture.pts >= clock)
    };
    let bytes: usize = ahead().map(|picture| picture.data.len()).sum();
    let newest = ahead().map(|picture| picture.pts).max();
    newest.is_some_and(|newest| newest >= clock + PICTURES_AHEAD) && are_ahead(LEAST_PICTURES)
        || bytes >= PICTURE && are_ahead(LEAST_OF_4K)
}

/// The first units of an access unit have the parameter sets if it stands for itself. An encoder can
/// put a long note about itself before them.
fn has_sets(code: Code, data: &[u8]) -> bool {
    let mut units = data.windows(4).take(4000);
    units.any(|b| match (b, code) {
        ([0, 0, 1, unit], Code::H264) => unit & 31 == 7,
        ([0, 0, 1, unit], _) => unit >> 1 & 63 == 33,
        _ => false,
    })
}

fn pieces(file: &str) -> Result<Vec<Piece>> {
    let bytes = std::fs::read(file)?;
    let mut rest = &bytes[..];
    let mut pieces = Vec::new();
    while let Some((head, more)) = rest.split_at_checked(8) {
        let [length, ticks] =
            [0, 4].map(|i| u32::from_le_bytes(head[i..i + 4].try_into().unwrap()));
        let (data, more) = more
            .split_at_checked(length as usize)
            .ok_or("a short file")?;
        pieces.push((i64::from(ticks) * 100 / 9, data.to_vec()));
        rest = more;
    }
    Ok(pieces)
}

fn read(code: Code, file: &str) -> Result<Vec<Picture>> {
    let mut pictures = Vec::new();
    for (pts, mut data) in pieces(file)? {
        if code == Code::Vp9 {
            let heads = if pictures.is_empty() { 44 } else { 12 };
            data = data.get(heads..).ok_or("no IVF")?.to_vec();
        }
        if code == Code::H264 && !pictures.is_empty() && data.starts_with(&[0, 0, 0, 1]) {
            data.remove(0);
        }
        let is_key = match code {
            Code::Vp9 => data[0] & 0b1100 == 0,
            Code::Vp8 => data[0] & 1 == 0,
            Code::H264 | Code::Hevc => has_sets(code, &data),
        };
        pictures.push(Picture { pts, data, is_key });
    }
    Ok(pictures)
}

/// The kind of the message for a piece of sound, and when it is over.
fn sound((pts, data): &Piece) -> (Kind, i64) {
    match Frame::read(data) {
        Some(frame) => (Kind::Frame, pts + frame.span()),
        None => (Kind::Sound, pts + data.len() as i64 / 4 * 1000 / 48),
    }
}

fn seconds(text: &str) -> Result<i64> {
    Ok((text.parse::<f64>()? * 1e6) as i64)
}

impl Movie {
    fn new(order: &str) -> Result<Self> {
        let mut words = order.split_whitespace();
        let mut next = || words.next().ok_or("too few words");
        let code = match next()? {
            "h264" => Some(Code::H264),
            "hevc" => Some(Code::Hevc),
            "vp9" => Some(Code::Vp9),
            "vp8" => Some(Code::Vp8),
            "none" => None,
            other => return Err(format!("no code {other}").into()),
        };
        let size = |part: &str| -> Result<(usize, [u16; 2])> {
            let (at, size) = part.split_once(':').unwrap_or(("0", part));
            let (width, height) = size.split_once('x').ok_or("no size")?;
            Ok((at.parse()?, [width.parse()?, height.parse()?]))
        };
        let (sizes, file) = (next()?, next()?);
        let mut movie = Self {
            code,
            sizes: Vec::new(),
            pictures: Vec::new(),
            from: 0,
            until: i64::MAX,
            silence: false,
            sound: Vec::new(),
            slow: Duration::ZERO,
            net: Net::default(),
            is_endless: false,
            ahead: None,
            again: false,
            sealed: None,
            sealed_sound: None,
            fault: None,
        };
        if let Some(code) = code {
            movie.sizes = sizes.split(',').map(size).collect::<Result<_>>()?;
            movie.pictures = read(code, file)?;
        }
        for word in words {
            match word.split_once('=').unwrap_or((word, "")) {
                ("from", time) => movie.from = seconds(time)?,
                ("until", time) => movie.until = seconds(time)?,
                ("sound", "") => movie.silence = true,
                ("sound", file) => movie.sound = pieces(file)?,
                ("slow", ms) => movie.slow = Duration::from_millis(ms.parse()?),
                ("rate", percent) => movie.net.rate = Some(percent.parse()?),
                ("gap", gap) => {
                    let (at, ms) = gap.split_once(',').ok_or("a gap is SECONDS,MS")?;
                    movie.net.gap = Some((seconds(at)?, Duration::from_millis(ms.parse()?)));
                }
                ("live", ms) => movie.net.live = Some(ms.parse::<i64>()? * 1000),
                ("still", times) => {
                    let (from, to) = times.split_once(',').ok_or("two times stand still")?;
                    movie.stand_still(seconds(from)?, seconds(to)?);
                }
                ("endless", _) => movie.is_endless = true,
                ("ahead", leads) => {
                    let (sound, pictures) = leads.split_once(',').ok_or("ahead is MS,MS")?;
                    movie.ahead = Some([seconds(sound)? / 1000, seconds(pictures)? / 1000]);
                }
                ("again", _) => movie.again = true,
                ("sealed", time) => movie.sealed = Some(seconds(time)?),
                ("sealed-sound", time) => movie.sealed_sound = Some(seconds(time)?),
                ("late", late) => {
                    let (at, ms) = late.split_once(',').ok_or("late is SECONDS,MS")?;
                    let late = Duration::from_millis(ms.parse()?);
                    movie.fault = Some((seconds(at)?, What::Late(late)));
                }
                ("ends", time) => movie.fault = Some((seconds(time)?, What::Ends)),
                ("sticks", time) => movie.fault = Some((seconds(time)?, What::Sticks)),
                _ => return Err(format!("no word {word}").into()),
            }
        }
        Ok(movie)
    }

    fn stand_still(&mut self, from: i64, to: i64) {
        let all = self.pictures.len();
        let find = |test: &dyn Fn(&Picture) -> bool| self.pictures.iter().position(test);
        let first = find(&|picture| picture.pts >= from).unwrap_or(all);
        let next = find(&|picture| picture.is_key && picture.pts >= to).unwrap_or(all);
        self.pictures.drain(first..next.max(first));
    }

    /// What goes wrong with the keys, by the number of the picture or of the piece of sound.
    fn fault(&self) -> Option<Fault> {
        let (time, what) = self.fault?;
        let is_sound = self.sealed.is_none();
        let number = match is_sound {
            true => self.track().position(|(pts, _)| pts >= time)?,
            false => self.pictures.iter().position(|p| p.pts >= time)?,
        };
        Some(Fault::new(is_sound, number as u32, what))
    }

    fn size(&self, picture: usize) -> [u16; 2] {
        let before = self.sizes.iter().rev().find(|(at, _)| *at <= picture);
        before.unwrap_or(&self.sizes[0]).1
    }

    /// When everything is over.
    fn end(&self) -> i64 {
        let picture = self.pictures.iter().map(|p| p.pts).max();
        let sound = self.sound.last().map(|piece| sound(piece).1);
        picture.map(|pts| pts + 33_333).or(sound).unwrap_or(0)
    }

    /// The sound from the beginning on.
    fn track(&self) -> impl Iterator<Item = Piece> {
        let silent = (self.from..self.end()).step_by(PACKET.0 as usize);
        let silent = silent.filter(|_| self.silence);
        let track = self.sound.iter().filter(|piece| sound(piece).1 > self.from);
        (silent.map(|pts| (pts, vec![0; PACKET.1]))).chain(track.cloned())
    }
}

/// What the file has beyond what this program knows.
#[derive(Default)]
struct Orders(usize);

impl Orders {
    fn take(&mut self) -> Vec<String> {
        let text = std::fs::read_to_string(ORDERS).unwrap_or_default();
        let end = text.rfind('\n').map_or(0, |end| end + 1);
        let new = text.get(self.0..end).unwrap_or_default();
        self.0 = end;
        new.lines().map(Into::into).collect()
    }
}

/// Send one stream of the movie that began with the stream `begun`. The answer is the next order, if
/// that has ended it.
fn play(
    link: &mut Link,
    safe: &Safe,
    number: u32,
    begun: u32,
    movie: &Movie,
    orders: &mut Orders,
) -> Result<Option<String>> {
    let start = Instant::now();
    let since = || start.elapsed().as_millis();
    let first = (movie.pictures.iter()).rposition(|p| p.is_key && p.pts <= movie.from);
    let first = match movie.code {
        Some(_) => first.ok_or("no picture to begin with")?,
        None => 0,
    };
    let mut next = first;
    let mut size = None;
    let (mut clock, mut heard) = (movie.from, None);
    let mut track = movie.track().enumerate().peekable();
    let [mut ended, mut silent] = [movie.code.is_none(), track.peek().is_none()];
    let last = movie.end();
    let sound_ahead = movie.ahead.map_or(SOUND_AHEAD, |[sound, _]| sound);
    link.send(&Message::new(number, Kind::Start, movie.from))?;
    if let Some(code) = movie.code {
        let about = Message::of_code_since(number, begun, code);
        let is_sealed = movie.sealed.is_some();
        link.send(&if is_sealed { about.sealed() } else { about })?;
    }
    loop {
        while let Some(message) = link.take()?.filter(|m| m.number == number) {
            match message.kind {
                Kind::Clock | Kind::Held => {
                    if message.kind == Kind::Clock && heard.is_none() {
                        eprintln!("{number}: it plays after {} ms, {next} sent", since());
                        heard = Some((Instant::now(), message.pts));
                    }
                    clock = message.pts;
                }
                Kind::VideoRefused | Kind::Failed => {
                    eprintln!("{number}: {:?} after {} ms", message.kind, since());
                    return Ok(None);
                }
                Kind::VideoDrained => {
                    let (from, pts) = heard.unwrap_or((start, movie.from));
                    let movie = (clock - pts) as f64 / 1e6;
                    let time = from.elapsed().as_secs_f64();
                    eprintln!("{number}: over, {movie:.2} s of the movie in {time:.2} s");
                    return Ok(None);
                }
                kind => eprintln!("{number}: {kind:?} after {} ms", since()),
            }
        }
        let reach = movie.net.reach(movie.from, start.elapsed());
        while !link.has_pending()
            && let Some(picture) = movie.pictures.get(next)
            && !match movie.ahead {
                Some([_, lead]) => picture.pts > clock + lead,
                None => are_enough(&movie.pictures[first..next], clock),
            }
            && picture.pts <= reach
        {
            let now = movie.size(next);
            if size.replace(now) != Some(now) {
                link.send(&Message::of_shape(number, now))?;
            }
            let mut message = Message::new(number, Kind::Picture, picture.pts);
            message.data = picture.data.clone();
            message.data.resize(message.data.len().max(4), 0);
            if movie.sealed.is_some_and(|from| picture.pts >= from) {
                let seal = safe.lock(&mut message.data, next as u32);
                message.data.extend(seal.to_bytes());
                message = message.sealed();
            }
            link.send(&message)?;
            next += 1;
            if !movie.slow.is_zero() {
                sleep(movie.slow);
                break;
            }
        }
        if next == movie.pictures.len() && !ended && !link.has_pending() {
            link.send(&Message::new(number, Kind::VideoEnd, last))?;
            ended = true;
        }
        while !link.has_pending()
            && let Some((at, piece)) =
                track.next_if(|(_, (pts, _))| *pts <= (clock + sound_ahead).min(reach))
        {
            let mut message = Message::new(number, sound(&piece).0, piece.0);
            message.data = piece.1;
            if movie.sealed_sound.is_some_and(|from| message.pts >= from)
                && let Some(frame) = Frame::read(&message.data)
            {
                let clear = match frame.code {
                    sound::Code::Aac => AAC_HEAD,
                    _ => 0,
                };
                let seal = safe.lock_frame(&mut message.data, at as u32, clear);
                message.data = pack(frame.code, &message.data, &seal).ok_or("a long frame")?;
                message = message.sealed();
            }
            link.send(&message)?;
        }
        if track.peek().is_none() && !silent && !movie.is_endless {
            link.send(&Message::new(number, Kind::SoundEnd, last))?;
            silent = true;
        }
        link.flush()?;
        // Pictures have an end of their own.
        if clock >= movie.until || movie.code.is_none() && clock >= last {
            link.send(&Message::new(number, Kind::Stop, 0))?;
            eprintln!("{number}: stopped at {} ms", clock / 1000);
            return Ok(None);
        }
        for order in orders.take() {
            let (kind, value) = match order.split_once(' ').unwrap_or((&order, "0")) {
                ("pause", _) => (Kind::Pause, 0),
                ("go", _) => (Kind::Resume, 0),
                ("volume", quarters) => (Kind::Volume, quarters.parse()?),
                _ => return Ok(Some(order)),
            };
            eprintln!("{number}: {kind:?} {value} at {} ms", clock / 1000);
            link.send(&Message::new(number, kind, value))?;
        }
        sleep(Duration::from_millis(5));
    }
}

/// Tell the base that the receiver runs and nobody casts. The movies go on without that, too.
fn rest() {
    let told = Client::open(Path::new(BASE), PATIENCE)
        .and_then(|mut base| base.ask(r#"{"order":"casting","on":false}"#));
    if let Err(error) = told {
        eprintln!("the base has not heard that nobody casts: {error}");
    }
}

fn main() -> Result<()> {
    let socket = UnixStream::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    let mut link = Link::new(socket)?;
    let opener = std::env::var(OPENER)?;
    let opener = adopt(opener.parse()?).ok_or("no questions about locked pictures")?;
    let safe = Safe::default();
    let side = Side::new(safe.clone())?;
    let (fault, count) = (side.fault.clone(), side.count.clone());
    std::thread::spawn(move || {
        let end = side.serve(opener);
        eprintln!("the sealed side ends: {end:?}");
    });
    let mut orders = Orders::default();
    let mut waiting = None;
    let mut begun = 0;
    rest();
    eprintln!("the lab's movies are ready");
    for number in 1.. {
        let order = loop {
            if let Some(order) = waiting.take().or_else(|| orders.take().pop()) {
                break order;
            }
            // Answers to the movie before.
            while link.take()?.is_some() {}
            sleep(Duration::from_millis(50));
        };
        eprintln!("{number}: {order}");
        let next = Movie::new(&order).and_then(|movie| {
            if !movie.again || begun == 0 {
                begun = number;
            }
            *fault.lock().unwrap() = movie.fault();
            let next = play(&mut link, &safe, number, begun, &movie, &mut orders);
            if movie.sealed.or(movie.sealed_sound).is_some() {
                eprintln!("{number}: {count}");
            }
            next
        });
        match next {
            Ok(next) => waiting = next,
            Err(error) => eprintln!("{number}: {error}"),
        }
    }
    Ok(())
}
