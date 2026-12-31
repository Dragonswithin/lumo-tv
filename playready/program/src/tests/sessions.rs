// SPDX-License-Identifier: GPL-2.0-or-later
//! Stand-ins for the maker's functions about short licences and secure stops. Each checks what it gets.
//! The tests of `amazon` have them too, where nobody calls them.
use playready_lumo::licence::Sessions;
use std::ffi::c_void;

pub const TOO_SMALL: i32 = 0x8007_007a_u32 as i32;

unsafe extern "C" fn limit(_: *mut c_void, limit: *mut u32) -> i32 {
    // SAFETY, here and below: the caller's places have the sizes of the library's contract.
    unsafe { limit.write(4) };
    0
}
unsafe extern "C" fn cancel(_: *mut c_void, key: *const u8) -> i32 {
    unsafe { i32::from(*key.add(15)) }
}
unsafe extern "C" fn delete(_: *mut c_void, header: *const c_void, count: *mut u32) -> i32 {
    assert!(header.is_null());
    unsafe { count.write(2) };
    0
}
unsafe extern "C" fn clean(
    _: *mut c_void,
    what: u32,
    _: *const c_void,
    _: u32,
    _: *const c_void,
) -> i32 {
    what as i32
}
unsafe extern "C" fn has_stops() -> i32 {
    1
}
unsafe extern "C" fn turn_stops(is_on: u32) -> i32 {
    is_on as i32
}
unsafe extern "C" fn stop_ids(_: *mut c_void, ids: *mut u8, count: *mut u32) -> i32 {
    unsafe {
        ids.write_bytes(6, 16);
        ids.add(16).write_bytes(7, 16);
        count.write(2);
    }
    0
}
unsafe extern "C" fn stop(_: *mut c_void, id: *const u8, stop: *mut u8, length: *mut u16) -> i32 {
    unsafe {
        let room = length.replace(6);
        if room < 6 {
            return TOO_SMALL;
        }
        stop.copy_from_nonoverlapping(b"signed".as_ptr(), 6);
        i32::from(*id)
    }
}
unsafe extern "C" fn commit_stop(_: *mut c_void, id: *const u8) -> i32 {
    unsafe { -i32::from(*id) }
}
unsafe extern "C" fn reset_stops(_: *mut c_void, count: *mut u16) -> i32 {
    unsafe { count.write(3) };
    0
}

/// "2.5"
const VERSION: [u16; 3] = [0x32, 0x2e, 0x35];

pub const SESSIONS: Sessions = Sessions {
    limit,
    cancel,
    delete,
    clean,
    has_stops,
    turn_stops,
    stop_ids,
    stop,
    commit_stop,
    reset_stops,
    version: &VERSION,
};
