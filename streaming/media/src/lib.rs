// SPDX-License-Identifier: GPL-2.0-or-later
//! The library through which the TV's own browser plays sound and video, for the streaming apps.
//!
//! The browser, Chrome 72, asks its `libchromium_media_1.0.so` for the classes of Chromium's open
//! headers in `chromecast/public`, like the Cast receiver does. So this is the receiver's `cast/src/media.rs`
//! with `chrome_72` set, and `plane`, which says where a page has its film. Both send sound and
//! compressed pictures to the base on the connection `lumo_line::cast::media::SOCKET`, which the
//! launcher has to open. Without it no film plays.
//!
//! Exported are the six functions that this browser cannot start without. It does without all the
//! others of the receiver's `lib.rs`, among them those for the volume: what a page chooses reaches the
//! decoder by itself, and the rest is the TV's.
//!
//! Only films in the clear play so far. `licence::is_ready` says no to all others.
#![allow(dead_code, reason = "the receiver uses more of the shared modules")]
/// One module, so that each file finds its own parts.
#[path = "../../../cast/src"]
mod shared {
    pub mod cxx;
    pub mod frames;
    pub mod media;
    #[cfg(target_arch = "arm")]
    mod old_libc;
    mod plane;
}
use shared::cxx::This;
// The shared files name each other from the root.
use shared::{cxx, frames, media};

/// What the shared modules ask the receiver's other parts, which are in another library here.
mod av_settings {
    /// The pages are as large as the base's: 1920x1080.
    pub fn on_page(area: [f32; 4]) -> [f32; 4] {
        area
    }
    pub fn has_dolby_vision() -> bool {
        false
    }
}
mod directfb {
    /// Nobody reads it. Another library draws the pages of this browser.
    pub static HEAVY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
}
mod graphics {
    /// Nobody reads it. A film that the TV's decoder refuses does not play here.
    pub static COMPOSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
}
mod licence {
    pub fn is_ready() -> bool {
        false
    }
}
fn gain(_: i32) -> f32 {
    1.0
}

fn say(text: &str) {
    eprintln!("lumo-streaming: {text}");
}

/// For objects that stay until the end of the program.
unsafe extern "C" fn keep(_: This) {}

#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib10InitializeERKNSt3__16vectorINS2_12basic_stringIcNS2_11char_traitsIcEENS2_9allocatorIcEEEENS7_IS9_EEEE")]
extern "C" fn initialize(_: This) {
    media::keep();
}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib8FinalizeEv")]
extern "C" fn finalize() {}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib26CreateMediaPipelineBackendERKNS0_25MediaPipelineDeviceParamsE")]
unsafe extern "C" fn create_backend(params: This) -> This {
    // SAFETY: the browser supplies a MediaPipelineDeviceParams for this call.
    unsafe { media::create(params) }
}
#[unsafe(export_name = "_ZN10chromecast5media22MediaCapabilitiesShlib22IsSupportedVideoConfigENS0_10VideoCodecENS0_12VideoProfileEi")]
extern "C" fn plays_video(codec: i32, profile: i32, level: i32) -> bool {
    media::supports_video(codec, profile, level)
}
#[unsafe(export_name = "_ZN10chromecast5media22MediaCapabilitiesShlib22IsSupportedAudioConfigERKNS0_11AudioConfigE")]
unsafe extern "C" fn plays_audio(config: *const [i32; 2]) -> bool {
    // SAFETY: an AudioConfig begins with the number of the stream and that of the codec.
    let codec = unsafe { *config }[1];
    // The same as for the receiver. The browser decodes AAC, MP3, plain samples and Vorbis itself if
    // the TV's decoder does not take them, but not Dolby Digital Plus and Dolby Digital.
    matches!(codec, 1..=5 | 7 | 8)
}
