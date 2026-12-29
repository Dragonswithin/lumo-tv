// SPDX-License-Identifier: GPL-2.0-or-later
// base/src/dual.rs
#[cfg(test)]
mod staged_movie {
    use super::Publisher;
    use lumo_line::web::{Frame, Message};
    use std::io::{Read, repeat};

    const VIDEO: &[u8] = b"LWV1\x02\0\x02\0\0\0\x10\x20\x30\x40\x80\x80";
    const PAINT: &[u8] = b"LWO2\x01\0\0\0\0\0\0\0\0\0\0\x80";
    const CLEAR: &[u8] = b"LWO1\0\0\0\0";

    fn page() -> Frame {
        Frame::read(b"LWE1".as_slice().chain(repeat(0))).unwrap()
    }

    fn next(last: &Frame, bytes: &[u8], serial: u32) -> Frame {
        let Message::Picture(frame) = Message::following(bytes, Some(last)).unwrap() else {
            panic!("expected a picture")
        };
        assert_eq!(frame.staged_sample(), None);
        frame.numbered(serial)
    }

    #[test]
    fn first_paints_keep_the_exact_movie_ordinal() {
        let mut source = Publisher::default();
        let first = next(&page(), VIDEO, 2);
        let paint = next(&first, PAINT, 3);
        assert!(source.receive(paint.stage_movie(None)).is_err());
        let mut held = paint.stage_movie(Some(&first));
        for serial in 4..=5 {
            held = next(&held, PAINT, serial).stage_movie(Some(&held));
        }
        assert_eq!(held.staged_sample(), Some(2));
        let lower = source.receive(held.clone()).unwrap();
        assert_eq!(lower.serial(), 2);
        assert!(lower.app_controls().is_none());
        assert_eq!(source.since, Some(2));
        assert_eq!(source.latest.as_ref().unwrap().serial(), 5);
        assert!(source.receive(first).is_err());
        assert!(source.receive(held.clone().numbered(6)).is_err());
        let later = source.receive(next(&held, PAINT, 6)).unwrap();
        assert_eq!(later, lower);
        assert_eq!(later.serial(), 2);
    }

    #[test]
    fn a_new_sample_can_inherit_a_held_paint_or_a_clear() {
        let mut source = Publisher::default();
        let first = next(&page(), VIDEO, 2);
        let paint = next(&first, PAINT, 3).stage_movie(Some(&first));
        let movie = next(&paint, VIDEO, 4).stage_movie(Some(&paint));
        assert_eq!(source.receive(movie.clone()).unwrap().serial(), 4);
        assert_eq!(source.since, Some(4));
        assert!(source.receive(paint).is_err());
        let second = next(&movie, VIDEO, 5);
        let hidden = next(&second, CLEAR, 6).stage_movie(Some(&second));
        let lower = source.receive(hidden.clone()).unwrap();
        assert_eq!(lower.serial(), 5);
        assert_eq!(source.since, None);
        assert!(source.receive(hidden).is_err());
    }

    #[test]
    fn stale_paints_cannot_cross_a_seek_or_a_page() {
        let mut source = Publisher::default();
        let first = next(&page(), VIDEO, 2);
        let paint = next(&first, PAINT, 3);
        source.receive(first).unwrap();
        source.receive(paint.clone()).unwrap();
        let mut seek = next(&paint, VIDEO, 4);
        seek.begin_segment().unwrap();
        let fresh = next(&seek, PAINT, 5);
        assert!(source.receive(fresh.stage_movie(Some(&paint))).is_err());
        let held = fresh.stage_movie(Some(&seek));
        assert!(source.receive(held.clone().numbered(3)).is_err());
        assert_eq!(source.receive(held.clone()).unwrap().serial(), 4);
        assert_eq!(source.since, Some(4));
        let mut later = next(&held, VIDEO, 6);
        later.begin_segment().unwrap();
        source.receive(later.stage_movie(Some(&held))).unwrap();
        assert_eq!(source.since, None);
        let other = next(&page(), VIDEO, 7);
        let wrong = next(&other, PAINT, 8).stage_movie(Some(&other));
        assert!(source.receive(wrong).is_err());
        assert_eq!(source.latest.unwrap().serial(), 6);
    }
}

// base/src/media_visit/timeline.rs
#[cfg(test)]
mod staged_movie_timeline {
    use super::*;
    use std::io::{Read, repeat};

    #[test]
    fn only_the_withheld_clone_has_a_marker_and_flush_discards_it() {
        let mut t = Timeline::new(7);
        let page = Frame::read(b"LWE1".as_slice().chain(repeat(0))).unwrap();
        let video = b"LWV1\x02\0\x02\0\0\0\x10\x20\x30\x40\x80\x80";
        let Message::Picture(mut first) =
            Message::following(video.as_slice(), Some(&page)).unwrap()
        else {
            panic!("expected a sample")
        };
        t.serial = 2;
        t.first = Some(2);
        assert!(t.stage(&mut first));
        let clear = b"LWO1\0\0\0\0";
        let Message::Picture(mut paint) =
            Message::following(clear.as_slice(), Some(&first)).unwrap()
        else {
            panic!("expected a control replacement")
        };
        t.count().unwrap();
        assert!(t.stage(&mut paint));
        assert_eq!(paint.serial(), 3);
        assert_eq!(paint.staged_sample(), None);
        assert_eq!(t.staged.as_ref().unwrap().staged_sample(), Some(2));
        assert!(t.release().is_none());
        t.flush(1, Instant::now()).unwrap();
        assert!(t.staged.is_none());
    }
}
