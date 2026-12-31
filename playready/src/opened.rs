// SPDX-License-Identifier: GPL-2.0-or-later
//! Which files the maker's libraries ask for, for `playready check` alone.
//!
//! They do so through five functions of the C library. This process is the program that the loader
//! started, so on the TV its functions of the same names are the ones that the libraries get. Each
//! does what the C library's does and, while `on` says so, writes the name of the call, how the file
//! was asked for, its path and the number of the error, or 0. Nothing of what is in a file.
//!
//! `open` goes to the kernel itself, which needs no other function. The other four find the C
//! library's own. All of them leave `errno` as they found it after the call.
use std::ffi::{CStr, c_char, c_int};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static ON: AtomicBool = AtomicBool::new(false);

/// Write the calls from here on.
pub fn on() {
    ON.store(true, Relaxed);
}

/// Say what a call did. `how` are its flags or its mode.
///
/// # Safety
/// `path` ends with a 0 or is null.
unsafe fn note(call: &str, how: &str, path: *const c_char, failed: bool) {
    // SAFETY: the C library has a number for each thread.
    let errno = unsafe { *libc::__errno_location() };
    if ON.load(Relaxed) && !path.is_null() {
        // SAFETY: as this function's.
        let path = unsafe { CStr::from_ptr(path) }.to_bytes();
        let path = str::from_utf8(path).unwrap_or("(no text)");
        let error = if failed { errno } else { 0 };
        crate::sealed::say(format_args!("{call} {how} {path}: {error}"));
    }
    // SAFETY: as above.
    unsafe { *libc::__errno_location() = errno };
}

/// The C library's function of this name, or nothing.
///
/// # Safety
/// `F` is the type of that function.
unsafe fn next<F: Copy>(name: &CStr) -> Option<F> {
    // SAFETY: the name ends with a 0.
    let found = unsafe { libc::dlsym(libc::RTLD_NEXT, name.as_ptr()) };
    // SAFETY: as this function's, and a function has the size of an address.
    (!found.is_null()).then(|| unsafe { std::mem::transmute_copy(&found) })
}

/// `open(2)`. The C library's takes its third word only with some flags. On the TV's processor it
/// arrives the same way, and the kernel ignores it otherwise.
///
/// # Safety
/// As `open`.
#[allow(
    invalid_runtime_symbol_definitions,
    reason = "three words instead of two and `...`, which the TV's calling convention passes alike"
)]
#[cfg_attr(target_arch = "arm", unsafe(no_mangle))]
pub unsafe extern "C" fn open(path: *const c_char, flags: c_int, mode: libc::mode_t) -> c_int {
    // SAFETY: the words are the caller's.
    let file = unsafe { libc::syscall(libc::SYS_openat, libc::AT_FDCWD, path, flags, mode) };
    let mut how = [0; 12];
    let mut rest = &mut how[..];
    let _ = std::io::Write::write_fmt(&mut rest, format_args!("{flags:#x}"));
    let length = 12 - rest.len();
    let how = str::from_utf8(&how[..length]).unwrap_or("?");
    // SAFETY: the path is the caller's.
    unsafe { note("open", how, path, file < 0) };
    file as c_int
}

/// # Safety
/// As `fopen`.
#[cfg_attr(target_arch = "arm", unsafe(no_mangle))]
pub unsafe extern "C" fn fopen(path: *const c_char, mode: *const c_char) -> *mut libc::FILE {
    type Call = unsafe extern "C" fn(*const c_char, *const c_char) -> *mut libc::FILE;
    // SAFETY: this is the type of `fopen`.
    let Some(call) = (unsafe { next::<Call>(c"fopen") }) else {
        return std::ptr::null_mut();
    };
    // SAFETY: the words are the caller's, and both texts end with a 0.
    unsafe {
        let file = call(path, mode);
        let how = (!mode.is_null()).then(|| CStr::from_ptr(mode).to_str().ok());
        note("fopen", how.flatten().unwrap_or("?"), path, file.is_null());
        file
    }
}

/// # Safety
/// As `access`.
#[cfg_attr(target_arch = "arm", unsafe(no_mangle))]
pub unsafe extern "C" fn access(path: *const c_char, mode: c_int) -> c_int {
    type Call = unsafe extern "C" fn(*const c_char, c_int) -> c_int;
    // SAFETY: this is the type of `access`.
    let Some(call) = (unsafe { next::<Call>(c"access") }) else {
        return -1;
    };
    // SAFETY: the words are the caller's.
    unsafe {
        let result = call(path, mode);
        note("access", "", path, result != 0);
        result
    }
}

/// # Safety
/// As `remove`.
#[cfg_attr(target_arch = "arm", unsafe(no_mangle))]
pub unsafe extern "C" fn remove(path: *const c_char) -> c_int {
    type Call = unsafe extern "C" fn(*const c_char) -> c_int;
    // SAFETY: this is the type of `remove`.
    let Some(call) = (unsafe { next::<Call>(c"remove") }) else {
        return -1;
    };
    // SAFETY: the word is the caller's.
    unsafe {
        let result = call(path);
        note("remove", "", path, result != 0);
        result
    }
}

/// # Safety
/// As `rename`.
#[cfg_attr(target_arch = "arm", unsafe(no_mangle))]
pub unsafe extern "C" fn rename(from: *const c_char, to: *const c_char) -> c_int {
    type Call = unsafe extern "C" fn(*const c_char, *const c_char) -> c_int;
    // SAFETY: this is the type of `rename`.
    let Some(call) = (unsafe { next::<Call>(c"rename") }) else {
        return -1;
    };
    // SAFETY: the words are the caller's.
    unsafe {
        let result = call(from, to);
        note("rename from", "", from, result != 0);
        note("rename to", "", to, result != 0);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_call_does_its_work_and_keeps_the_error() {
        let folder = std::env::temp_dir().join(format!("lumo-opened-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = |name: &str| {
            std::ffi::CString::new(folder.join(name).into_os_string().into_encoded_bytes()).unwrap()
        };
        let (one, two) = (path("one"), path("two"));
        // SAFETY: the texts end with a 0.
        unsafe {
            assert_eq!(open(one.as_ptr(), libc::O_RDONLY, 0), -1);
            assert_eq!(*libc::__errno_location(), libc::ENOENT);
            assert!(fopen(one.as_ptr(), c"r".as_ptr()).is_null());
            let file = open(one.as_ptr(), libc::O_WRONLY | libc::O_CREAT, 0o600);
            assert!(file >= 0 && libc::close(file) == 0);
            assert_eq!(access(one.as_ptr(), libc::R_OK), 0);
            assert_eq!(rename(one.as_ptr(), two.as_ptr()), 0);
            let file = fopen(two.as_ptr(), c"r".as_ptr());
            assert!(!file.is_null() && libc::fclose(file) == 0);
            assert_eq!(remove(two.as_ptr()), 0);
            assert_eq!(access(two.as_ptr(), libc::F_OK), -1);
        }
        std::fs::remove_dir(&folder).unwrap();
    }
}
