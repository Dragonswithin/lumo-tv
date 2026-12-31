// SPDX-License-Identifier: GPL-2.0-or-later
//! The receiver's MediaPipelineBackend, its two decoders and their shared clock.
//! See chromecast/public/media/media_pipeline_backend.h. All decoder calls and
//! callbacks run on the receiver's media thread, including delayed completions.
//!
//! `streaming/media` has this module, too, with `chrome_72` set. That browser's interface lacks a few
//! fields, and it pushes pictures and sound from a thread of its own each, see `alone`.
//! `streaming/programs` has it with `no_chromium` set, for programs without these classes, see `direct`.
//! `amazon` has it with `amazon` set, for the player of Prime Video: PlayReady instead of Widevine, and a
//! seal with each packet of sound.
mod alone;
mod audio;
pub(crate) mod decryptor;
#[cfg(no_chromium)]
pub(crate) mod direct;
mod lead;
#[cfg(chrome_72)]
mod mp3;
mod output;
mod peaks;
mod protected;
mod rate;
mod session;
#[cfg(all(test, not(any(amazon, no_chromium))))]
mod tests;
mod video;
mod waiting;
mod waits;

use crate::av_settings::has_dolby_vision;
use crate::cxx::{Object, Table, Text, This, end, make};
use crate::say;
use alone::{alone, free};
use lumo_line::cast::media::{PICTURE, SOCKET};
use lumo_line::cast::seal::Opened;
use lumo_line::cast::video::{self as limits, Code};
use session::{Session, Track};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::rc::{Rc, Weak};
use waiting::Passed;

const FAILED: i32 = 1;
const PENDING: i32 = 2;
const SUCCESS: i32 = 0;

#[repr(C)]
struct Delay {
    delay: i64,
    at: i64,
}

#[repr(C)]
struct Audio {
    set_delegate: unsafe extern "C" fn(This, This),
    push: unsafe extern "C" fn(This, This) -> i32,
    end: unsafe extern "C" fn(This) -> This,
    free: unsafe extern "C" fn(This),
    set_config: unsafe extern "C" fn(This, This) -> bool,
    set_volume: unsafe extern "C" fn(This, f32) -> bool,
    delay: unsafe extern "C" fn(This) -> Delay,
    statistics: unsafe extern "C" fn(This, *mut u64),
}

#[repr(C)]
struct Video {
    set_delegate: unsafe extern "C" fn(This, This),
    push: unsafe extern "C" fn(This, This) -> i32,
    end: unsafe extern "C" fn(This) -> This,
    free: unsafe extern "C" fn(This),
    set_config: unsafe extern "C" fn(This, This) -> bool,
    statistics: unsafe extern "C" fn(This, *mut u64),
}

#[repr(C)]
struct Backend {
    end: unsafe extern "C" fn(This) -> This,
    free: unsafe extern "C" fn(This),
    audio: unsafe extern "C" fn(This) -> This,
    video: unsafe extern "C" fn(This) -> This,
    initialize: unsafe extern "C" fn(This) -> bool,
    start: unsafe extern "C" fn(This, i64) -> bool,
    stop: unsafe extern "C" fn(This),
    pause: unsafe extern "C" fn(This) -> bool,
    resume: unsafe extern "C" fn(This) -> bool,
    now: unsafe extern "C" fn(This) -> i64,
    set_rate: unsafe extern "C" fn(This, f32) -> bool,
}

/// Only the prefix of MediaPipelineDeviceParams up to AudioContentType.
#[repr(C)]
struct Params {
    sync: i32,
    stream: i32,
    #[cfg(not(chrome_72))]
    pass_through: bool,
    runner: This,
    connector: This,
    content: i32,
}

/// A vector of bytes, borrowed only during SetConfig.
#[repr(C)]
#[derive(Default)]
struct Bytes {
    start: *const u8,
    end: *const u8,
    limit: *const u8,
}

