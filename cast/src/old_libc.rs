// SPDX-License-Identifier: GPL-2.0-or-later
//! Functions that Rust's library expects from the C library and that the TV's does not export.
//!
//! The TV has glibc 2.27. Up to 2.32, `stat64` and its relatives were linked into each program and
//! called `__xstat64` and so on, with the version of the structure as the first argument. These
//! do the same.
use std::ffi::{c_char, c_int, c_void};

/// The structure of 32-bit ARM has this version in glibc.
const VERSION: c_int = 3;

unsafe extern "C" {
    fn __fxstat64(version: c_int, file: c_int, out: *mut c_void) -> c_int;
    fn __xstat64(version: c_int, path: *const c_char, out: *mut c_void) -> c_int;
    fn __lxstat64(version: c_int, path: *const c_char, out: *mut c_void) -> c_int;
}

#[unsafe(no_mangle)]
unsafe extern "C" fn fstat64(file: c_int, out: *mut c_void) -> c_int {
    // SAFETY: the caller keeps the contract of fstat64, which is that of this function.
    unsafe { __fxstat64(VERSION, file, out) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn stat64(path: *const c_char, out: *mut c_void) -> c_int {
    // SAFETY: as above.
    unsafe { __xstat64(VERSION, path, out) }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn lstat64(path: *const c_char, out: *mut c_void) -> c_int {
    // SAFETY: as above.
    unsafe { __lxstat64(VERSION, path, out) }
}
