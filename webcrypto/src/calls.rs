// SPDX-License-Identifier: GPL-2.0-or-later
//! The 18 functions that the Netflix program takes from four libraries of the maker, under their
//! names. Those that only open and close something for the chip answer here, because the helper has
//! opened it. The others go through `client`. What each takes was learned from how the program calls
//! it.
use crate::client::{Client, Connection, FILE};
use crate::wire::{FAILED, OK, ORDER};
use std::ffi::c_void;
use std::os::fd::{FromRawFd, OwnedFd};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// A handle that is not 0, for what only the helper has.
const HANDLE: usize = 1;

fn client() -> Option<MutexGuard<'static, Client<Connection>>> {
    static CLIENT: OnceLock<Mutex<Client<Connection>>> = OnceLock::new();
    // SAFETY: the launcher leaves the connection at this number, and nothing else in the program uses it.
    let client = CLIENT.get_or_init(|| {
        unsafe { libc::fcntl(FILE, libc::F_SETFD, libc::FD_CLOEXEC) };
        Mutex::new(Client::new(Connection(unsafe {
            OwnedFd::from_raw_fd(FILE)
        })))
    });
    client.lock().ok()
}

// libllad. A channel needs both handles, and gets nothing from them here.
#[unsafe(no_mangle)]
extern "C" fn llad_open(_name: *const u8) -> usize {
    HANDLE
}
#[unsafe(no_mangle)]
extern "C" fn llad_close(_llad: usize) {}
#[unsafe(no_mangle)]
extern "C" fn gbus_open(_llad: usize) -> usize {
    HANDLE
}
#[unsafe(no_mangle)]
extern "C" fn gbus_close(_gbus: usize) {}

// libarmorgate.
#[unsafe(no_mangle)]
extern "C" fn armorgate_open() -> i32 {
    FILE
}
#[unsafe(no_mangle)]
extern "C" fn armorgate_close(_file: i32) -> i32 {
    0
}
#[unsafe(no_mangle)]
extern "C" fn armorgate_register_notifier(_notifier: *const c_void) -> i32 {
    0
}
#[unsafe(no_mangle)]
extern "C" fn armorgate_unregister_notifier(_notifier: *const c_void) -> i32 {
    0
}
/// The program has read its file into memory and names it. The helper reads the same file itself.
#[unsafe(no_mangle)]
extern "C" fn armorgate_authenticate_and_load_xtask(
    _file: i32,
    _address: u32,
    _length: u32,
    slot: u32,
) -> u32 {
    client().map_or(FAILED, |mut client| client.load(slot))
}
#[unsafe(no_mangle)]
extern "C" fn armorgate_unload_xtask(_file: i32, slot: u32) -> u32 {
    client().map_or(FAILED, |mut client| client.unload(slot))
}

// librmchannel. A channel's handle is its number and one, so that none is 0.
#[unsafe(no_mangle)]
extern "C" fn channel_lookup(_gbus: usize, number: u32) -> usize {
    number as usize + 1
}
#[unsafe(no_mangle)]
unsafe extern "C" fn channel_send_command(
    _gbus: usize,
    channel: usize,
    order: *const [u32; ORDER],
    length: u32,
) -> u32 {
    if order.is_null() || length as usize != size_of::<[u32; ORDER]>() {
        return FAILED;
    }
    // SAFETY: the program says so many bytes are there.
    let order = unsafe { order.read_unaligned() };
    let number = channel.wrapping_sub(1) as u32;
    client().map_or(FAILED, |mut client| client.send(number, order))
}
#[unsafe(no_mangle)]
unsafe extern "C" fn channel_get_command(
    _gbus: usize,
    channel: usize,
    reply: *mut [u32; ORDER],
    length: u32,
) -> u32 {
    if reply.is_null() || length as usize != size_of::<[u32; ORDER]>() {
        return FAILED;
    }
    let number = channel.wrapping_sub(1) as u32;
    let (result, words) = client().map_or((FAILED, [0; ORDER]), |mut client| client.get(number));
    if result == OK {
        // SAFETY: the program has room for so many bytes.
        unsafe { reply.write_unaligned(words) };
    }
    result
}

// libCPUComm, the memory that the chip can see.
#[unsafe(no_mangle)]
extern "C" fn Trid_Util_CPUComm_Init() -> i32 {
    0
}
#[unsafe(no_mangle)]
extern "C" fn Trid_Util_CPUComm_DeInit() -> i32 {
    0
}
#[unsafe(no_mangle)]
extern "C" fn Trid_Util_CPUComm_Malloc(length: usize) -> *mut u8 {
    let memory = client().and_then(|mut client| client.malloc(length));
    memory.unwrap_or(std::ptr::null_mut())
}
#[unsafe(no_mangle)]
extern "C" fn Trid_Util_CPUComm_Free(memory: *const u8) {
    if let Some(mut client) = client() {
        client.free(memory);
    }
}
#[unsafe(no_mangle)]
extern "C" fn Trid_Util_CPUComm_Convert2PhyAddr(memory: *const u8) -> u32 {
    client().map_or(0, |client| client.address(memory))
}
