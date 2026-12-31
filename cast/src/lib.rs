// SPDX-License-Identifier: GPL-2.0-or-later
//! The library through which Google's Cast receiver plays sound and video on the TV.
//!
//! The receiver (`cast_shell`, Cast 1.50, Chrome 84) loads this as `libcast_media_1.0.so` and
//! expects the C++ classes of Chromium's `chromecast/public`. This file has their shape: exported
//! names in the encoding of C++, and one table of functions for each class, see `cxx`. The same
//! file is also `libcast_sys_info_1.0.so`, see `sys_info`, `libcast_auth.so`, see `signature`,
//! `libcast_graphics_1.0.so`, see `graphics`, `libdirectfb-1.4.so.0`, see `directfb`, and
//! `libcast_avsettings_1.0.so`, see `av_settings`. `plane` says where a page has its movie, and
//! `naming` decides which threads go first. `pieces` lets a fast download reach the pages in large
//! pieces.
//!
//! The media thread sends plain samples or compressed frames of sound (AAC, Dolby Digital and Dolby
//! Digital Plus) and compressed pictures (H.264, HEVC, VP9 and VP8) to an isolated player on a
//! private connection. Both continue to the base, which has the TV's own decoders. The player only
//! decodes a movie itself if that refuses it, and only H.264.
//! The receiver calls a decoder from one thread only, and the volume from any.
mod av_settings;
mod cxx;
mod directfb;
mod frames;
mod graphics;
mod licence;
mod media;
mod naming;
mod old_libc;
mod pieces;
mod plane;
mod sealed;
mod signature;
mod straight;
mod sys_info;

use cxx::This;
use std::sync::Mutex;

/// This program opens no window of its own, see `directfb`.
const WINDOW_MORE: &[(usize, directfb::Call)] = &[];

fn say(text: &str) {
    eprintln!("lumo-cast: {text}");
}

/// For objects that stay until the end of the program.
unsafe extern "C" fn keep(_: This) {}

#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib10InitializeERKNSt3__16vectorINS2_12basic_stringIcNS2_11char_traitsIcEENS2_9allocatorIcEEEENS7_IS9_EEEE")]
extern "C" fn media_initialize(_: This) {
    signature::keep();
    media::keep();
    licence::keep();
    say("ready");
}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib8FinalizeEv")]
extern "C" fn media_finalize() {}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib26CreateMediaPipelineBackendERKNS0_25MediaPipelineDeviceParamsE")]
unsafe extern "C" fn create_backend(params: This) -> This {
    // SAFETY: the receiver supplies a MediaPipelineDeviceParams for this call.
    unsafe { media::create(params) }
}
/// An optional function of the receiver. See `media::decryptor` for why this library has it.
#[unsafe(export_name = "_ZN10chromecast5media20MediaPipelineBackend20CreateAudioDecryptorENS0_16EncryptionSchemeEPNS_10TaskRunnerE")]
extern "C" fn create_audio_decryptor(scheme: i32, runner: This) -> This {
    media::decryptor::create(scheme, runner)
}
// The chip's clock has steps of 0.1 percent, too coarse to follow another device, and they do not
// reach the sound. So the receiver has to live with the plain rate.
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
extern "C" fn plays_video(codec: i32, profile: i32, level: i32) -> bool {
    media::supports_video(codec, profile, level)
}
/// An optional function. Without it, the receiver tells a page nothing about size and rate together.
#[unsafe(export_name = "_ZN10chromecast5media22MediaCapabilitiesShlib20CanPlayVideoSmoothlyENS0_10VideoCodecENS0_12VideoProfileEiid")]
extern "C" fn plays_smoothly(codec: i32, profile: i32, w: i32, h: i32, rate: f64) -> bool {
    media::plays_smoothly(codec, profile, [w, h], rate)
}
#[unsafe(export_name = "_ZN10chromecast5media22MediaCapabilitiesShlib22IsSupportedAudioConfigERKNS0_11AudioConfigE")]
unsafe extern "C" fn plays_audio(config: *const [i32; 2]) -> bool {
    // SAFETY: an AudioConfig begins with the number of the stream and that of the codec.
    match unsafe { *config }[1] {
        // AAC, MP3, plain samples in both byte orders and Vorbis. The receiver decodes them itself and
        // hands over plain samples, except for most AAC, see `Audio::open`. It asks about Opus and
        // FLAC as if they were plain samples.
        1..=5 => true,
        // Dolby Digital Plus and Dolby Digital, always for the TV's decoder.
        7 | 8 => true,
        _ => false,
    }
}

/// Volume and mute for each of the receiver's four kinds of sound, and who wants to hear of changes.
struct Volume {
    level: [f32; 4],
    muted: [bool; 4],
    limit: [f32; 4],
    observers: Vec<usize>,
}
static VOLUME: Mutex<Volume> = Mutex::new(Volume {
    // Normal media comes first. Pass it at the same level as other TV
    // sources so the TV or sound bar controls the listening volume. A
    // sender can still turn it down independently.
    level: [1.0, 0.5, 0.5, 0.5],
    muted: [false; 4],
    limit: [1.0; 4],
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
    if !level.is_finite() {
        return;
    }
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
extern "C" fn set_limit(of: i32, level: f32) {
    if level.is_finite() {
        VOLUME.lock().unwrap().limit[kind(of)] = level.clamp(0.0, 1.0);
    }
}

fn gain(of: i32) -> f32 {
    let v = VOLUME.lock().unwrap();
    let i = kind(of);
    let level = v.level[i].min(v.limit[i]);
    if v.muted[i] || level <= 0.0 {
        0.0
    } else {
        10.0_f32.powf(to_decibels(level) / 20.0)
    }
}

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
