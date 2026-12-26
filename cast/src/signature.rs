// SPDX-License-Identifier: GPL-2.0-or-later
//! The receiver's question for a signature of the TV, passed on to `lumo-cast-sign`.
//!
//! The receiver loads `libcast_auth.so` and calls its one function `SignHash`. The maker's library
//! of that name works on the registers of the chip itself. This one has nothing but a connection
//! to the process that does, so the receiver needs no device for it.
//!
//! One message goes out with the hash, and one comes back: the signature, or an empty one for no.
use crate::cxx::{This, new};
use crate::say;
use std::ffi::c_void;
use std::sync::Mutex;

/// The number under which `lumo-cast` hands the connection to the receiver.
const SIGNER: i32 = 3;
/// An RSA key of 2048 bits.
const SIGNATURE: usize = 256;
/// The chip needs well under a second. Without a limit a fault there would stop the receiver.
const PATIENCE: libc::timeval = libc::timeval {
    tv_sec: 10,
    tv_usec: 0,
};

/// `std::vector<uint8_t>` of libc++.
#[repr(C)]
struct Bytes {
    begin: *mut u8,
    end: *mut u8,
    room: *mut u8,
}

unsafe extern "C" {
    /// `operator delete`, the end of what `cxx::new` makes.
    #[link_name = "_ZdlPv"]
    fn delete(memory: *mut c_void);
}

/// Keep the connection away from programs that the receiver starts, such as those for its pages.
pub fn keep() {
    // SAFETY: the call changes one flag of a file, or fails if there is no such file.
    unsafe { libc::fcntl(SIGNER, libc::F_SETFD, libc::FD_CLOEXEC) };
}

/// The key is wrapped for the chip, and `lumo-cast-sign` has the same one.
#[unsafe(no_mangle)]
unsafe extern "C" fn SignHash(_key: This, hash: *const Bytes, signature: *mut Bytes) -> bool {
    // SAFETY: the receiver passes a vector that stays the same during the call.
    let hash = unsafe {
        let Bytes { begin, end, .. } = *hash;
        if begin.is_null() {
            return false;
        }
        std::slice::from_raw_parts(begin, end as usize - begin as usize)
    };
    let Some(signed) = ask(hash) else {
        say("there is no signature");
        return false;
    };
    // SAFETY: the vector belongs to the receiver, and nobody else has it during the call.
    unsafe {
        let out = &mut *signature;
        if (out.room as usize) - (out.begin as usize) < SIGNATURE {
            delete(out.begin.cast());
            out.begin = new(SIGNATURE);
            out.room = out.begin.add(SIGNATURE);
        }
        out.begin
            .copy_from_nonoverlapping(signed.as_ptr(), SIGNATURE);
        out.end = out.begin.add(SIGNATURE);
    }
    true
}

fn ask(hash: &[u8]) -> Option<[u8; SIGNATURE]> {
    /// One question at a time, because the answers have no names.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().ok()?;
    let mut answer = [0; SIGNATURE];
    let limit = PATIENCE;
    // SAFETY: the kernel reads and writes only within the lengths that it gets.
    let got = unsafe {
        let size = size_of::<libc::timeval>() as libc::socklen_t;
        libc::setsockopt(
            SIGNER,
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&raw const limit).cast(),
            size,
        );
        libc::send(SIGNER, hash.as_ptr().cast(), hash.len(), libc::MSG_NOSIGNAL);
        libc::recv(SIGNER, answer.as_mut_ptr().cast(), SIGNATURE, 0)
    };
    if got < 0 {
        // A late answer must not become the one to the next question. So this was the last one,
        // until the next start. SAFETY: the call ends the connection.
        unsafe { libc::shutdown(SIGNER, libc::SHUT_RDWR) };
    }
    (got == SIGNATURE as isize).then_some(answer)
}
