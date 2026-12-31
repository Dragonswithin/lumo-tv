// SPDX-License-Identifier: GPL-2.0-or-later
//! The maker's `libplayready2tee.so` and the calls of it that start and end PlayReady, and, with
//! `Reader`, the two that open pictures.
//!
//! What they are, their order and their sizes were read from the calls of the TV's Netflix program,
//! see `docs/netflix-extra.md` in `lumo-tv-vizio`. An answer below zero is a failure.
use crate::licence::{Calls, Sessions, Usual};
use std::ffi::{CStr, CString, c_char, c_void};
use std::io::{Error, Result};

/// `DRM_CONST_STRING`: letters of two bytes and their number.
#[repr(C)]
pub struct Text {
    letters: *const u16,
    length: u32,
}

/// The sizes that the program uses: the library's own state, its room to work and its list of
/// taken back certificates.
const CONTEXT: usize = 0x46498;
const ROOM: usize = 0x19820;
const REVOCATIONS: usize = 30720;

pub type Credential = unsafe extern "C" fn(u32, *mut u8, *mut u32, u32) -> i32;

/// The bytes of the block whose first word is `KIND`, and of the counter block, as the program
/// has them. Nobody here reads what the library leaves in them.
const BLOCK: usize = 0x43c;
const COUNTER: usize = 24;
/// The word that the program passes. What it means is not known.
const KIND: u32 = 30;

/// The two calls that open the pictures of an order. Both answer below zero for a failure.
pub struct Reader {
    /// The context of the key with this name, which a licence has brought into this process.
    pub query: unsafe extern "C" fn(*mut *mut c_void, *const u8, u32) -> i32,
    /// Open in place what the list at `*list` has next, with that context. It has no output.
    pub decrypt: unsafe extern "C" fn(*mut c_void, *mut u8, *const u32, *mut u32, u32) -> i32,
}

impl Reader {
    /// Have the next order of the list at `list` opened with the key of `name`. The answer is 0 or
    /// the library's number for what went wrong.
    ///
    /// # Safety
    /// The fields are the maker's functions or keep their contract, PlayReady is started, and
    /// `list` came from whoever owns that memory.
    pub unsafe fn open(&self, list: u32, name: &[u8]) -> u32 {
        /// What a key without a context answers.
        const NO_CONTEXT: u32 = 0x8000_4005;
        let mut context = std::ptr::null_mut();
        // SAFETY: the name has so many bytes.
        let result = unsafe { (self.query)(&mut context, name.as_ptr(), name.len() as u32) };
        if result < 0 {
            return result as u32;
        }
        if context.is_null() {
            return NO_CONTEXT;
        }
        // Zeros, and aligned for anything.
        let mut counter = [0u64; COUNTER / 8];
        let mut block = [0u32; BLOCK / 4];
        block[0] = KIND;
        let counter = counter.as_mut_ptr().cast();
        // SAFETY: the blocks have the sizes of the program's, and live until the call returns.
        let result = unsafe { (self.decrypt)(context, counter, &list, block.as_mut_ptr(), 0) };
        result.min(0) as u32
    }
}

/// The functions by the maker's names.
pub struct Maker {
    pub register: unsafe extern "C" fn(Credential),
    pub platform_initialize: unsafe extern "C" fn(*const c_void) -> i32,
    pub initialize:
        unsafe extern "C" fn(*mut c_void, *const c_void, *mut u8, u32, *const Text) -> i32,
    pub revocations: unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> i32,
    pub uninitialize: unsafe extern "C" fn(*mut c_void),
    pub platform_uninitialize: unsafe extern "C" fn() -> i32,
    /// `g_dstrDrmPath`: the folder that has the library's `keyfile.dat`.
    pub folder: *mut Text,
    library: *mut c_void,
}

