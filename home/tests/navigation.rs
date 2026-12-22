// SPDX-License-Identifier: GPL-2.0-or-later
use lumo_home::{Choice, Home, Message, Notice, Observation, Page, Reply, port, remote::*, render};
use lumo_manager::Signal;
use serde_json::json;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(8);

fn at(n: u8, seq: u64, id: Option<u64>) -> Message {
    Message::Observe {
        seq,
        id,
        view: Observation::hdmi(n, Signal::Absent),
    }
}
fn key(group: u8, code: u8) -> Message {
    Message::Remote {
        method: "PUT".into(),
        path: KEYS.into(),
        body: json!({
            "KEYLIST":[{"CODESET":group,"CODE":code,"ACTION":"KEYPRESS"}]
        }),
    }
}

fn present(h: &mut Home, t: Instant) {
    let revision = h.screen().revision;
    assert!(!h.screen().ready);
    assert_eq!(h.handle(Message::Presented { revision }, t), Reply::Ready);
    assert!(h.screen().ready);
}

fn open(n: u8, t: Instant) -> Home {
    let mut h = Home::new(TIMEOUT);
    assert_eq!(h.handle(at(n, 1, None), t), Reply::Snapshot);
    assert_eq!(h.handle(key(4, 15), t), Reply::Paint);
    assert_eq!(h.screen().focus, Choice::Hdmi(port(n)));
    present(&mut h, t);
    h
}

fn pending(t: Instant) -> Home {
    let mut h = open(1, t);
    assert_eq!(h.handle(key(3, 7), t), Reply::Paint);
    present(&mut h, t);
    assert_eq!(
        h.handle(key(3, 2), t),
        Reply::Switch {
            id: 1,
            port: port(2)
        }
    );
    h
}

#[test]
fn a_submitted_input_may_settle_after_removal_without_reopening_home() {
    let t = Instant::now();
    for accepted in [false, true] {
        let mut h = pending(t);
        h.release_control();
        assert_eq!(h.screen().page, Page::Closed);
        assert_eq!(h.deadline(), Some(t + TIMEOUT));
        if accepted {
            assert_eq!(
                h.handle(Message::Ack { id: 1, accepted }, t),
                Reply::Waiting
            );
            assert_eq!(h.handle(at(2, 2, Some(1)), t), Reply::Confirmed { id: 1 });
            assert_eq!(h.screen().input, Some(Observation::hdmi(2, Signal::Absent)));
        } else {
            assert_eq!(h.expire(t + TIMEOUT), Some(Reply::Unconfirmed { id: 1 }));
            assert_eq!(h.screen().input, None);
        }
        assert_eq!(h.deadline(), None);
        assert!(h.screen().pending.is_none());
        assert_eq!(h.screen().page, Page::Closed);
        assert_eq!(
            h.handle(
                Message::Ack {
                    id: 1,
                    accepted: true
                },
                t + TIMEOUT
            ),
            Reply::Ignored
        );
    }
}

#[test]
fn every_destination_and_starting_port_with_only_the_handset() {
    let t = Instant::now();
    for start in 1u8..=5 {
        for target in 1u8..=5 {
            let mut h = open(start, t);
            for _ in 0..start.abs_diff(target) {
                assert_eq!(
                    h.handle(key(3, if start > target { 1 } else { 7 }), t),
                    Reply::Paint
                );
                present(&mut h, t);
            }
            if start == target {
                assert_eq!(h.handle(key(3, 2), t), Reply::Closed);
            } else {
                assert_eq!(
                    h.handle(key(3, 2), t),
                    Reply::Switch {
                        id: 1,
                        port: port(target)
                    }
                );
                assert_eq!(
                    h.handle(
                        Message::Ack {
                            id: 1,
                            accepted: true
                        },
                        t
                    ),
                    Reply::Waiting
                );
                assert_eq!(
                    h.handle(at(target, 2, Some(1)), t),
                    Reply::Confirmed { id: 1 }
                );
            }
            assert_eq!(h.screen().page, Page::Closed);
            assert_eq!(
                h.screen().input,
                Some(Observation::hdmi(target, Signal::Absent))
            );
            assert_eq!(h.deadline(), None);
        }
    }
}

#[test]
fn cannot_activate_a_page_before_its_presentation_or_with_a_stale_receipt() {
    let t = Instant::now();
    let mut h = open(5, t);
    let previous = h.screen().revision;
    assert_eq!(h.handle(key(3, 0), t), Reply::Paint);
    assert_eq!(
        h.handle(Message::Presented { revision: previous }, t),
        Reply::Ignored
    );
    assert_eq!(h.handle(key(3, 2), t), Reply::Ignored);
    present(&mut h, t);
    assert_eq!(h.handle(key(3, 2), t), Reply::Paint);
    assert_eq!(h.screen().page, Page::Guide);
    assert!(!h.screen().ready);
    let old = h.screen().revision;
    assert_eq!(h.handle(key(4, 0), t), Reply::Paint);
    assert_eq!(
        h.handle(Message::Presented { revision: old }, t),
        Reply::Ignored
    );
    assert_eq!(h.screen().page, Page::Home);
    assert_eq!(h.screen().focus, Choice::Guide);
    assert_eq!(h.handle(key(3, 8), t), Reply::Paint);
    assert_eq!(h.screen().focus, Choice::Hdmi(port(5)));
    assert!(h.deadline().is_none());
}

