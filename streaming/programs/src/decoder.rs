// SPDX-License-Identifier: GPL-2.0-or-later
//! The decoder as a program sees it, `libtplfTdpClient.so` and the few functions beside it for the
//! clock and for preparing packets. Where the picture is on the screen is in `place`.
//!
//! A program opens a track with `Config` and gets a number for it. It learns where the ring of the
//! track is (`memory`), writes a packet there and says its length and its time with `Push`. Netflix's
//! program does so for pictures only, and leaves the packets of its sound in memory from
//! `Data_Allocate`. What happens to the packets is in `film`. The first argument of most functions is
//! the program's name for itself, which nobody needs.
//!
//! Lumo's base plays H.264, HEVC, VP8 and VP9, AAC and Dolby Digital Plus. A track of any other kind
//! does not open, and no second sound beside the film's: Netflix's program would play the clicks of its
//! menus with one. A film has one speed, and its sound the volume of the TV. `SetRate` can only let it
//! stand still.
//!
//! A program that opens a track also leaves functions to be called: `CALLS` of them, and behind these
//! one word for each, which the function gets back.
use crate::film::{self, Event, Film, Form, PACKETS, Source, State, with};
use crate::memory::{self, Ring};
use crate::sound::{Aac, Sound};
use crate::{DONE, FAILED, answer, say};
use lumo_line::cast::{sound, video::Code};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;

/// The kinds of a track.
const SOUND: i32 = 0;
const PICTURES: i32 = 1;
/// The kinds of sound and pictures, each with numbers of its own.
const AAC: i32 = 2;
/// Netflix's program asks for it with this number, for stereo as for more channels. 7 is not another one
/// of Dolby's but Windows Media, which Lumo does not play.
const DOLBY_DIGITAL_PLUS: i32 = 0;
const CODES: [(i32, Code); 4] = [
    (0, Code::H264),
    (0xa, Code::Vp8),
    (0xe, Code::Hevc),
    (0xf, Code::Vp9),
];
/// In front of each packet of sound there is room for a head that only the maker's decoder needs.
const HEAD: u32 = 20;

/// The full volume of a track.
const LOUDEST: u32 = 0x1_0000;

/// What a packet is, by its bits. Without any of these its bytes are where `data` says.
const IS_END: u32 = 2;
const IS_IN_RING: u32 = 0x10;

const CALLS: usize = 13;
/// The program's functions for one track, and the word that belongs to each.
type Calls = [usize; 2 * CALLS];
static LISTENERS: Mutex<Option<HashMap<u32, Calls>>> = Mutex::new(None);

/// A packet as the program describes it. It is the program's memory, and this library frees it.
#[repr(C)]
pub struct Described {
    data: *const u8,
    length: u32,
    _nothing: u32,
    bits: u32,
    /// In nanoseconds.
    time: [u32; 2],
    number: u32,
    _more: [u32; 5],
}

/// Which of the program's functions hears of an event, and the bit that it looks for.
fn call(event: Event) -> (usize, u32) {
    match event {
        Event::Ended => (0, 1),
        Event::Stopped => (1, 4),
        Event::Runs => (2, 2),
        Event::Paused => (3, 8),
        Event::Taken(_) => (4, 0x10),
        Event::Emptied => (9, 0x200),
    }
}

fn tell(id: u32, event: Event) {
    let (place, bit) = call(event);
    let listeners = LISTENERS.lock().unwrap();
    let calls = listeners.as_ref().and_then(|all| all.get(&id));
    let Some((function, word)) = calls.map(|calls| (calls[place], calls[CALLS + place])) else {
        return;
    };
    drop(listeners);
    if function == 0 {
        return;
    }
    let number = match event {
        Event::Taken(number) => number,
        _ => 0,
    };
    let about = [id, number];
    type Function = extern "C" fn(u32, *const u32, usize);
    // SAFETY: the program has left this function for these arguments. `film` calls this only while the
    // track is open.
    unsafe { std::mem::transmute::<usize, Function>(function)(bit, about.as_ptr(), word) };
}

