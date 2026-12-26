// SPDX-License-Identifier: GPL-2.0-or-later
//! The library through which Google's Cast receiver plays sound and video on the TV.
//!
//! The receiver (`cast_shell`, Cast 1.50, Chrome 84) loads this as `libcast_media_1.0.so` and
//! expects the C++ classes of Chromium's `chromecast/public`. This file has their shape: exported
//! names in the encoding of C++, and one table of functions for each class, see `cxx`. The same
//! file is also `libcast_sys_info_1.0.so`, see `sys_info`, `libcast_auth.so`, see `signature`,
//! `libcast_graphics_1.0.so`, see `graphics`, and `libdirectfb-1.4.so.0`, see `directfb`.
//!
//! First version: it takes sound and video and plays nothing, and the volume changes no
//! speaker. The receiver calls a decoder from one thread only, and the volume from any.
mod cxx;
mod directfb;
mod frames;
mod graphics;
mod old_libc;
mod signature;
mod sys_info;

use cxx::{Object, Table, This, end, free, make};
use std::ffi::c_void;
use std::sync::Mutex;

fn say(text: &str) {
    eprintln!("lumo-cast: {text}");
}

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

#[repr(C)]
struct Plane {
    end: unsafe extern "C" fn(This) -> This,
    free: unsafe extern "C" fn(This),
    set_geometry: unsafe extern "C" fn(This, *const [f32; 4], i32),
}

unsafe extern "C" fn set_delegate(_: This, _: This) {}
unsafe extern "C" fn push(_: This, _: This) -> i32 {
    SUCCESS
}
unsafe extern "C" fn accept(_: This, _: This) -> bool {
    true
}
unsafe extern "C" fn accept_number(_: This, _: f32) -> bool {
    true
}
unsafe extern "C" fn no_delay(_: This) -> Delay {
    Delay {
        delay: 0,
        at: i64::MIN,
    }
}
unsafe extern "C" fn audio_statistics(_: This, out: *mut u64) {
    // SAFETY: the receiver gives a place for one number.
    unsafe { *out = 0 };
}
unsafe extern "C" fn video_statistics(_: This, out: *mut u64) {
    // SAFETY: the receiver gives a place for three numbers.
    unsafe { out.cast::<[u64; 3]>().write([0; 3]) };
}

static AUDIO: Table<Audio> = Table {
    offset: 0,
    kind: 0,
    calls: Audio {
        set_delegate,
        push,
        end,
        free: free::<Audio, ()>,
        set_config: accept,
        set_volume: accept_number,
        delay: no_delay,
        statistics: audio_statistics,
    },
};
static VIDEO: Table<Video> = Table {
    offset: 0,
    kind: 0,
    calls: Video {
        set_delegate,
        push,
        end,
        free: free::<Video, ()>,
        set_config: accept,
        statistics: video_statistics,
    },
};

unsafe extern "C" fn audio(_: This) -> This {
    say("audio decoder");
    make(&AUDIO.calls, ())
}
unsafe extern "C" fn video(_: This) -> This {
    say("video decoder");
    make(&VIDEO.calls, ())
}
unsafe extern "C" fn yes(_: This) -> bool {
    true
}
unsafe extern "C" fn start(_: This, _: i64) -> bool {
    true
}
unsafe extern "C" fn stop(_: This) {}
unsafe extern "C" fn now(_: This) -> i64 {
    i64::MIN
}

static BACKEND: Table<Backend> = Table {
    offset: 0,
    kind: 0,
    calls: Backend {
        end,
        free: free::<Backend, ()>,
        audio,
        video,
        initialize: yes,
        start,
        stop,
        pause: yes,
        resume: yes,
        now,
        set_rate: accept_number,
    },
};

unsafe extern "C" fn keep(_: This) {}
unsafe extern "C" fn set_geometry(_: This, area: *const [f32; 4], turn: i32) {
    // SAFETY: the receiver gives the four numbers of a RectF.
    say(&format!("video at {:?}, turn {turn}", unsafe { *area }));
}
static PLANE: Table<Plane> = Table {
    offset: 0,
    kind: 0,
    calls: Plane {
        end,
        free: keep,
        set_geometry,
    },
};
static THE_PLANE: Object<Plane, ()> = Object {
    calls: &PLANE.calls,
    data: (),
};

#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib10InitializeERKNSt3__16vectorINS2_12basic_stringIcNS2_11char_traitsIcEENS2_9allocatorIcEEEENS7_IS9_EEEE")]
extern "C" fn media_initialize(_: This) {
    signature::keep();
    say("ready");
}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib8FinalizeEv")]
extern "C" fn media_finalize() {}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib13GetVideoPlaneEv")]
extern "C" fn video_plane() -> *const c_void {
    (&raw const THE_PLANE).cast()
}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib26CreateMediaPipelineBackendERKNS0_25MediaPipelineDeviceParamsE")]
extern "C" fn create_backend(_: This) -> This {
    say("player");
    make(&BACKEND.calls, ())
}
// The TV's clock cannot be tuned from here, so the receiver has to live with the plain rate.
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib17GetMediaClockRateEv")]
extern "C" fn clock_rate() -> f64 {
    0.0
}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib23MediaClockRatePrecisionEv")]
extern "C" fn clock_precision() -> f64 {
    0.0
}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib19MediaClockRateRangeEPdS2_")]
unsafe extern "C" fn clock_range(low: *mut f64, high: *mut f64) {
    // SAFETY: the receiver gives two places for numbers.
    unsafe { (*low, *high) = (0.0, 1.0) };
}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib17SetMediaClockRateEd")]
extern "C" fn set_clock_rate(_: f64) -> bool {
    false
}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib28SupportsMediaClockRateChangeEv")]
extern "C" fn clock_can_change() -> bool {
    false
}

