// SPDX-License-Identifier: GPL-2.0-or-later
//! A protected film: what the receiver says about its pictures, what goes on to the player, and
//! which films are refused. No key and no real film is in here, and nothing gets decrypted.
use super::super::protected::{Context, Terms};
use super::*;
use lumo_line::cast::seal::{KeyName, Part, Seal};

const H264: i32 = 1;
const VP9: i32 = 7;
const HEVC: i32 = 8;
const DOLBY_VISION: i32 = 10;
/// The receiver's numbers for the schemes, and for the systems that it knows.
pub(super) const AES_CTR: i32 = 1;
pub(super) const AES_CBC: i32 = 2;
pub(super) const PLAYREADY: i32 = 2;
const WIDEVINE: i32 = 3;

/// Parameter sets of two bytes each, with a record that says lengths of four bytes.
const RECORD: [u8; 15] = [1, 100, 0, 31, 255, 225, 0, 2, 103, 17, 1, 0, 2, 104, 19];
const SETS: [u8; 12] = [0, 0, 0, 1, 103, 17, 0, 0, 0, 1, 104, 19];
const NAME: [u8; 16] = *b"name of this key";

struct Film {
    key: Text,
    start: Text,
    pattern: [u32; 2],
    parts: Bytes,
}

/// A buffer of the receiver with its two further objects.
#[repr(C)]
struct Locked<'a> {
    packet: Packet<'a>,
    terms: Object<Terms, Film>,
    context: Object<Context, i32>,
}

unsafe extern "C" fn terms(this: This) -> This {
    unsafe { ptr(&mut (*this.cast::<Locked>()).terms) }
}
unsafe extern "C" fn context(this: This) -> This {
    unsafe { ptr(&mut (*this.cast::<Locked>()).context) }
}
static LOCKED: Buffer = Buffer {
    encryption: terms,
    context,
    ..PACKET
};

unsafe fn film<'a>(this: This) -> &'a Film {
    unsafe { &(*this.cast::<Object<Terms, Film>>()).data }
}
unsafe extern "C" fn key(this: This) -> *const Text {
    unsafe { &raw const film(this).key }
}
unsafe extern "C" fn beginning(this: This) -> *const Text {
    unsafe { &raw const film(this).start }
}
unsafe extern "C" fn pattern(this: This) -> *const [u32; 2] {
    unsafe { &raw const film(this).pattern }
}
unsafe extern "C" fn parts(this: This) -> *const Bytes {
    unsafe { &raw const film(this).parts }
}
static TERMS: Terms = Terms {
    end,
    free: crate::keep,
    key,
    start: beginning,
    pattern,
    parts,
};
unsafe extern "C" fn system(this: This) -> i32 {
    unsafe { (*this.cast::<Object<Context, i32>>()).data }
}
static CONTEXT: Context = Context {
    end,
    free: crate::keep,
    system,
};

pub(super) unsafe extern "C" fn key_status(this: This, name: *const Text, state: i32, result: u32) {
    assert_eq!(result, Opened::EXPIRED);
    let name = unsafe { (*name).read(32) }.unwrap().to_vec();
    unsafe { listener(this) }
        .events
        .push(Event::Key(name, state));
}

/// How a picture is locked, besides its parts.
#[derive(Clone, Copy)]
pub(super) struct Lock {
    pub name: &'static [u8],
    pub pattern: [u32; 2],
    pub system: i32,
}
pub(super) const LOCK: Lock = Lock {
    name: &NAME,
    pattern: [0, 0],
    system: WIDEVINE,
};

fn send(decoder: This, lock: Lock, pts: i64, bytes: &[u8], parts: &[[u32; 2]]) -> i32 {
    locked(lock, pts, bytes, parts, |buffer| unsafe {
        push(decoder, buffer)
    })
}