impl Bytes {
    unsafe fn read(&self) -> Option<&[u8]> {
        if self.start == self.end {
            return Some(&[]);
        }
        let n = self.end.addr().checked_sub(self.start.addr())?;
        // Parameter sets are much smaller than the pictures. Put a limit on
        // this copy too, and refuse an inconsistent vector.
        if self.start.is_null() || self.end > self.limit || n > 64 * 1024 {
            return None;
        }
        // SAFETY: the caller supplies a live libc++ vector for this call.
        Some(unsafe { std::slice::from_raw_parts(self.start, n) })
    }
}

#[repr(C)]
struct Buffer {
    end: unsafe extern "C" fn(This) -> This,
    free: unsafe extern "C" fn(This),
    stream: unsafe extern "C" fn(This) -> i32,
    time: unsafe extern "C" fn(This) -> i64,
    data: unsafe extern "C" fn(This) -> *const u8,
    size: unsafe extern "C" fn(This) -> usize,
    encryption: unsafe extern "C" fn(This) -> This,
    context: unsafe extern "C" fn(This) -> This,
    eos: unsafe extern "C" fn(This) -> bool,
}

#[repr(C)]
struct Delegate {
    complete: unsafe extern "C" fn(This, i32),
    ended: unsafe extern "C" fn(This),
    error: unsafe extern "C" fn(This),
    /// The name of a key, `EXPIRED`, and the sealed part's own number for that.
    key_status: unsafe extern "C" fn(This, *const Text, i32, u32),
    size: unsafe extern "C" fn(This, *const [i32; 2]),
}

/// See chromecast/public/media/cast_key_status.h. The receiver knows by itself when a licence is new.
const EXPIRED: i32 = 1;

#[repr(C)]
struct Runner {
    post: unsafe extern "C" fn(This, This, u64) -> bool,
}

#[repr(C)]
struct Task {
    end: unsafe extern "C" fn(This) -> This,
    free: unsafe extern "C" fn(This),
    run: unsafe extern "C" fn(This),
}

struct Later {
    owner: Weak<RefCell<Session>>,
    number: u32,
}

static TASK: Table<Task> = Table {
    offset: 0,
    kind: 0,
    calls: Task {
        end,
        free: free::<Task, Later>,
        run,
    },
};

fn schedule(owner: &Rc<RefCell<Session>>) -> bool {
    let (runner, number, delay) = {
        let mut s = owner.borrow_mut();
        if s.scheduled || !s.needs_task() {
            return true;
        }
        if s.runner.is_null() {
            return false;
        }
        s.scheduled = true;
        (s.runner, s.number, s.interval_ms())
    };
    let task = make(
        &TASK.calls,
        Later {
            owner: Rc::downgrade(owner),
            number,
        },
    );
    // SAFETY: the receiver keeps its runner for the backend's lifetime. PostTask
    // takes ownership of the task. A nonzero delay avoids inline recursion.
    let posted = unsafe {
        let calls = &**runner.cast::<*const Runner>();
        (calls.post)(runner, task, delay)
    };
    if !posted {
        owner.borrow_mut().scheduled = false;
    }
    posted
}

unsafe extern "C" fn run(this: This) {
    let mut turn = alone();
    // SAFETY: the task runner invokes Run on exactly the object given to it.
    let task = unsafe { &(*this.cast::<Object<Task, Later>>()).data };
    let Some(owner) = task.owner.upgrade() else {
        return;
    };
    let notices = {
        let mut s = owner.borrow_mut();
        if s.number != task.number {
            return;
        }
        s.scheduled = false;
        s.poll()
    };
    for (track, event) in notices {
        let delegate = {
            let s = owner.borrow();
            if s.number != task.number {
                return;
            }
            s.delegate(track)
        };
        if delegate.is_null() {
            continue;
        }
        turn.leave();
        // SAFETY: the receiver owns this delegate while the backend is alive.
        // Stop and destruction invalidate the number before another callback.
        unsafe {
            let calls = &**delegate.cast::<*const Delegate>();
            match event {
                session::Notice::Complete(status) => (calls.complete)(delegate, status),
                session::Notice::End => (calls.ended)(delegate),
                session::Notice::Error => (calls.error)(delegate),
                session::Notice::Size(size) => (calls.size)(delegate, &size),
                session::Notice::Expired(key) => Text::lend(key.as_bytes(), |name| {
                    (calls.key_status)(delegate, name, EXPIRED, Opened::EXPIRED);
                }),
            }
        }
        turn = alone();
    }
    let active = owner.borrow().number == task.number;
    if active && !schedule(&owner) {
        owner.borrow_mut().stop();
    }
}

