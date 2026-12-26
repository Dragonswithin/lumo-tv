// SPDX-License-Identifier: GPL-2.0-or-later
//! `lumo-cast-sign KEY`: sign for Google's Cast receiver, and do nothing else.
//!
//! A phone only trusts a receiver that proves to be a real one. The TV's key for that is wrapped,
//! and only the sealed part of the chip can open it and sign with it. The maker's library asks the
//! chip, and for this it has to reach all of the chip's registers. So it runs here, in a process
//! that has no network, and not in the receiver.
//!
//! `lumo-cast` starts this program without rights and in a space of its own, see its `signer`. The
//! connection to the receiver is the standard input, and nobody else has the other end. One message
//! is one hash. The answer is the signature, or an empty message if there is none. KEY is the file
//! with the wrapped key. The receiver has no say in which key it is.
//!
//! The library needs the TV's C library, so this program is built like the receiver's library and
//! brings its own first step, `_start`.
#![no_main]

#[path = "../old_libc.rs"]
mod old_libc;

use std::ffi::{CStr, c_char, c_int, c_void};

/// The maker's library, apart from the receiver's libraries, which have one of the same name.
const LIBRARY: &CStr = c"/cast/chip/libcast_auth.so";
const CONNECTION: c_int = 0;
/// The longest hash with its description. Anything longer is no hash.
const LONGEST: usize = 64;
/// An RSA key of 2048 bits.
const SIGNATURE: usize = 256;

// The kernel leaves the number of arguments and then the arguments on the stack.
std::arch::global_asm!(
    ".globl _start",
    ".type _start, %function",
    ".arm",
    "_start:",
    "mov fp, #0",
    "mov lr, #0",
    "ldr r1, [sp], #4",
    "mov r2, sp",
    "push {{r2}}",
    "push {{r0}}",
    "mov r3, #0",
    "push {{r3}}",
    "ldr r0, 2f",
    "1: add r0, pc, r0",
    "bl __libc_start_main",
    "udf #0",
    "2: .word lumo_main - (1b + 8)",
);

/// Each of these returns 0 if it worked.
struct Chip {
    wake: extern "C" fn() -> c_int,
    initialize: extern "C" fn() -> c_int,
    sign: unsafe extern "C" fn(*const u8, usize, *const u8, usize, *mut u8, usize) -> c_int,
    is_ready: bool,
}

impl Chip {
    fn open() -> Option<Self> {
        // SAFETY: the library is the maker's, and its functions have these types.
        unsafe {
            let library = libc::dlopen(LIBRARY.as_ptr(), libc::RTLD_NOW);
            if library.is_null() {
                let why = libc::dlerror();
                if !why.is_null() {
                    eprintln!("lumo-cast-sign: {}", CStr::from_ptr(why).to_string_lossy());
                }
                return None;
            }
            let find = |name: &CStr| {
                let found = libc::dlsym(library, name.as_ptr());
                (!found.is_null()).then_some(found)
            };
            Some(Self {
                wake: std::mem::transmute::<*mut c_void, extern "C" fn() -> c_int>(find(
                    c"Capis_WakeUpIfResumeMode",
                )?),
                initialize: std::mem::transmute::<*mut c_void, extern "C" fn() -> c_int>(find(
                    c"Capis_Initialize",
                )?),
                sign: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(
                        *const u8,
                        usize,
                        *const u8,
                        usize,
                        *mut u8,
                        usize,
                    ) -> c_int,
                >(find(c"Capis_UnwrapRsaKey_SignHash")?),
                is_ready: false,
            })
        }
    }

    /// The chip wants to be woken before each question, and to be made ready once.
    fn sign(&mut self, key: &[u8], hash: &[u8]) -> Option<[u8; SIGNATURE]> {
        if (self.wake)() != 0 {
            return None;
        }
        if !self.is_ready {
            self.is_ready = (self.initialize)() == 0;
        }
        if !self.is_ready {
            return None;
        }
        let mut out = [0; SIGNATURE];
        // SAFETY: the library reads and writes only within these lengths.
        let result = unsafe {
            (self.sign)(
                key.as_ptr(),
                key.len(),
                hash.as_ptr(),
                hash.len(),
                out.as_mut_ptr(),
                out.len(),
            )
        };
        (result == 0).then_some(out)
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn lumo_main(count: c_int, words: *const *const c_char) -> c_int {
    // SAFETY: the C library passes `count` texts.
    let key = (count == 2).then(|| unsafe { CStr::from_ptr(*words.add(1)) });
    let key = key.and_then(|path| path.to_str().ok());
    let key = match key.map(std::fs::read) {
        Some(Ok(key)) => key,
        other => {
            eprintln!("lumo-cast-sign: no key: {other:?}");
            return 1;
        }
    };
    let Some(mut chip) = Chip::open() else {
        return 1;
    };
    // One byte more than a hash can have shows a message that is too long.
    let mut hash = [0; LONGEST + 1];
    loop {
        // SAFETY: the kernel writes only within the length that it gets.
        let got = unsafe { libc::recv(CONNECTION, hash.as_mut_ptr().cast(), hash.len(), 0) };
        let signature = match usize::try_from(got) {
            // The receiver is gone.
            Ok(0) | Err(_) => return 0,
            Ok(length) if length <= LONGEST => chip.sign(&key, &hash[..length]),
            Ok(_) => None,
        };
        let answer = signature.as_ref().map_or(&[][..], |signature| signature);
        // SAFETY: the kernel only reads the answer.
        unsafe {
            libc::send(
                CONNECTION,
                answer.as_ptr().cast(),
                answer.len(),
                libc::MSG_NOSIGNAL,
            )
        };
    }
}