impl Maker {
    /// Load the library and find what is used of it.
    pub fn open(name: &CStr) -> Result<Self> {
        // SAFETY: the name ends with a 0, and the library is the maker's.
        let library = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW) };
        if library.is_null() {
            // SAFETY: after a failure this is a text or 0.
            let why = unsafe {
                let why = libc::dlerror();
                (!why.is_null()).then(|| CStr::from_ptr(why).to_string_lossy())
            };
            return Err(Error::other(why.unwrap_or("no library".into())));
        }
        let find = |name: &str| find(library, name);
        macro_rules! function {
            ($name:literal) => {
                // SAFETY: the function of this name takes and answers what its field says.
                unsafe { std::mem::transmute_copy(&find($name)?) }
            };
        }
        Ok(Self {
            register: function!("Oem_RegisterGetSetCredentialFunc"),
            platform_initialize: function!("Drm_Platform_Initialize"),
            initialize: function!("Drm_Initialize"),
            revocations: function!("Drm_Revocation_SetBuffer"),
            uninitialize: function!("Drm_Uninitialize"),
            platform_uninitialize: function!("Drm_Platform_Uninitialize"),
            folder: find("g_dstrDrmPath")?.cast(),
            library,
        })
    }

    /// The calls that the program makes itself, of the same library.
    pub fn calls(&self) -> Result<Calls> {
        macro_rules! function {
            ($name:literal) => {
                // SAFETY: the function of this name takes and answers what its field says.
                unsafe { std::mem::transmute_copy(&find(self.library, $name)?) }
            };
        }
        Ok(Calls {
            reinitialize: function!("Drm_Reinitialize"),
            property: function!("Drm_Content_SetProperty"),
            challenge: function!("Drm_LicenseAcq_GenerateChallenge_Netflix"),
            response: function!("Drm_LicenseAcq_ProcessResponse_Netflix"),
            bind: function!("Drm_Reader_Bind_Netflix"),
            commit: function!("Drm_Reader_Commit"),
            query: function!("Drm_Reader_QueryDecryptContext"),
            unbind: function!("Drm_Reader_Unbind"),
            usual: Usual {
                key: function!("Drm_Content_GetProperty"),
                challenge: function!("Drm_LicenseAcq_GenerateChallenge"),
                response: function!("Drm_LicenseAcq_ProcessResponse"),
                bind: function!("Drm_Reader_Bind"),
            },
            sessions: Sessions {
                limit: function!("Drm_LicenseAcq_GetLdlSessionsLimit_Netflix"),
                cancel: function!("Drm_LicenseAcq_CancelChallenge_Netflix"),
                delete: function!("Drm_StoreMgmt_DeleteLicenses"),
                clean: function!("Drm_StoreMgmt_CleanupStore"),
                has_stops: function!("Drm_SupportSecureStop"),
                turn_stops: function!("Drm_TurnSecureStop"),
                stop_ids: function!("Drm_GetSecureStopIds"),
                stop: function!("Drm_GetSecureStop"),
                commit_stop: function!("Drm_CommitSecureStop"),
                reset_stops: function!("Drm_ResetSecureStops"),
                version: self.version(),
            },
        })
    }

    /// The text that the library has under this name. Without it the program shows no version.
    fn version(&self) -> &'static [u16] {
        const LONGEST: u32 = 64;
        let Ok(place) = find(self.library, "g_dstrReqTagPlayReadyClientVersionData") else {
            return &[];
        };
        // SAFETY: a text of the library, which is never unloaded.
        unsafe {
            let text = &*place.cast::<Text>();
            match text.letters.is_null() || text.length > LONGEST {
                true => &[],
                false => std::slice::from_raw_parts(text.letters, text.length as usize),
            }
        }
    }

    /// The calls that open pictures, of the same library.
    pub fn reader(&self) -> Result<Reader> {
        // SAFETY: the functions of these names take and answer what the fields say.
        unsafe {
            Ok(Reader {
                query: std::mem::transmute_copy(&find(
                    self.library,
                    "Drm_Reader_QueryDecryptContext",
                )?),
                decrypt: std::mem::transmute_copy(&find(self.library, "Drm_Reader_DecryptOpaque")?),
            })
        }
    }

    /// Start PlayReady with its files in `folder`, which ends with a slash, and end it again.
    /// `say` gets each step and its answer. The result is whether all of them went well.
    ///
    /// # Safety
    /// The fields are the maker's functions, or functions that keep their contract.
    pub unsafe fn start_and_end(
        &self,
        folder: &str,
        credential: Credential,
        say: &mut dyn FnMut(&str, i32),
    ) -> bool {
        // SAFETY: as this function's.
        unsafe { self.run(folder, credential, say, &mut |_| {}) }
    }

    /// As `start_and_end`, and call `work` in between with the library's state if the start went
    /// well.
    ///
    /// # Safety
    /// As `start_and_end`.
    pub unsafe fn run(
        &self,
        folder: &str,
        credential: Credential,
        say: &mut dyn FnMut(&str, i32),
        work: &mut dyn FnMut(*mut c_void),
    ) -> bool {
        let letters: Vec<u16> = folder.encode_utf16().chain([0]).collect();
        let store: Vec<u16> = format!("{folder}drmstore")
            .encode_utf16()
            .chain([0])
            .collect();
        let text = |letters: &[u16]| Text {
            letters: letters.as_ptr(),
            length: letters.len() as u32 - 1,
        };
        // Aligned for anything that the library keeps in them.
        let mut context = vec![0u64; CONTEXT.div_ceil(8)];
        let mut room = vec![0u64; ROOM / 8];
        let mut revocations = vec![0u64; REVOCATIONS / 8];
        let context = context.as_mut_ptr().cast::<c_void>();
        let store = text(&store);
        let mut good = true;
        // SAFETY: the memory has the sizes that the library is told, and lives until the end.
        unsafe {
            self.folder.write(text(&letters));
            (self.register)(credential);
            let result = (self.platform_initialize)(std::ptr::null());
            say("platform initialize", result);
            if result < 0 {
                return false;
            }
            let room = room.as_mut_ptr().cast();
            let result = (self.initialize)(context, std::ptr::null(), room, ROOM as u32, &store);
            say("initialize", result);
            good &= result >= 0;
            if result >= 0 {
                let list = revocations.as_mut_ptr().cast();
                let result = (self.revocations)(context, list, REVOCATIONS as u32);
                say("revocation buffer", result);
                good &= result >= 0;
                if good {
                    work(context);
                }
                (self.uninitialize)(context);
                say("uninitialize", 0);
            }
            let result = (self.platform_uninitialize)();
            say("platform uninitialize", result);
            good && result >= 0
        }
    }
}

