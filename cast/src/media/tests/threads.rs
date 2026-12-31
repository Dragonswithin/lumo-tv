// SPDX-License-Identifier: GPL-2.0-or-later
//! The two ways of a packet of sound when the browser takes them on two threads, as Chrome 72 does.
//!
//! The test holds `alone` while its packet waits, so that no other test's decoder comes by.
use super::super::alone::alone;
use super::super::decryptor::{self, Decryptor, Delegate as Hears, Passed, take, waiting};
use super::*;

type Listener = Object<Hears, Vec<bool>>;

unsafe extern "C" fn can_go_on(_: This, _: i32) {
    panic!("no packet has to wait");
}
unsafe extern "C" fn is_done(this: This, success: bool) {
    unsafe { (*this.cast::<Listener>()).data.push(success) };
}
static HEARS: Hears = Hears { can_go_on, is_done };

#[test]
fn what_one_thread_opens_another_finds() {
    let _alone = alone();
    let bytes = *b"a clear packet";
    let object = decryptor::create(0) as usize;
    let at = bytes.as_ptr() as usize;
    std::thread::scope(|threads| {
        threads.spawn(move || {
            let object = object as This;
            let calls = unsafe { &**object.cast::<*const Decryptor>() };
            let mut listener = Listener {
                calls: &HEARS,
                data: Vec::new(),
            };
            let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, 14) };
            unsafe {
                (calls.set_delegate)(object, ptr(&mut listener));
                let buffer = ptr(&mut Packet::new(5, bytes));
                assert_eq!((calls.push)(object, buffer, null_mut()), SUCCESS);
            }
            assert_eq!(listener.data, [true]);
        });
    });
    assert!(waiting());
    assert_eq!(take((at, bytes.len(), 5)), Passed::Checked(None));
    assert!(!waiting());
    unsafe { ((**(object as This).cast::<*const Decryptor>()).free)(object as This) };
}
