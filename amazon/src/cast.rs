// SPDX-License-Identifier: GPL-2.0-or-later
//! The Cast media library that Amazon's media pipeline plays through, `libcast_media_1.0.so`: the four
//! functions of it that the pipeline names, and `cast/src/media.rs` behind them, which sends pictures and
//! sound to Base. It is the same code that the Cast receiver has, with `amazon` set:
//!
//! - Pictures and sound come sealed, with PlayReady's number for the key system. The pipeline never says
//!   beforehand that a film is a protected one, so each one is taken for that if `lumo-playready` is
//!   there.
//! - The sound brings its seal along with each packet, as the pictures do.
//! - The page asks for the time from another thread than the one that plays, see `cast/src/media/alone.rs`.
//!
//! The connection to Base is `lumo_line::cast::media::SOCKET`, which `streaming/src/amazon.rs` opens.
//! Without it no film plays.

/// One module, so that each file finds its own parts.
#[path = "../../cast/src"]
pub mod shared {
    pub mod cxx;
    pub mod frames;
    pub mod media;
    #[cfg(target_arch = "arm")]
    mod old_libc;
}
use lumo_line::streaming::AMAZON_LOG;
use shared::cxx::This;
use shared::media;

/// What the shared modules ask the receiver's other parts, which are in another library here.
pub mod av_settings {
    /// The server gets no word about HDR, so nobody asks for it yet.
    pub fn has_dolby_vision() -> bool {
        false
    }
}

pub mod directfb {
    /// Nobody reads it. The page is drawn by another process.
    pub static HEAVY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
}
pub mod graphics {
    /// Nobody reads it. A film that the TV's decoder refuses does not play here.
    pub static COMPOSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
}

/// The connection to `lumo-playready`, see `playready`.
pub mod licence {
    use crate::playready::FILE;
    use std::sync::atomic::Ordering::Relaxed;

    /// Whether that process is there. Without it no protected film can play.
    pub fn is_ready() -> bool {
        let mut state = libc::pollfd {
            fd: FILE.load(Relaxed),
            events: 0,
            revents: 0,
        };
        // Without a question for events, the kernel only tells whether the other end is gone, or that
        // there is no such file.
        // SAFETY: it reads and writes this one entry.
        unsafe { libc::poll(&mut state, 1, 0) == 0 }
    }
}

pub fn gain(_: i32) -> f32 {
    1.0
}

/// A line for the launcher's messages. It must never have a key, a licence or anything of a page.
pub fn say(text: &str) {
    let line = format!("lumo-streaming: Prime Video: {text}\n");
    // SAFETY: the kernel only reads the line. Without that file nothing happens.
    unsafe { libc::write(AMAZON_LOG, line.as_ptr().cast(), line.len()) };
}

/// For objects that stay until the end of the program.
pub unsafe extern "C" fn keep(_: This) {}

#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib10InitializeERKNSt3__16vectorINS2_12basic_stringIcNS2_11char_traitsIcEENS2_9allocatorIcEEEENS7_IS9_EEEE")]
extern "C" fn initialize(_: This) {
    media::keep();
    // SAFETY: the call changes one flag of a file, or fails if there is no such file.
    unsafe { libc::fcntl(AMAZON_LOG, libc::F_SETFD, libc::FD_CLOEXEC) };
}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib8FinalizeEv")]
extern "C" fn finalize() {}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib26CreateMediaPipelineBackendERKNS0_25MediaPipelineDeviceParamsE")]
unsafe extern "C" fn create_backend(params: This) -> This {
    // SAFETY: the pipeline supplies a MediaPipelineDeviceParams for this call.
    unsafe { media::create(params) }
}
#[unsafe(export_name = "_ZN10chromecast5media19SetMediaMinLogLevelEi")]
extern "C" fn log_level(_: i32) {}