/// `name` in the open library.
fn find(library: *mut c_void, name: &str) -> Result<*mut c_void> {
    let name = CString::new(name)?;
    // SAFETY: the library stays open.
    let found = unsafe { libc::dlsym(library, name.as_ptr().cast::<c_char>()) };
    if found.is_null() {
        return Err(Error::other(format!("the library has no {name:?}")));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn note(call: &str) {
        CALLS.with_borrow_mut(|calls| calls.push(call.into()));
    }

    unsafe extern "C" fn register(_: Credential) {
        note("register");
    }
    unsafe extern "C" fn platform(_: *const c_void) -> i32 {
        note("platform");
        0
    }
    unsafe extern "C" fn initialize(
        context: *mut c_void,
        _: *const c_void,
        room: *mut u8,
        length: u32,
        store: *const Text,
    ) -> i32 {
        // SAFETY: the sizes are those of this test's caller.
        unsafe {
            context.cast::<u8>().write_bytes(1, CONTEXT);
            room.write_bytes(1, length as usize);
            let store = &*store;
            let letters = std::slice::from_raw_parts(store.letters, store.length as usize);
            note(&String::from_utf16_lossy(letters));
        }
        -1
    }
    unsafe extern "C" fn revocations(_: *mut c_void, _: *mut u8, _: u32) -> i32 {
        note("revocations");
        0
    }
    unsafe extern "C" fn uninitialize(_: *mut c_void) {
        note("uninitialize");
    }
    unsafe extern "C" fn end() -> i32 {
        note("end");
        0
    }
    unsafe extern "C" fn credential(_: u32, _: *mut u8, _: *mut u32, _: u32) -> i32 {
        -1
    }

    #[test]
    fn a_failed_start_is_ended_and_nothing_else_is_called() {
        let mut folder = Text {
            letters: std::ptr::null(),
            length: 0,
        };
        let maker = Maker {
            register,
            platform_initialize: platform,
            initialize,
            revocations,
            uninitialize,
            platform_uninitialize: end,
            folder: &raw mut folder,
            library: std::ptr::null_mut(),
        };
        let mut said = Vec::new();
        // SAFETY: the functions above keep the contract.
        let good = unsafe {
            maker.start_and_end("/data/drm/", credential, &mut |step, result| {
                said.push((step.to_string(), result))
            })
        };
        assert!(!good);
        assert_eq!(folder.length, 10);
        let calls = CALLS.take();
        assert_eq!(calls, ["register", "platform", "/data/drm/drmstore", "end"]);
        assert_eq!(said[1], ("initialize".to_string(), -1));
    }
}