/// Lend somebody a packet that is locked like this.
pub(super) fn locked(
    lock: Lock,
    pts: i64,
    bytes: &[u8],
    parts: &[[u32; 2]],
    call: impl FnOnce(This) -> i32,
) -> i32 {
    let range = parts.as_ptr_range();
    let parts = Bytes {
        start: range.start.cast(),
        end: range.end.cast(),
        limit: range.end.cast(),
    };
    Text::lend(lock.name, |name| {
        Text::lend(&[9; 16], |start| {
            let mut packet = Packet::new(pts, bytes);
            packet.calls = &LOCKED;
            let mut locked = Locked {
                packet,
                terms: Object {
                    calls: &TERMS,
                    data: Film {
                        key: unsafe { name.read() },
                        start: unsafe { start.read() },
                        pattern: lock.pattern,
                        parts,
                    },
                },
                context: Object {
                    calls: &CONTEXT,
                    data: lock.system,
                },
            };
            call(ptr(&mut locked))
        })
    })
}

fn configure(t: &Trial, codec: i32, encryption: i32) -> bool {
    let record = RECORD.as_ptr_range();
    let is_h264 = codec == H264;
    let profile = [(H264, 4), (HEVC, 22), (VP9, 13), (DOLBY_VISION, 19)];
    let mut config = video::Config {
        id: 0,
        codec,
        profile: profile.iter().find(|(of, _)| *of == codec).unwrap().1,
        additional: null_mut(),
        extra: match is_h264 {
            true => Bytes {
                start: record.start,
                end: record.end,
                limit: record.end,
            },
            false => Bytes::default(),
        },
        encryption,
    };
    unsafe { picture_config(t.video, ptr(&mut config)) }
}

fn stopped() -> Trial {
    let mut t = Trial::new();
    unsafe { stop(t.backend) };
    assert_eq!(t.take().kind, Kind::Stop);
    t
}

/// A running film of this code. The base has heard that it is protected before any picture.
fn play(codec: i32) -> Trial {
    let mut t = stopped();
    assert!(configure(&t, codec, AES_CTR));
    assert!(unsafe { start(t.backend, 0) });
    let mut next = || t.base.take().unwrap().unwrap();
    assert_eq!(next(), Message::new(2, Kind::Start, 0));
    let code = if codec == H264 {
        Code::H264
    } else {
        Code::Hevc
    };
    assert_eq!(next(), Message::of_code_since(2, 1, code).sealed());
    t
}

pub(super) fn seal(parts: &[[u32; 2]], length: usize) -> Seal {
    let part = |&[clear, sealed]: &[u32; 2]| Part { clear, sealed };
    Seal::new(&NAME, &[9; 16], parts.iter().map(part).collect(), length).unwrap()
}

/// The next picture that goes to the player, and its seal.
fn taken(t: &mut Trial) -> (Vec<u8>, Option<Seal>) {
    let mut message = t.take();
    assert_eq!(message.kind, Kind::Picture);
    let seal = message.is_sealed.then(|| Seal::take(&mut message.data));
    (message.data, seal.transpose().unwrap())
}

#[test]
fn a_picture_goes_on_encrypted_and_its_seal_counts_what_comes_in_front() {
    let mut t = play(H264);
    // Two units of 20 and 3 bytes. All but the first five bytes of the first one are encrypted.
    let mut picture = vec![0, 0, 0, 20, 101];
    picture.extend([0xee; 19]);
    picture.extend([0, 0, 0, 3, 1, 2, 3]);
    let lengths = [[8, 16], [7, 0]];
    let mut converted = picture.clone();
    (converted[3], converted[27]) = (1, 1);
    assert_eq!(send(t.video, LOCK, 0, &picture, &lengths), SUCCESS);
    let first = seal(&[[8 + 12, 16], [7, 0]], 12 + 31);
    let all = [&SETS[..], &converted].concat();
    assert_eq!(taken(&mut t), (all, Some(first)));
    assert_eq!(send(t.video, LOCK, 40_000, &picture, &lengths), SUCCESS);
    let second = seal(&lengths, 31);
    assert_eq!(taken(&mut t), (converted.clone(), Some(second)));
    // The beginning of a film can be in the clear.
    let mut open = Packet::new(80_000, &picture);
    assert_eq!(unsafe { push(t.video, ptr(&mut open)) }, SUCCESS);
    assert_eq!(taken(&mut t), (converted, None));
    // Without any parts, all of it is encrypted.
    let units = [&[0, 0, 0, 1, 101][..], &[0xee; 11]].concat();
    assert_eq!(send(t.video, LOCK, 120_000, &units, &[]), SUCCESS);
    assert_eq!(taken(&mut t).1, Some(seal(&[[0, 16]], 16)));
}