#[test]
fn held_ok_does_not_replay_user_actions() {
    let t = Instant::now();
    let mut h = pending(t);
    for _ in 0..100 {
        assert_eq!(h.handle(key(3, 2), t), Reply::Ignored);
        assert_eq!(h.deadline(), Some(t + TIMEOUT));
    }
    assert_eq!(
        h.handle(
            Message::Ack {
                id: 1,
                accepted: false
            },
            t
        ),
        Reply::Refused { id: 1 }
    );
    assert_eq!(h.screen().notice, Some(Notice::Refused));
    assert_eq!(h.handle(key(3, 2), t), Reply::Ignored);
    assert!(h.deadline().is_none());
}

#[test]
fn hidden_and_disabled_ports_are_skipped_even_when_selected() {
    let t = Instant::now();
    let mut h = open(1, t);
    let mut view = Observation::hdmi(1, Signal::Present);
    view.available = [false, false, true, false, true];
    assert_eq!(
        h.handle(
            Message::Observe {
                seq: 2,
                id: None,
                view
            },
            t
        ),
        Reply::Paint
    );
    assert_eq!(h.screen().focus, Choice::Hdmi(port(3)));
    assert_eq!(h.screen().notice, Some(Notice::Unavailable));
    assert_eq!(h.handle(key(3, 7), t), Reply::Paint);
    assert_eq!(h.screen().focus, Choice::Hdmi(port(5)));
    assert_eq!(h.handle(key(3, 1), t), Reply::Paint);
    assert_eq!(h.screen().focus, Choice::Hdmi(port(3)));
    view.available = [false; 5];
    assert_eq!(
        h.handle(
            Message::Observe {
                seq: 3,
                id: None,
                view
            },
            t
        ),
        Reply::Paint
    );
    assert_eq!(h.screen().focus, Choice::Signal);
    assert_eq!(h.handle(key(3, 8), t), Reply::Ignored);
}

#[test]
fn timeout_loses_selection_and_never_retries() {
    let t = Instant::now();
    let mut h = pending(t);
    assert_eq!(h.expire(t + TIMEOUT), Some(Reply::Unconfirmed { id: 1 }));
    assert_eq!(h.screen().input, None);
    assert_eq!(h.screen().pending, None);
    assert_eq!(h.expire(t + TIMEOUT + TIMEOUT), None);
    assert_eq!(h.handle(at(2, 2, Some(1)), t + TIMEOUT), Reply::Ignored);
    assert_eq!(h.handle(at(1, 3, None), t + TIMEOUT), Reply::Paint);
    assert_eq!(h.screen().notice, None);
}

#[test]
fn remote_takeover_closes_the_overlay_and_discards_stale_confirmations() {
    let t = Instant::now();
    let mut h = pending(t);
    assert_eq!(h.handle(at(3, 2, None), t), Reply::Overridden { id: 1 });
    assert_eq!(h.screen().page, Page::Closed);
    let snapshot = h.screen();
    assert_eq!(h.handle(at(2, 3, Some(1)), t), Reply::Ignored);
    assert_eq!(
        h.handle(
            Message::Ack {
                id: 1,
                accepted: true
            },
            t
        ),
        Reply::Ignored
    );
    assert_eq!(h.screen(), snapshot);
    assert_eq!(h.handle(key(4, 3), t), Reply::Pass);
    assert!(render::frame(snapshot, &[]).iter().all(|&p| p == 0));
}

#[test]
fn an_early_picture_still_needs_an_ack_and_exit_does_not_switch_back() {
    let t = Instant::now();
    let mut h = pending(t);
    assert_eq!(h.handle(at(2, 2, Some(1)), t), Reply::Paint);
    assert!(h.deadline().is_some());
    assert_eq!(h.handle(key(4, 3), t), Reply::Closed);
    assert_eq!(
        h.handle(
            Message::Ack {
                id: 1,
                accepted: true
            },
            t
        ),
        Reply::Confirmed { id: 1 }
    );
    assert_eq!(h.screen().page, Page::Closed);
    assert_eq!(h.screen().input, Some(Observation::hdmi(2, Signal::Absent)));
}

#[test]
fn no_signal_disconnected_and_unowned_commands_are_distinct() {
    let t = Instant::now();
    let mut h = open(1, t);
    assert_eq!(h.handle(Message::Lost, t), Reply::Lost);
    assert_eq!(h.screen().notice, Some(Notice::NoSource));
    assert_eq!(h.screen().focus, Choice::Signal);
    present(&mut h, t);
    assert_eq!(h.handle(key(3, 2), t), Reply::Paint);
    assert_eq!(h.screen().page, Page::Signal);
    for msg in [key(4, 8), key(4, 6), key(5, 1), key(11, 1), key(0, 48)] {
        assert_eq!(h.handle(msg, t), Reply::Pass);
    }
    assert_eq!(h.handle(key(4, 3), t), Reply::Closed);
    assert_eq!(h.handle(at(1, 1, None), t), Reply::Ignored);
}

#[test]
fn direct_desktop_controls_cannot_navigate_the_main_screen() {
    for op in ["open", "key", "mouse", "gamepad", "keyboard", "rear"] {
        let msg = json!({"op":op,"key":"ok"});
        assert!(serde_json::from_value::<Message>(msg).is_err());
    }
}