struct Owner {
    session: Rc<RefCell<Session>>,
    audio: Option<Box<Decoder>>,
    video: Option<Box<Decoder>>,
    initialized: bool,
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.session.borrow_mut().leave();
    }
}

#[repr(C)]
struct Decoder {
    calls: *const c_void,
    session: Rc<RefCell<Session>>,
    track: Track,
    /// Whether the last description of the sound was refused, where the browser may not decode it. The
    /// next one, of plain samples, is then that of its own decoder, see `audio::BROWSER_DECODES`.
    refused: Cell<bool>,
}

impl Owner {
    fn decoder(&mut self, track: Track) -> This {
        let (slot, calls) = match track {
            Track::Sound => (&mut self.audio, (&raw const AUDIO.calls).cast()),
            Track::Picture => (&mut self.video, (&raw const VIDEO.calls).cast()),
        };
        if slot.is_some() || self.initialized {
            return null_mut();
        }
        let decoder = slot.insert(Box::new(Decoder {
            calls,
            session: self.session.clone(),
            track,
            refused: Cell::new(false),
        }));
        std::ptr::from_mut(&mut **decoder).cast()
    }
}

/// The receiver deletes only the backend. The decoder boxes it owns stay at
/// fixed addresses until then.
pub(crate) unsafe fn create(params: This) -> This {
    let _alone = alone();
    let Some(params) = (unsafe { params.cast::<Params>().as_ref() }) else {
        return null_mut();
    };
    let session = Session::new(params.runner, params.content);
    make(
        &BACKEND.calls,
        Owner {
            session: Rc::new(RefCell::new(session)),
            audio: None,
            video: None,
            initialized: false,
        },
    )
}

/// The page has its movie there now, in whole pixels. The answer is false if it had it there already.
pub(super) fn move_to(area: [i16; 4]) -> bool {
    let _alone = alone();
    output::shared().is_some_and(|output| output.borrow_mut().move_to(area))
}

pub(crate) fn keep() {
    // SAFETY: keep the connection out of the receiver's child processes.
    unsafe { libc::fcntl(SOCKET, libc::F_SETFD, libc::FD_CLOEXEC) };
}

unsafe fn owner<'a>(this: This) -> &'a mut Owner {
    // SAFETY: only the backend table calls this, on the media thread.
    unsafe { &mut (*this.cast::<Object<Backend, Owner>>()).data }
}

unsafe fn decoder<'a>(this: This) -> &'a Decoder {
    // SAFETY: only the two decoder tables call this, for a live decoder.
    unsafe { &*this.cast::<Decoder>() }
}

unsafe extern "C" fn set_delegate(this: This, delegate: This) {
    let _alone = alone();
    // SAFETY: the receiver calls SetDelegate with a live decoder.
    let d = unsafe { decoder(this) };
    d.session.borrow_mut().listen(d.track, delegate);
}

