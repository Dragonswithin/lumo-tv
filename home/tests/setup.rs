// SPDX-License-Identifier: GPL-2.0-or-later
use lumo_home::{
    PIXEL_BYTES,
    render::setup_frame,
    setup::{Button, Link, Setup, Step},
};

fn show(setup: &mut Setup) {
    let revision = setup.revision();
    assert!(setup.presented(revision));
    assert!(!setup.presented(revision));
}

#[test]
fn an_existing_grant_skips_enrollment_and_releases_the_rear_buttons() {
    for link in [Link::Wifi, Link::Bluetooth] {
        let mut setup = Setup::paired(link);
        assert_eq!(setup.step(), Step::Complete);
        assert_eq!(setup.choice(), link);
        assert_eq!(setup.selected(), None);
        assert!(!setup.presented(setup.revision()));
        for button in [Button::VolumeUp, Button::VolumeDown, Button::Input] {
            assert!(!setup.press(button));
        }
    }
}

#[test]
fn require_current_selection_and_connection_frames() {
    let mut setup = Setup::default();
    let first = setup.revision();
    assert_eq!(setup.step(), Step::Choose);
    assert_eq!(setup.choice(), Link::Wifi);
    assert_eq!(setup.selected(), None);
    assert!(!setup.press(Button::Input));
    show(&mut setup);
    assert!(setup.press(Button::VolumeDown));
    assert!(!setup.presented(first));
    assert_eq!(setup.choice(), Link::Bluetooth);
    assert!(!setup.press(Button::Input));
    show(&mut setup);
    assert!(setup.press(Button::Input));
    assert!(!setup.press(Button::Input));
    assert_eq!(setup.step(), Step::Connect);
    assert_eq!(setup.selected(), None);
    assert!(!setup.finish(Link::Bluetooth));
    show(&mut setup);
    assert_eq!(setup.selected(), Some(Link::Bluetooth));
    assert!(!setup.finish(Link::Wifi));
}

#[test]
fn changing_links_closes_enrollment_and_pairing_releases_the_buttons() {
    let mut setup = Setup::default();
    show(&mut setup);
    assert!(setup.press(Button::Input));
    show(&mut setup);
    assert_eq!(setup.selected(), Some(Link::Wifi));
    let old = setup.revision();
    assert!(setup.press(Button::VolumeUp));
    assert_eq!(setup.selected(), None);
    assert_eq!(setup.choice(), Link::Bluetooth);
    assert!(!setup.presented(old));
    assert!(!setup.finish(Link::Wifi));
    show(&mut setup);
    assert!(setup.press(Button::VolumeDown));
    show(&mut setup);
    assert!(setup.press(Button::Input));
    show(&mut setup);
    assert!(setup.finish(Link::Wifi));
    assert_eq!(setup.step(), Step::Complete);
    assert_eq!(setup.selected(), None);
    let closed = setup;
    for button in [Button::VolumeUp, Button::VolumeDown, Button::Input] {
        assert!(!setup.press(button));
        assert!(!setup.presented(setup.revision()));
        assert_eq!(setup, closed);
    }
    assert!(setup_frame(setup, None).is_none());
    assert!(setup_frame(setup, Some("1234")).is_none());
}

#[test]
fn show_digits_only_during_an_active_connection() {
    let mut setup = Setup::default();
    assert!(setup_frame(setup, Some("1234")).is_none());
    show(&mut setup);
    setup.press(Button::Input);
    assert!(setup_frame(setup, Some("1234")).is_none());
    show(&mut setup);
    for invalid in ["", "1", "999", "12345", " 888", "abcd", "01\n2", "４"] {
        assert!(setup_frame(setup, Some(invalid)).is_none());
    }
    let mut last = None;
    for pin in [None, Some("0000"), Some("0123"), Some("4567"), Some("8989")] {
        let frame = setup_frame(setup, pin).unwrap();
        assert_eq!(frame.len(), PIXEL_BYTES);
        assert!(frame.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        if let Some(other) = last {
            assert!(frame != other);
        }
        last = Some(frame);
    }
}