#[unsafe(export_name = "_ZN10chromecast5media22MediaCapabilitiesShlib22IsSupportedVideoConfigENS0_10VideoCodecENS0_12VideoProfileEi")]
extern "C" fn plays_video(codec: i32, _profile: i32, _level: i32) -> bool {
    const H264: i32 = 1;
    codec == H264
}
#[unsafe(export_name = "_ZN10chromecast5media22MediaCapabilitiesShlib22IsSupportedAudioConfigERKNS0_11AudioConfigE")]
unsafe extern "C" fn plays_audio(config: *const [i32; 2]) -> bool {
    const AAC_TO_PCM: std::ops::RangeInclusive<i32> = 1..=3;
    // SAFETY: an AudioConfig begins with the number of the stream and that of the codec.
    AAC_TO_PCM.contains(&unsafe { *config }[1])
}

/// Volume and mute for each of the receiver's four kinds of sound, and who wants to hear of changes.
struct Volume {
    level: [f32; 4],
    muted: [bool; 4],
    observers: Vec<usize>,
}
static VOLUME: Mutex<Volume> = Mutex::new(Volume {
    level: [0.5; 4],
    muted: [false; 4],
    observers: Vec::new(),
});

#[repr(C)]
struct Observer {
    volume: unsafe extern "C" fn(This, i32, i32, f32),
    mute: unsafe extern "C" fn(This, i32, i32, bool),
}
/// Changes the volume and then tells the observers, which may ask for it again at once.
fn change(set: impl FnOnce(&mut Volume), tell: impl Fn(This, &Observer)) {
    let mut volume = VOLUME.lock().unwrap();
    set(&mut volume);
    let observers = volume.observers.clone();
    drop(volume);
    for observer in observers {
        // SAFETY: an observer is a C++ object that stays until it is taken off the list.
        unsafe { tell(observer as This, &**(observer as *const *const Observer)) };
    }
}
fn kind(number: i32) -> usize {
    usize::try_from(number).unwrap_or(0).min(3)
}

#[unsafe(export_name = "_ZN10chromecast5media13VolumeControl10InitializeERKNSt3__16vectorINS2_12basic_stringIcNS2_11char_traitsIcEENS2_9allocatorIcEEEENS7_IS9_EEEE")]
extern "C" fn volume_initialize(_: This) {}
#[unsafe(export_name = "_ZN10chromecast5media13VolumeControl8FinalizeEv")]
extern "C" fn volume_finalize() {}
#[unsafe(export_name = "_ZN10chromecast5media13VolumeControl17AddVolumeObserverEPNS0_14VolumeObserverE")]
extern "C" fn add_observer(observer: This) {
    VOLUME.lock().unwrap().observers.push(observer as usize);
}
#[unsafe(export_name = "_ZN10chromecast5media13VolumeControl20RemoveVolumeObserverEPNS0_14VolumeObserverE")]
extern "C" fn remove_observer(observer: This) {
    VOLUME
        .lock()
        .unwrap()
        .observers
        .retain(|other| *other != observer as usize);
}
#[unsafe(export_name = "_ZN10chromecast5media13VolumeControl9GetVolumeENS0_16AudioContentTypeE")]
extern "C" fn volume(of: i32) -> f32 {
    VOLUME.lock().unwrap().level[kind(of)]
}
#[unsafe(export_name = "_ZN10chromecast5media13VolumeControl9SetVolumeENS0_18VolumeChangeSourceENS0_16AudioContentTypeEf")]
extern "C" fn set_volume(source: i32, of: i32, level: f32) {
    let level = level.clamp(0.0, 1.0);
    // SAFETY: the entry belongs to this observer.
    change(
        |v| v.level[kind(of)] = level,
        |this, o| unsafe { (o.volume)(this, source, of, level) },
    );
}
#[unsafe(export_name = "_ZN10chromecast5media13VolumeControl7IsMutedENS0_16AudioContentTypeE")]
extern "C" fn is_muted(of: i32) -> bool {
    VOLUME.lock().unwrap().muted[kind(of)]
}
#[unsafe(export_name = "_ZN10chromecast5media13VolumeControl8SetMutedENS0_18VolumeChangeSourceENS0_16AudioContentTypeEb")]
extern "C" fn set_muted(source: i32, of: i32, muted: bool) {
    // SAFETY: the entry belongs to this observer.
    change(
        |v| v.muted[kind(of)] = muted,
        |this, o| unsafe { (o.mute)(this, source, of, muted) },
    );
}
#[unsafe(export_name = "_ZN10chromecast5media13VolumeControl14SetOutputLimitENS0_16AudioContentTypeEf")]
extern "C" fn set_limit(_: i32, _: f32) {}

/// The receiver counts from 0 to 1. Even steps in decibels sound even, and 60 dB below full is
/// silence in a living room.
const RANGE: f32 = 60.0;
#[unsafe(export_name = "_ZN10chromecast5media13VolumeControl12VolumeToDbFSEf")]
extern "C" fn to_decibels(volume: f32) -> f32 {
    (volume.clamp(0.0, 1.0) - 1.0) * RANGE
}
#[unsafe(export_name = "_ZN10chromecast5media13VolumeControl12DbFSToVolumeEf")]
extern "C" fn from_decibels(level: f32) -> f32 {
    (level / RANGE + 1.0).clamp(0.0, 1.0)
}