unsafe extern "C" fn push(this: This, buffer: This) -> i32 {
    let _alone = alone();
    if buffer.is_null() {
        return refuse("a packet", "there is none");
    }
    // SAFETY: the receiver calls this on a live decoder.
    let d = unsafe { decoder(this) };
    let mut seal = None;
    // SAFETY: the receiver owns the buffer, its table and the bytes for this
    // call. EOS has no other valid fields. No foreign pointer to data escapes.
    let data = unsafe {
        let calls = &**buffer.cast::<*const Buffer>();
        let end = (calls.eos)(buffer);
        let size = if end { 0 } else { (calls.size)(buffer) };
        if d.track == Track::Sound && size == 0 && decryptor::waiting() {
            say("an end or an empty packet of sound came before the packets that wait");
            d.session.borrow_mut().lost_sound();
            return FAILED;
        }
        if end {
            None
        } else {
            let terms = (calls.encryption)(buffer);
            let context = (calls.context)(buffer);
            if !(terms.is_null() && context.is_null()) {
                // Only pictures of a film that was described as protected. Amazon's sound has its seal
                // here, too, and its films are never described.
                if d.track == Track::Sound && !cfg!(amazon) {
                    d.session.borrow_mut().lost_sound();
                    return FAILED;
                }
                if d.track == Track::Picture && !d.session.borrow().is_protected() {
                    return refuse("a sealed picture", "the film was described as clear");
                }
                seal = match protected::seal(terms, context, size) {
                    Ok(seal) => Some(seal),
                    Err(why) => return refuse("a sealed picture", &why),
                };
            }
            if size == 0 && d.track == Track::Sound {
                // The receiver decodes Vorbis itself. Its first packet gives no samples, because the
                // second one has to complete them. No timestamp or sample pointer is needed.
                return d.session.borrow_mut().empty_sound();
            }
            if size == 0 || size > PICTURE {
                return refuse("a packet", &format!("it has {size} bytes"));
            }
            let ptr = (calls.data)(buffer);
            if ptr.is_null() {
                return refuse("a packet", "it has no bytes");
            }
            let pts = (calls.time)(buffer);
            if d.track == Track::Sound && !cfg!(amazon) {
                let mut session = d.session.borrow_mut();
                match decryptor::take((ptr as usize, size, pts)) {
                    Passed::Clear if !session.expects_checked_sound => {}
                    Passed::Checked(its) => {
                        session.expects_checked_sound |= its.is_some();
                        seal = its;
                    }
                    lost @ (Passed::Lost | Passed::Clear) => {
                        say(match lost {
                            Passed::Lost => "a packet of sound is not the one that waits in front",
                            _ => "a packet of sound did not come through the decryptor",
                        });
                        session.lost_sound();
                        return FAILED;
                    }
                }
            }
            Some((pts, std::slice::from_raw_parts(ptr, size)))
        }
    };
    let status = d.session.borrow_mut().push(d.track, data, seal);
    if status != FAILED && !schedule(&d.session) {
        d.session.borrow_mut().stop();
        return FAILED;
    }
    status
}

/// Name a refusal in the messages, so that they say why a film ended.
fn refuse(what: &str, why: &str) -> i32 {
    say(&format!("{what} refused: {why}"));
    FAILED
}

unsafe extern "C" fn sound_config(this: This, config: This) -> bool {
    let _alone = alone();
    // SAFETY: AudioDecoder::SetConfig takes a live AudioConfig.
    let Some(c) = (unsafe { config.cast::<audio::Config>().as_ref() }) else {
        return false;
    };
    // SAFETY: this table is only used for a live audio decoder.
    let d = unsafe { decoder(this) };
    if d.refused.take() && c.codec == audio::PCM {
        say("the browser would decode this sound itself, and would lose parts of it");
        return false;
    }
    let mut session = d.session.borrow_mut();
    // SAFETY: the vector in it lives as long.
    let description = unsafe { c.extra.read() }.unwrap_or_default();
    // Amazon's player has no decoder of its own.
    let by_itself = session.by_itself() && !cfg!(amazon);
    let Some(audio) = audio::Audio::open(c, description, by_itself) else {
        // Chromium's AudioDecoderSoftwareWrapper can retry with decoded PCM.
        say(&format!(
            "this library does not take sound of code {}, {} channels, {} per second, scheme {}",
            c.codec, c.channels, c.rate, c.encryption
        ));
        d.refused.set(!audio::BROWSER_DECODES);
        return false;
    };
    say(&format!("{} decodes the sound", audio.decoder()));
    let before = session.audio.take();
    session.audio = Some(audio.after(before));
    true
}

/// The receiver's numbers for a stream: its codec and its profile, see
/// chromecast/public/media/decoder_config.h.
type Stream = (i32, i32);

/// Dolby Vision in HEVC whose pictures mean nothing without it, profile 5 for an app. The base finds
/// that out again by the pictures themselves. All others have an ordinary picture below, and an app
/// that hears no can ask for that one.
const DOLBY_VISION: Stream = (10, 19);
/// The highest level of it, on a scale of its own: 4K with 30 pictures per second. Level 5 below it is
/// 1080p with 60, which is too fast, but also 1440p with 24, as movies have it. So it hears yes here,
/// and `keeps_up` goes by the rate.
const DOLBY_VISION_LEVEL: i32 = 7;