#[test]
fn hevc_passes_and_other_codes_and_schemes_do_not() {
    drop(play(HEVC));
    let t = stopped();
    for (codec, scheme) in [
        (H264, AES_CBC),
        (HEVC, AES_CBC),
        (VP9, AES_CTR),
        (DOLBY_VISION, AES_CTR),
        (H264, 3),
    ] {
        assert!(!configure(&t, codec, scheme), "{codec} {scheme}");
    }
}

#[test]
fn a_picture_that_the_chip_could_not_open_is_refused() {
    let picture = [&[0, 0, 0, 1, 101][..], &[0xee; 19]].concat();
    let parts = [[8, 16]];
    let lock = |change: fn(&mut Lock)| {
        let mut lock = LOCK;
        change(&mut lock);
        lock
    };
    for (lock, parts) in [
        (LOCK, &[[8, 15]][..]),
        (LOCK, &[[8, 16], [1, 0]]),
        (lock(|lock| lock.name = &[]), &parts),
        (lock(|lock| lock.name = &[1; 17]), &parts),
        (lock(|lock| lock.pattern = [1, 9]), &parts),
        (lock(|lock| lock.pattern = [1, 0]), &parts),
        (lock(|lock| lock.system = PLAYREADY), &parts),
    ] {
        let mut t = play(H264);
        assert_eq!(send(t.video, lock, 0, &picture, parts), FAILED);
        assert!(t.takes_nothing());
    }
    // Sound never comes with its seal, and pictures only in a film that was described like that.
    let mut t = play(H264);
    assert_eq!(send(t.audio, LOCK, 0, &picture, &parts), FAILED);
    let mut t2 = Trial::new();
    assert_eq!(send(t2.video, LOCK, 0, &picture, &parts), FAILED);
    assert!(t.takes_nothing() && t2.takes_nothing());
    // The way through the sealed part is open from the start of a stream or not at all.
    assert!(!configure(&t2, H264, AES_CTR) && !configure(&t, H264, 0));
    assert!(configure(&t, H264, AES_CTR));
}

#[test]
fn only_the_clear_pieces_say_how_large_a_picture_is() {
    use video::size::tests::HD;
    let video = video::Video::open(Code::H264, &[]).unwrap();
    let slice = [0, 0, 1, 101, 0xee, 0xee, 0xee, 0xee];
    let picture = [&[0, 0, 0, 1, 9, 0x10][..], HD, &slice].concat();
    let length = picture.len();
    let pieces = video.convert(&picture).unwrap();
    assert!(video.size(&pieces, None).is_some());
    let all = length as u32;
    let (begin, end) = (6, all - 4);
    for (parts, is_seen) in [
        (&[[begin, all - begin]][..], false),
        (&[[begin, 1], [all - begin - 1, 0]], false),
        (&[[end, 4]], true),
        (&[[begin, 0], [end - begin, 4]], true),
    ] {
        let seal = seal(parts, length);
        let size = video.size(&pieces, Some(&seal));
        assert_eq!(size.is_some(), is_seen, "{parts:?}");
    }
}

#[test]
fn the_receiver_hears_on_its_own_thread_that_a_licence_has_run_out() {
    let mut t = play(H264);
    let picture = [&[0, 0, 0, 1, 101][..], &[0xee; 19]].concat();
    assert_eq!(send(t.video, LOCK, 0, &picture, &[[8, 16]]), SUCCESS);
    for _ in 0..2 {
        let name = KeyName::new(&NAME).unwrap();
        t.base.send(&Message::of_key(2, name)).unwrap();
        // Even if a question for the time has read it first.
        unsafe { now(t.backend) };
        assert!(t.picture.data.events.is_empty());
        assert!(schedule(&unsafe { owner(t.backend) }.session));
        tick(&mut t.tasks);
        let events = std::mem::take(&mut t.picture.data.events);
        assert_eq!(events, [Event::Key(NAME.to_vec(), EXPIRED)]);
    }
}
