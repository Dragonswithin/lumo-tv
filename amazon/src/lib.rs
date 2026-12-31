// SPDX-License-Identifier: GPL-2.0-or-later
//! What stands in for the maker's libraries around Amazon's server, `amazonHawaiiServer`, in its
//! sealed space, see `streaming/src/amazon.rs`. The server, its player, its media pipeline and the
//! library that describes the TV to it are the TV's and unchanged. This one file is shown under the
//! name of every library of the maker's that stands for hardware, copy protection or a service of the
//! TV. It has the 22 names that are taken from them, learned with `tools/amazon_try` in
//! `lumo-tv-vizio`.
//!
//! What the server can learn here: the model's name from `LUMO_MODEL`. **It gets no address of a
//! network card**, see `Tplf_NET_Init`. Everything about pictures and protection is refused, so no film
//! plays yet.
#![allow(non_snake_case)]
use std::ffi::{CStr, c_char};

/// What a call of the maker's answers if it did not work.
const NO: i32 = -1;
const OK: i32 = 0;
/// The room that the TV's description has for the model's name, with its end.
const MODEL_ROOM: usize = 72;

macro_rules! answers {
    ($answer:expr; $($name:ident),* $(,)?) => {
        $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $name() -> i32 {
                $answer
            }
        )*
    };
}

// The maker's library would make the address of the network card into Amazon's device ID. The owner of
// the TV has not allowed that. If only the address is refused, the library leaves the ID's place in the
// memory as it was, and Amazon would get whatever was there. If the service does not start, the library
// writes an empty ID itself and asks nothing more. **Nothing is made up in its place, ever.**
answers!(NO; Tplf_NET_Init);
// So nobody asks these any more, but the library does not load without them.
answers!(OK; Tplf_NET_Exit, Tplf_NET_InstallCallback, Tplf_NET_UnInstallCallback, Dsl_SYS_Init);
answers!(1; Tplf_NET_IsInitializationDone, Tplf_NET_IsConnected);
// No name of an interface, no picture, and no PlayReady for now.
answers!(NO; Tplf_NET_GetActivedIface, Tplf_NET_GetIfaceName, Tplf_VCTRL_Init, Tplf_VCTRL_Exit,
    Tplf_VCTRL_EnableSeamless, Tplf_VCTRL_SetAR, Tplf_SETUP_CrashProcess, amazon_playready_getKID);

/// The address of the network card. See `Tplf_NET_Init` above for why nobody gets it.
#[unsafe(no_mangle)]
pub extern "C" fn Tplf_NET_GetIfaceMacAddress() -> i32 {
    NO
}

/// The kind of connection is not told. The word is set, so that nothing left over is passed on.
///
/// # Safety
/// `kind` is a place for a number or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Tplf_NET_GetActivedIfaceType(_handle: usize, kind: *mut u32) -> i32 {
    if !kind.is_null() {
        // SAFETY: as above.
        unsafe { kind.write(0) };
    }
    NO
}

/// # Safety
/// `name` has `MODEL_ROOM` bytes or is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Dsl_SYS_GetModelName(name: *mut c_char) -> i32 {
    // SAFETY: the launcher sets it, and it ends with a 0.
    let model = unsafe { getenv(c"LUMO_MODEL".as_ptr()) };
    if name.is_null() || model.is_null() {
        return NO;
    }
    // SAFETY: as above.
    let model = unsafe { CStr::from_ptr(model) }.to_bytes_with_nul();
    if model.len() > MODEL_ROOM {
        return NO;
    }
    // SAFETY: there is room for so many bytes.
    unsafe {
        name.cast::<u8>()
            .copy_from_nonoverlapping(model.as_ptr(), model.len())
    };
    OK
}

unsafe extern "C" {
    fn getenv(name: *const c_char) -> *const c_char;
}

// The media pipeline names four functions of the Cast receiver's media library. Nothing plays.
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib10InitializeERKNSt3__16vectorINS2_12basic_stringIcNS2_11char_traitsIcEENS2_9allocatorIcEEEENS7_IS9_EEEE")]
pub extern "C" fn media_initialize() {}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib26CreateMediaPipelineBackendERKNS0_25MediaPipelineDeviceParamsE")]
pub extern "C" fn media_backend() -> usize {
    0
}
#[unsafe(export_name = "_ZN10chromecast5media14CastMediaShlib8FinalizeEv")]
pub extern "C" fn media_finalize() {}
#[unsafe(export_name = "_ZN10chromecast5media19SetMediaMinLogLevelEi")]
pub extern "C" fn media_log_level() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_address_of_a_card_is_ever_given() {
        assert_eq!(Tplf_NET_GetIfaceMacAddress(), NO);
        let mut kind = 7;
        // SAFETY: the place of a number.
        assert_eq!(unsafe { Tplf_NET_GetActivedIfaceType(0, &mut kind) }, NO);
        assert_eq!(kind, 0);
        // Without the launcher's word there is no model either.
        let mut name = [0 as c_char; MODEL_ROOM];
        // SAFETY: room for the longest name.
        assert_eq!(unsafe { Dsl_SYS_GetModelName(name.as_mut_ptr()) }, NO);
    }
}