/// The code of a stream, if the TV's decoder has it. `lumo_line::cast::video` has its limits. Not
/// every TV can show Dolby Vision.
fn code(stream: Stream, dolby_vision: bool) -> Option<Code> {
    match stream {
        // Through High, including unspecified profile in capability queries.
        (1, 0..=4) => Some(Code::H264),
        // There is only one.
        (6, 0 | 12) => Some(Code::Vp8),
        // Profile 0. A question about "vp9" alone comes as this one, or without any profile if it
        // also names a size and a rate.
        (7, 0 | 13) => Some(Code::Vp9),
        // Main and Main 10. A file that the receiver opens by itself is always called Main.
        (8, 21 | 22) => Some(Code::Hevc),
        // Amazon's player names no profile. It asks its description of the TV what may come.
        (8, 0) if cfg!(amazon) => Some(Code::Hevc),
        DOLBY_VISION if dolby_vision => Some(Code::Hevc),
        _ => None,
    }
}

/// The receiver makes up a level for the plain name "vp9" from the size and the rate in a question:
/// 5.1 for everything with more than 1088 rows and 30 pictures per second. The decoder manages that
/// in 1440p. `plays_smoothly` gets the same question with its numbers next, and says no to 4K. An app
/// that names this level by itself and no rate hears yes, too, and has to try.
const VP9_LEVEL: i32 = 51;

/// Whether the decoder can play a movie of this level. A question without one has 0. Apps ask for
/// this before they choose a stream.
pub(crate) fn supports_video(codec: i32, profile: i32, level: i32) -> bool {
    reaches((codec, profile), level, has_dolby_vision())
}

fn reaches(stream: Stream, level: i32, dolby_vision: bool) -> bool {
    let highest = code(stream, dolby_vision).map(|code| match code {
        _ if stream == DOLBY_VISION => DOLBY_VISION_LEVEL,
        Code::Vp9 => VP9_LEVEL,
        _ => code.level(),
    });
    highest.is_some_and(|highest| (0..=highest).contains(&level))
}

/// Whether the decoder keeps up with so many pictures of this size in a second. A level says less:
/// the names of many VP9 streams have none.
pub(super) fn plays_smoothly(codec: i32, profile: i32, size: [i32; 2], rate: f64) -> bool {
    keeps_up((codec, profile), size, rate, has_dolby_vision())
}

fn keeps_up(stream: Stream, size: [i32; 2], rate: f64, dolby_vision: bool) -> bool {
    let [Ok(width), Ok(height)] = size.map(u16::try_from) else {
        return false;
    };
    let most = code(stream, dolby_vision).and_then(|code| code.rate([width, height]));
    let most = most.map(|most| match stream {
        DOLBY_VISION => most.min(limits::DOLBY_VISION),
        _ => most,
    });
    most.is_some_and(|most| (0.0..=f64::from(most)).contains(&rate))
}

unsafe extern "C" fn picture_config(this: This, config: This) -> bool {
    let _alone = alone();
    // SAFETY: VideoDecoder::SetConfig takes a live VideoConfig.
    let Some(c) = (unsafe { config.cast::<video::Config>().as_ref() }) else {
        return false;
    };
    let Some(code) = code((c.codec, c.profile), has_dolby_vision()) else {
        say(&format!(
            "no film in code {} of profile {}",
            c.codec, c.profile
        ));
        return false;
    };
    let Some(is_protected) = protected::is_protected(c).filter(|_| c.additional.is_null()) else {
        say(&format!(
            "no film of scheme {} in code {}",
            c.encryption, c.codec
        ));
        return false;
    };
    // SAFETY: the vector belongs to that configuration and is read only here.
    let extra = unsafe { c.extra.read() };
    let Some(video) = extra.and_then(|extra| video::Video::open(code, extra)) else {
        say(&format!(
            "no film in code {} with this description",
            c.codec
        ));
        return false;
    };
    let video = video.protected(is_protected);
    // SAFETY: this table is only used for a live video decoder.
    unsafe { decoder(this) }
        .session
        .borrow_mut()
        .describe(video)
}

