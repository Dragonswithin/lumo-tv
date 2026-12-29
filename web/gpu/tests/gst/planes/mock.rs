// SPDX-License-Identifier: GPL-2.0-or-later
// Host-only stand-in, injected into the private Rust unit-test copy.
use std::fs::File;
use std::io::Result;
use std::marker::PhantomData;
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::Mutex;

pub type Call = (u32, Vec<u32>);
static CALLS: Mutex<Vec<Call>> = Mutex::new(Vec::new());
pub fn calls() -> Vec<Call> {
    std::mem::take(&mut *CALLS.lock().unwrap())
}

pub struct Request<T>(u32, PhantomData<T>);
impl<T> Request<T> {
    // Same constructor signature as the real driver, with no device access.
    pub const unsafe fn new(number: u32) -> Self {
        Self(number, PhantomData)
    }
}

pub struct Driver(File);
impl Driver {
    pub fn open(path: &str) -> Result<Self> {
        assert_eq!(path, concat!(env!("TMPDIR"), "/audioguest/display"));
        Ok(Self(File::options().read(true).write(true).open(path)?))
    }

    pub fn send<const N: usize>(&self, r: &Request<[u32; N]>, words: &mut [u32; N]) -> Result<i32> {
        assert!(matches!(r.0, 0x4631..=0x4633 | 0x4670));
        if matches!(r.0, 0x4631 | 0x4633) {
            let (width, height) = match (words[0], std::env::var("MOVIE_HEIGHT").as_deref()) {
                (1, Ok("720")) => (1280, 720),
                (1, Ok("1080")) | (2, _) => (1920, 1080),
                _ => panic!("unexpected test layer or size"),
            };
            if r.0 == 0x4631 {
                assert_eq!(&words[3..7], &[width * 4, 32, width, height]);
                assert_eq!(words[2], words[14]);
            } else {
                assert_eq!(&words[2..7], &[1, width, height, 32, width * 4]);
                assert_eq!(words[1], words[7]);
            }
        }
        CALLS.lock().unwrap().push((r.0, words.to_vec()));
        Ok(0)
    }
}

impl AsFd for Driver {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

pub fn board_matches() -> bool {
    true
}
