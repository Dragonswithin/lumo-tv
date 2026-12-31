// SPDX-License-Identifier: GPL-2.0-or-later
//! What is different in `streaming/media`, the library for Chrome 72: the places of the fields, a thread
//! of its own for pictures and for sound, and no protected films.
use super::*;
use std::mem::offset_of;

#[test]
fn the_structures_have_the_places_of_chrome_72() {
    use audio::Config;
    let places = [
        offset_of!(Config, codec),
        offset_of!(Config, format),
        offset_of!(Config, width),
        offset_of!(Config, channels),
        offset_of!(Config, rate),
    ];
    assert_eq!(places, [4, 8, 12, 16, 20]);
    assert_eq!(offset_of!(Params, runner), 8);
}

#[test]
fn an_encrypted_film_is_refused() {
    let t = Trial::new();
    for encryption in [1, 2] {
        let mut config = video::Config {
            id: 0,
            codec: 1,
            profile: 4,
            additional: null_mut(),
            extra: Bytes::default(),
            encryption,
        };
        assert!(!unsafe { picture_config(t.video, ptr(&mut config)) });
        let mut config = audio::Config {
            id: 0,
            codec: 1,
            format: 6,
            width: 4,
            channels: 2,
            rate: 48_000,
            extra: Bytes::default(),
            encryption,
        };
        assert!(!unsafe { sound_config(t.audio, ptr(&mut config)) });
    }
}

#[test]
fn only_one_thread_is_inside_and_it_can_enter_twice() {
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    static WITHIN: AtomicU32 = AtomicU32::new(0);
    std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| {
                for _ in 0..200 {
                    let _outer = alone();
                    assert_eq!(WITHIN.fetch_add(1, SeqCst), 0);
                    drop(alone());
                    std::thread::yield_now();
                    assert_eq!(WITHIN.fetch_sub(1, SeqCst), 1);
                }
            });
        }
    });
}
