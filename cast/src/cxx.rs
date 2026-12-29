// SPDX-License-Identifier: GPL-2.0-or-later
//! What an object, a table of functions and a text of C++ look like to Google's receiver.
//!
//! The receiver was built with clang and libc++ for 32-bit ARM. An object begins with the address of
//! its table. The table has the virtual functions in the order of the header, and a destructor takes
//! two entries: `end` ends the object, `free` also gives its memory back.
use std::ffi::c_void;

pub type This = *mut c_void;

/// What stands before the functions in a table of C++: an offset and the type. The receiver was
/// built without type information and reads neither.
#[repr(C)]
pub struct Table<T> {
    pub offset: usize,
    pub kind: usize,
    pub calls: T,
}

/// An object as C++ sees it: first the address of its functions, then its own data.
#[repr(C)]
pub struct Object<T: 'static, D> {
    pub calls: &'static T,
    pub data: D,
}

pub unsafe extern "C" fn end(this: This) -> This {
    this
}
pub unsafe extern "C" fn free<T: 'static, D>(this: This) {
    // SAFETY: only objects from `make` have this entry, and C++ frees each of them once.
    drop(unsafe { Box::from_raw(this.cast::<Object<T, D>>()) });
}
pub fn make<T, D>(calls: &'static T, data: D) -> This {
    Box::into_raw(Box::new(Object { calls, data })).cast()
}

/// A `std::string` of libc++ with 32 bits: a short text is inside, a long one in memory of its own.
#[repr(C)]
pub union Text {
    short: [u8; 12],
    long: [usize; 3],
}

#[cfg(not(test))]
unsafe extern "C" {
    /// `operator new` of the receiver, which later frees the memory with its own `operator delete`.
    #[link_name = "_Znwj"]
    pub fn new(size: usize) -> *mut u8;
}

// Host tests have no C++ receiver allocator. Reading the inline
// model and empty serial must not allocate any receiver memory.
#[cfg(test)]
pub(crate) unsafe fn new(_: usize) -> *mut u8 {
    panic!("no receiver allocator during unit tests")
}

#[cfg(test)]
impl Text {
    pub(crate) fn short_bytes(&self) -> &[u8] {
        // SAFETY: Only the inline form is used by these tests. Its first
        // byte is written for either form. Check the tag before the body.
        let first = unsafe { self.short[0] };
        assert_eq!(first & 1, 0);
        // SAFETY: the short constructor initializes all twelve bytes.
        unsafe { &self.short[1..1 + usize::from(first / 2)] }
    }
}

impl Text {
    /// The bytes of a text, or nothing if there are more than so many.
    ///
    /// # Safety
    /// It comes from the receiver, which leaves it alone as long as somebody looks at the bytes.
    pub unsafe fn read(&self, most: usize) -> Option<&[u8]> {
        // SAFETY: the lowest bit of the first byte says which of the two forms this is.
        unsafe {
            let length = usize::from(self.short[0]);
            if length & 1 == 0 {
                return self.short[1..]
                    .get(..length / 2)
                    .filter(|b| b.len() <= most);
            }
            let [_, length, memory] = self.long;
            (length <= most).then(|| std::slice::from_raw_parts(memory as *const u8, length))
        }
    }

    /// Lend the receiver a text for one call that only reads it.
    pub fn lend<R>(bytes: &[u8], call: impl FnOnce(*const Self) -> R) -> R {
        let memory = [bytes, &[0]].concat();
        let size = memory.len().next_multiple_of(2);
        let long = [size | 1, bytes.len(), memory.as_ptr() as usize];
        call(&Self { long })
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        let bytes = text.as_bytes();
        if bytes.len() <= 10 {
            // The first byte is twice the length. An even one says "short".
            let mut short = [0; 12];
            short[0] = (bytes.len() * 2) as u8;
            short[1..=bytes.len()].copy_from_slice(bytes);
            return Text { short };
        }
        // The size of the memory is a multiple of 16 with the lowest bit set, which says "long".
        let size = (bytes.len() + 16) & !15;
        // SAFETY: the memory has room for the text and the 0 after it. `new` never answers 0.
        unsafe {
            let memory = new(size);
            memory.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            memory.add(bytes.len()).write(0);
            Text {
                long: [size | 1, bytes.len(), memory as usize],
            }
        }
    }
}

/// A `std::vector<std::string>`: where it begins, where it ends and where its memory ends.
#[repr(C)]
pub struct List {
    begin: *mut Text,
    end: *mut Text,
    room: *mut Text,
}

impl List {
    /// A list with one text.
    pub fn of(text: &str) -> Self {
        // SAFETY: the memory has room for exactly one text, and `new` never answers 0.
        unsafe {
            let begin = new(size_of::<Text>()).cast::<Text>();
            begin.write(text.into());
            let end = begin.add(1);
            List {
                begin,
                end,
                room: end,
            }
        }
    }
}