/// Which track a program wants, or nothing if Lumo has no decoder for it.
fn form(kind: i32, code: i32, description: &[u8]) -> Option<Form> {
    match (kind, code) {
        (SOUND, AAC) if description.is_empty() => Some(Form::Sound(Sound::Whole(sound::Code::Aac))),
        (SOUND, AAC) => Aac::read(description).map(|aac| Form::Sound(Sound::Bare(aac))),
        (SOUND, DOLBY_DIGITAL_PLUS) => {
            let code = sound::Code::DolbyDigitalPlus;
            Some(Form::Sound(Sound::Whole(code)))
        }
        (PICTURES, _) => {
            let known = CODES.iter().find(|(number, _)| *number == code);
            known.map(|&(_, code)| Form::Pictures(code))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_TDP_Config(
    _: u32,
    id: *mut u32,
    _channel: i32,
    kind: i32,
    code: i32,
    _mode: i32,
    _about: *const c_void,
    description: *const u8,
    length: u32,
    calls: *const Calls,
) -> i32 {
    let description = if description.is_null() {
        &[]
    } else {
        // SAFETY: the program gives the description with its length.
        unsafe { std::slice::from_raw_parts(description, length as usize) }
    };
    let Some(form) = form(kind, code, description) else {
        say(&format!("no decoder for kind {kind}, code {code}"));
        return FAILED;
    };
    let ring = match form {
        Form::Sound(_) => Ring::of_sound(HEAD),
        Form::Pictures(_) => Ring::of_pictures(),
    };
    let Some(new) = ring.and_then(|ring| with(|film| film.open(form, ring))) else {
        say("this film needs a second decoder");
        return FAILED;
    };
    // SAFETY: the program gives its functions, all of them, and a place for the number.
    unsafe {
        if !calls.is_null() {
            let mut listeners = LISTENERS.lock().unwrap();
            listeners.get_or_insert_default().insert(new, *calls);
        }
        *id = new;
    }
    film::run(tell);
    DONE
}

#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_ConfigMisc(_: u32, id: u32) -> i32 {
    answer(with(|film| film.side(id).is_some()))
}
#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_setBufferingMs(_: u32, id: u32, _time: u32) -> i32 {
    answer(with(|film| film.side(id).is_some()))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_TDP_GetFreeNrBuf(_: u32, id: u32, count: *mut u32) -> i32 {
    if with(|film| film.side(id).is_none()) {
        return FAILED;
    }
    // SAFETY: here and below, the program gives a place for each answer.
    unsafe { *count = PACKETS };
    DONE
}
#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_TDP_GetState(_: u32, id: u32, state: *mut u32) -> i32 {
    let Some(now) = with(|film| film.side(id).map(|side| side.state)) else {
        return FAILED;
    };
    unsafe { *state = now as u32 };
    DONE
}

/// Where the five words of the ring are. There is only one ring, not two more for Dolby Vision. The
/// program would subtract `offset` from the address of the ring.
#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_TDP_GetESBufDescPhysAddr(
    id: u32,
    which: u32,
    address: *mut u32,
    offset: *mut u32,
) -> i32 {
    let words = with(|film| film.side(id).map(|side| side.ring.address()));
    let Some(words) = words.filter(|_| which == 0) else {
        return FAILED;
    };
    unsafe {
        *address = words;
        *offset = 0;
    }
    DONE
}
#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_AllocPhyMem(_: u32, size: u32) -> u32 {
    memory::give(size)
}
#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_FreePhyMem(_: u32, address: u32) -> i32 {
    memory::take_back(address);
    DONE
}

