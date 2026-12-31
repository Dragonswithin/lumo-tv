// SPDX-License-Identifier: GPL-2.0-or-later
//! The library through which the TV's own browser plays sound and video, for the streaming apps.
//!
//! The browser, Chrome 72, asks its `libchromium_media_1.0.so` for the classes of Chromium's open
//! headers in `chromecast/public`, like the Cast receiver does. So this is the receiver's `cast/src/media.rs`
//! with `chrome_72` set, and `plane`, which says where a page has its film. Both send sound and
//! compressed pictures to the base on the connection `lumo_line::cast::media::SOCKET`, which the
//! launcher has to open. Without it no film plays.
//!
//! Exported are the six functions that this browser cannot start without, and two for protected sound. It does without all the
//! others of the receiver's `lib.rs`, among them those for the volume: what a page chooses reaches the
//! decoder by itself, and the rest is the TV's.
//!
//! Protected films go the way of the receiver's: encrypted to the base, which has each packet opened
//! in the queue of the TV's decoder, see `cast/src/media/protected.rs`. Without the process of
//! `licence` this library says no to them.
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
/// The connection to the process with the sealed part of the chip. `lumo-streaming` opens it, and
/// the library beside this one asks over it for the browser's Widevine part.
mod licence {
    use lumo_line::cast::seal::{SOCKET, is_connection};

    /// Whether that process is there. Without it no protected film can play.
    pub fn is_ready() -> bool {
        let mut state = libc::pollfd {
            fd: SOCKET,
            events: 0,
            revents: 0,
        };
        // Without a question for events, the kernel only tells whether the other end is gone.
        // SAFETY: it reads and writes this one entry.
        is_connection(SOCKET) && unsafe { libc::poll(&mut state, 1, 0) } == 0
    }

    /// Keep the connection away from the programs that the browser starts.
    pub fn keep() {
        // SAFETY: the call changes one flag of a file, or fails if there is no such file.
        unsafe { libc::fcntl(SOCKET, libc::F_SETFD, libc::FD_CLOEXEC) };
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
    licence::keep();
}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib8FinalizeEv")]
extern "C" fn finalize() {}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib26CreateMediaPipelineBackendERKNS0_25MediaPipelineDeviceParamsE")]
unsafe extern "C" fn create_backend(params: This) -> This {
    // SAFETY: the browser supplies a MediaPipelineDeviceParams for this call.
    unsafe { media::create(params) }
}
/// Protected sound goes to `media::decryptor`, which the browser only uses if the decoder says
/// that it cannot take the sound encrypted. It does not ask whether this function is there.
#[unsafe(export_name = "_ZN10chromecast5media20MediaPipelineBackend12AudioDecoder18RequiresDecryptionEv")]
extern "C" fn requires_decryption() -> bool {
    true
}
#[unsafe(export_name = "_ZN10chromecast5media20MediaPipelineBackend20CreateAudioDecryptorERKNS0_16EncryptionSchemeEPNS_10TaskRunnerE")]
unsafe extern "C" fn create_audio_decryptor(scheme: *const i32, _: This) -> This {
    // SAFETY: an EncryptionScheme begins with the number of its cipher.
    media::decryptor::create(unsafe { *scheme })
}
#[unsafe(export_name = "_ZN10chromecast5media22MediaCapabilitiesShlib22IsSupportedVideoConfigENS0_10VideoCodecENS0_12VideoProfileEi")]
extern "C" fn plays_video(codec: i32, profile: i32, level: i32) -> bool {
    media::supports_video(codec, profile, level)
}
#[unsafe(export_name = "_ZN10chromecast5media22MediaCapabilitiesShlib22IsSupportedAudioConfigERKNS0_11AudioConfigE")]
unsafe extern "C" fn plays_audio(config: *const [i32; 2]) -> bool {
    // SAFETY: an AudioConfig begins with the number of the stream and that of the codec.
    let codec = unsafe { *config }[1];
    // AAC, MP3, plain samples, Dolby Digital Plus and Dolby Digital. What this library does not take cannot
    // play, because the browser may not decode it, see `BROWSER_DECODES` in `cast/src/media/audio.rs`.
    matches!(codec, 1..=3 | 7 | 8)
}