unsafe extern "C" fn multiplier(this: This, value: f32) -> bool {
    let _alone = alone();
    // SAFETY: a call on a live audio decoder.
    unsafe { decoder(this) }.session.borrow_mut().volume(value)
}
unsafe extern "C" fn delay(this: This) -> Delay {
    let _alone = alone();
    // SAFETY: a call on a live audio decoder.
    unsafe { decoder(this) }.session.borrow_mut().delay()
}
unsafe extern "C" fn statistics(this: This, out: *mut u64) {
    let _alone = alone();
    // SAFETY: the receiver provides one word for audio or three for video.
    unsafe {
        let d = decoder(this);
        let values = d.session.borrow().statistics(d.track);
        let count = if d.track == Track::Sound { 1 } else { 3 };
        out.copy_from_nonoverlapping(values.as_ptr(), count);
    }
}

static AUDIO: Table<Audio> = Table {
    offset: 0,
    kind: 0,
    calls: Audio {
        set_delegate,
        push,
        end,
        free: crate::keep,
        set_config: sound_config,
        set_volume: multiplier,
        delay,
        statistics,
    },
};
static VIDEO: Table<Video> = Table {
    offset: 0,
    kind: 0,
    calls: Video {
        set_delegate,
        push,
        end,
        free: crate::keep,
        set_config: picture_config,
        statistics,
    },
};

unsafe extern "C" fn audio(this: This) -> This {
    let _alone = alone();
    // SAFETY: the backend is alive during each of the calls below.
    unsafe { owner(this) }.decoder(Track::Sound)
}
unsafe extern "C" fn video(this: This) -> This {
    let _alone = alone();
    // SAFETY: see audio.
    unsafe { owner(this) }.decoder(Track::Picture)
}
unsafe extern "C" fn initialize(this: This) -> bool {
    let _alone = alone();
    // SAFETY: see audio.
    let backend = unsafe { owner(this) };
    backend.initialized = backend.session.borrow().available();
    backend.initialized
}
/// A control can be queued behind a picture even if no subsequent push
/// or clock query arrives to flush it. Keep the same task runner alive.
fn control(session: &Rc<RefCell<Session>>, change: impl FnOnce(&mut Session) -> bool) -> bool {
    if !change(&mut session.borrow_mut()) {
        return false;
    }
    if !schedule(session) {
        session.borrow_mut().stop();
        return false;
    }
    true
}

unsafe extern "C" fn start(this: This, pts: i64) -> bool {
    let _alone = alone();
    // SAFETY: see audio.
    let backend = unsafe { owner(this) };
    backend.initialized && control(&backend.session, |s| s.start(pts))
}
unsafe extern "C" fn stop(this: This) {
    let _alone = alone();
    // SAFETY: see audio.
    unsafe { owner(this) }.session.borrow_mut().let_go();
}
unsafe extern "C" fn pause(this: This) -> bool {
    let _alone = alone();
    // SAFETY: see audio.
    control(&unsafe { owner(this) }.session, |s| s.pause(true))
}
unsafe extern "C" fn resume(this: This) -> bool {
    let _alone = alone();
    // SAFETY: see audio.
    control(&unsafe { owner(this) }.session, |s| s.pause(false))
}
unsafe extern "C" fn now(this: This) -> i64 {
    let _alone = alone();
    // SAFETY: see audio.
    unsafe { owner(this) }.session.borrow_mut().now()
}
unsafe extern "C" fn rate(_: This, value: f32) -> bool {
    // The audio player runs at a fixed sample rate. A different speed would
    // put the picture and sound on different clocks.
    value == 1.0
}

static BACKEND: Table<Backend> = Table {
    offset: 0,
    kind: 0,
    calls: Backend {
        end,
        free: free::<Backend, Owner>,
        audio,
        video,
        initialize,
        start,
        stop,
        pause,
        resume,
        now,
        set_rate: rate,
    },
};