/// Memory for packets outside of the ring. Cobalt asks for some even if it never uses it.
#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_TDP_Data_Allocate(
    _: u32,
    _id: u32,
    size: *mut u32,
    data: *mut *mut c_void,
) -> i32 {
    // SAFETY: as above, and both places are the program's.
    unsafe {
        let new = libc::malloc(*size as usize);
        *data = new;
        answer(!new.is_null())
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_TDP_Data_free(_: u32, _id: u32, data: *mut c_void) -> i32 {
    // SAFETY: it is from the function before.
    unsafe { libc::free(data) };
    DONE
}

#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_TDP_Push(_: u32, id: u32, packet: *mut Described) -> i32 {
    // SAFETY: the program gives a packet of its own memory away.
    let packet = unsafe {
        let copy = packet.read();
        libc::free(packet.cast());
        copy
    };
    let source = match packet.bits {
        bits if bits & IS_END != 0 => Source::End,
        bits if bits & IS_IN_RING != 0 => Source::Ring(packet.length),
        _ if packet.data.is_null() || packet.length as usize > sound::LONGEST => return FAILED,
        // SAFETY: the bytes are the program's until it hears that they are not needed anymore.
        _ => Source::Memory(unsafe {
            std::slice::from_raw_parts(packet.data, packet.length as usize)
        }),
    };
    let [low, high] = packet.time;
    let time = (i64::from(high) << 32 | i64::from(low)) / 1000;
    answer(with(|film| film.push(id, packet.number, time, source)))
}

#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_Start(_: u32, id: u32) -> i32 {
    answer(with(|film| film.change(id, State::Runs)))
}
#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_Pause(_: u32, id: u32) -> i32 {
    answer(with(|film| film.change(id, State::Paused)))
}
#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_Resume(_: u32, id: u32) -> i32 {
    answer(with(|film| film.change(id, State::Runs)))
}
/// Nothing from before is played, or returned to the program.
fn cut(id: u32, then: impl FnOnce(&mut Film) -> bool) -> i32 {
    let is_done = with(|film| {
        film.cut(id);
        then(film)
    });
    film::settle();
    answer(is_done)
}
#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_flush(_: u32, id: u32) -> i32 {
    cut(id, |film| {
        film.has_emptied(id);
        film.side(id).is_some()
    })
}
#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_Stop(_: u32, id: u32) -> i32 {
    cut(id, |film| film.change(id, State::Stopped))
}
/// The track is gone after this.
#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_Reset(_: u32, id: u32) -> i32 {
    if let Some(all) = LISTENERS.lock().unwrap().as_mut() {
        all.remove(&id);
    }
    cut(id, |film| {
        let was_there = film.side(id).is_some();
        film.close(id);
        was_there
    })
}
#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_UninstallAllCallback(_: u32) -> i32 {
    *LISTENERS.lock().unwrap() = None;
    film::settle();
    DONE
}

#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_SetRate(_: u32, id: u32, _before: f32, rate: f32) -> i32 {
    if rate != 0.0 && rate != 1.0 {
        say(&format!("a film has no speed {rate}"));
    }
    answer(with(|film| {
        film.stands_still = rate == 0.0;
        film.side(id).is_some()
    }))
}
/// Where the film goes on, in milliseconds. The two tracks hear the same.
#[unsafe(no_mangle)]
extern "C" fn Tplf_TDP_SetTime(_: u32, id: u32, low: u32, high: u32) -> i32 {
    let time = (i64::from(high) << 32 | i64::from(low)).saturating_mul(1000);
    answer(with(|film| {
        film.begin_at(time);
        film.side(id).is_some()
    }))
}
#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_TDP_GetTime(_: u32, id: u32, time: *mut u32) -> i32 {
    let now = with(|film| film.side(id).is_some().then(|| film.now()));
    let Some(now) = now else { return FAILED };
    unsafe { *time = (now / 1000) as u32 };
    DONE
}
#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_AV_GetTimeReference(_: u32, _: u32, _: u32, time: *mut [u32; 2]) -> i32 {
    let now = with(|film| film.now()) / 1000;
    unsafe { *time = [now as u32, (now >> 32) as u32] };
    DONE
}
#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_TDP_RenderingDelay(_: u32, _id: u32, delay: *mut u32) -> i32 {
    unsafe { *delay = 0 };
    DONE
}

#[unsafe(no_mangle)]
unsafe extern "C" fn Tplf_TDP_GetCurrentVolume(_: u32, id: u32, volume: *mut u32) -> i32 {
    if with(|film| film.side(id).is_none()) {
        return FAILED;
    }
    unsafe { *volume = LOUDEST };
    DONE
}

/// The base prepares the packets, so there is no converter and none has to do anything.
#[unsafe(no_mangle)]
extern "C" fn Trid_CodecUtil_Create(_kind: i32, _: u32) -> *mut c_void {
    std::ptr::null_mut()
}
macro_rules! nothing_to_do {
    ($($name:ident)*) => {$(
        #[unsafe(no_mangle)]
        extern "C" fn $name(_converter: *mut c_void) -> i32 {
            0
        }
    )*};
}
nothing_to_do! {
    Trid_CodecUtil_CheckConv Trid_CodecUtil_Destroy Trid_CodecUtil_SetGetBufFunc
    Trid_CodecUtil_SetParam
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::tests::{alone, map};
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use std::time::{Duration, Instant};

    static HEARD: AtomicU32 = AtomicU32::new(0);

    extern "C" fn hear(bits: u32, about: *const u32, word: usize) {
        assert_eq!(word, 77);
        // SAFETY: two words come with every event.
        assert_ne!(unsafe { *about }, 0);
        HEARD.fetch_or(bits, Relaxed);
    }

    #[test]
    fn a_program_opens_fills_and_closes_a_track() {
        let _alone = alone();
        let mut calls = [0; 2 * CALLS];
        for place in [2, 3, 4, 9] {
            calls[place] = hear as *const () as usize;
            calls[CALLS + place] = 77;
        }
        let (mut id, mut other, mut state, mut count) = (0, 0, 9, 0);
        // SAFETY: every place that the functions fill is one of these, and the packets are from malloc.
        unsafe {
            let config = |id: &mut u32, kind, code| {
                let none = std::ptr::null();
                Tplf_TDP_Config(1, id, 0, kind, code, 0, none, none.cast(), 0, &calls)
            };
            assert_eq!(config(&mut id, 1, 1), FAILED, "VC-1");
            assert_eq!(config(&mut id, 0, 5), FAILED, "a second sound");
            assert_eq!(config(&mut id, 1, 0xf), DONE);
            assert_eq!(config(&mut other, 1, 0xf), FAILED, "one at a time");
            assert_eq!(Tplf_TDP_GetFreeNrBuf(1, id, &mut count), DONE);
            assert_eq!(Tplf_TDP_GetState(1, id, &mut state), DONE);
            assert_eq!((count, state), (PACKETS, 0));

            let (mut address, mut offset) = (0, 9);
            assert_eq!(
                Tplf_TDP_GetESBufDescPhysAddr(id, 0, &mut address, &mut offset),
                DONE
            );
            assert_eq!(offset, 0);
            let page = map(address & !4095, 4096);
            let words = page.add(address as usize & 4095).cast::<[u32; 5]>();
            let before = words.read_volatile();
            assert_eq!(Tplf_TDP_SetTime(1, id, 10_000, 0), DONE);
            let packet = libc::malloc(0x40).cast::<Described>();
            packet.write(Described {
                data: std::ptr::null(),
                length: 5000,
                _nothing: 0,
                bits: IS_IN_RING,
                time: [1_410_065_408, 2], // 10 s
                number: 4,
                _more: [0; 5],
            });
            // The track has not started, so the packet waits.
            assert_eq!(Tplf_TDP_Push(1, id, packet), DONE);
            assert_eq!(words.read_volatile()[2], before[2] + 5000);
            let (mut time, mut both) = (0, [0; 2]);
            assert_eq!(Tplf_TDP_GetTime(1, id, &mut time), DONE);
            assert_eq!(Tplf_AV_GetTimeReference(1, 0, 1, &mut both), DONE);
            assert_eq!((time, both), (10_000, [10_000, 0]));

            assert_eq!(Tplf_TDP_flush(1, id), DONE);
            assert_eq!(words.read_volatile(), before);
            assert_eq!(Tplf_TDP_Start(1, id), DONE);
            assert_eq!(Tplf_TDP_Pause(1, id), DONE);
            Tplf_TDP_GetState(1, id, &mut state);
            assert_eq!(state, 3);
            let end = Instant::now() + Duration::from_secs(10);
            while HEARD.load(Relaxed) & !0x10 != 0x20a && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(1));
            }
            // The packet may have come back before the flush. After it, nothing from before counts.
            assert_eq!(HEARD.load(Relaxed) & !0x10, 0x20a);
            assert_eq!(Tplf_TDP_Reset(1, id), DONE);
            assert_eq!(Tplf_TDP_GetState(1, id, &mut state), FAILED);
        }
    }
    #[test]
    fn sound_is_bare_with_a_description_and_whole_without() {
        let sound = |code, description: &[u8]| match form(SOUND, code, description) {
            Some(Form::Sound(sound)) => Some(sound),
            _ => None,
        };
        let aac = Aac::read(&[0x11, 0x90]).unwrap();
        assert_eq!(sound(AAC, &[0x11, 0x90]), Some(Sound::Bare(aac)));
        assert_eq!(sound(AAC, &[0xff]), None);
        assert_eq!(sound(AAC, &[]), Some(Sound::Whole(sound::Code::Aac)));
        let dolby = Sound::Whole(sound::Code::DolbyDigitalPlus);
        assert_eq!(sound(DOLBY_DIGITAL_PLUS, &[]), Some(dolby));
        assert_eq!(sound(7, &[]), None);
    }
}
