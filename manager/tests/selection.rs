// SPDX-License-Identifier: GPL-2.0-or-later
use lumo_manager::{
    AppError, AppId, Event::*, Input, Manager, Mode, Reason::*, Source, Target, View,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(2);

fn manager(mode: Mode) -> Manager {
    let ids = ["music", "local.one-2"].map(|s| AppId::try_from(s.to_owned()).unwrap());
    Manager::new(mode, ids.into(), TIMEOUT)
}

fn port(n: u8) -> Target {
    Target::Hdmi(n.try_into().unwrap())
}

fn music() -> Target {
    Target::App(AppId::try_from("music".to_owned()).unwrap())
}

fn request(id: u64, target: Target) -> Input {
    Input::Request { id, target }
}

fn ack(id: u64, accepted: bool) -> Input {
    Input::Ack { id, accepted }
}

fn seen(seq: u64, id: Option<u64>, view: Value) -> Input {
    Input::Observe {
        seq,
        id,
        view: serde_json::from_value::<View>(view).unwrap(),
    }
}

fn hdmi(seq: u64, n: u8) -> Input {
    seen(seq, None, json!({"source":{"hdmi":n}}))
}

fn apps(app: &str, ready: bool) -> Value {
    json!({"source":"apps","app":app,"ready":ready})
}

fn view(m: &Manager) -> Value {
    serde_json::to_value(m.current()).unwrap()
}

fn start(target: Target, now: Instant) -> Manager {
    let mut m = manager(Mode::Simulate);
    assert_eq!(m.handle(hdmi(1, 1), now), Observed);
    assert_eq!(
        m.handle(request(1, target.clone()), now),
        Simulate { id: 1, target }
    );
    m
}

#[test]
fn observation_only_never_moves_a_source_or_starts_a_timer() {
    let now = Instant::now();
    let mut m = manager(Mode::Observe);
    m.handle(hdmi(1, 5), now);
    for action in [
        request(1, music()),
        request(2, port(1)),
        Input::Return { id: 3 },
    ] {
        assert_eq!(
            m.handle(action, now),
            Ignored {
                reason: ObservationOnly
            }
        );
    }
    assert_eq!(
        m.handle(ack(1, true), now),
        Ignored {
            reason: UnrelatedReply
        }
    );
    assert_eq!(
        m.handle(seen(2, Some(1), apps("music", true)), now),
        Ignored {
            reason: UnrelatedReply
        }
    );
    assert_eq!(view(&m)["source"]["hdmi"], 5);
    assert!(m.deadline().is_none());
}

#[test]
fn all_five_ports_both_event_orders_and_all_signal_states() {
    let t = Instant::now();
    for from in 1..=5 {
        for to in 1..=5 {
            for signal in ["unknown", "absent", "present"] {
                for ack_first in [false, true] {
                    let mut m = manager(Mode::Simulate);
                    m.handle(hdmi(1, from), t);
                    let result = m.handle(request(1, port(to)), t);
                    if from == to {
                        assert_eq!(result, AlreadyCurrent { id: 1 });
                    } else {
                        assert_eq!(
                            result,
                            Simulate {
                                id: 1,
                                target: port(to)
                            }
                        );
                        assert_eq!(view(&m)["source"]["hdmi"], from);
                        let sample = seen(
                            2,
                            Some(1),
                            json!({"source":{"hdmi":to},"signal":signal,"app":"music","ready":true}),
                        );
                        if ack_first {
                            assert_eq!(m.handle(ack(1, true), t), Accepted { id: 1 });
                            assert_eq!(view(&m)["source"]["hdmi"], from);
                            assert_eq!(m.handle(sample, t), Confirmed { id: 1 });
                        } else {
                            assert_eq!(m.handle(sample, t), Observed);
                            assert_eq!(m.handle(ack(1, true), t), Confirmed { id: 1 });
                        }
                        assert_eq!(
                            view(&m),
                            json!({"source":{"hdmi":to},"signal":signal,"app":null,"ready":false})
                        );
                    }
                    assert!(m.deadline().is_none());
                    assert_eq!(
                        m.handle(request(1, port(from)), t),
                        Ignored {
                            reason: RepeatedRequest
                        }
                    );
                }
            }
        }
    }
}

#[test]
fn successful_transport_response_cannot_hide_native_input_refusal() {
    let t = Instant::now();
    let mut m = start(port(5), t);
    assert_eq!(m.handle(ack(1, true), t), Accepted { id: 1 });
    let old = seen(2, Some(1), json!({"source":{"hdmi":1},"signal":"present"}));
    assert_eq!(m.handle(old, t), Observed);
    assert_eq!(view(&m)["source"]["hdmi"], 1);
    assert_eq!(m.expire(t + TIMEOUT), Some(TimedOut { id: 1 }));
    assert_eq!(m.handle(hdmi(3, 1), t + TIMEOUT), Observed);
    assert_eq!(view(&m)["source"]["hdmi"], 1);
    assert!(m.deadline().is_none());
}

#[test]
fn cable_removal_does_not_change_the_selected_port() {
    let mut m = manager(Mode::Simulate);
    let t = Instant::now();
    for (seq, signal) in [(1, "present"), (2, "absent"), (3, "present")] {
        m.handle(
            seen(seq, None, json!({"source":{"hdmi":5},"signal":signal})),
            t,
        );
        assert_eq!(
            m.handle(request(seq, port(5)), t),
            AlreadyCurrent { id: seq }
        );
        assert_eq!(view(&m)["signal"], signal);
    }
    assert!(m.deadline().is_none());
}

#[test]
fn app_requires_exact_ready_page_then_return_to_last_observed_input() {
    let t = Instant::now();
    let mut m = start(music(), t);
    assert_eq!(m.handle(ack(1, true), t), Accepted { id: 1 });
    for (seq, sample) in [
        (2, json!({"source":{"hdmi":1},"app":"music","ready":true})),
        (3, json!({"source":"other","app":"music","ready":true})),
        (4, json!({"source":"apps","ready":true})),
        (5, apps("local.one-2", true)),
        (6, apps("music", false)),
    ] {
        assert_eq!(m.handle(seen(seq, Some(1), sample), t), Observed);
        if seq <= 4 {
            assert_eq!(view(&m)["app"], Value::Null);
            assert_eq!(view(&m)["ready"], false);
        }
        assert_eq!(m.deadline(), Some(t + TIMEOUT));
    }
    let sample = json!({"source":"apps","app":"music","ready":true,"signal":"present"});
    assert_eq!(m.handle(seen(7, Some(1), sample), t), Confirmed { id: 1 });
    assert_eq!(view(&m)["signal"], "unknown");
    assert_eq!(m.handle(request(2, music()), t), AlreadyCurrent { id: 2 });
    assert_eq!(
        m.handle(Input::Return { id: 3 }, t),
        Simulate {
            id: 3,
            target: port(1)
        }
    );
    assert_eq!(m.handle(ack(3, true), t), Accepted { id: 3 });
    assert_eq!(
        m.handle(seen(8, Some(3), json!({"source":{"hdmi":1}})), t),
        Confirmed { id: 3 }
    );
    assert!(m.deadline().is_none());
}

#[test]
fn offline_page_never_counts_as_a_ready_app_and_return_is_explicit() {
    let t = Instant::now();
    for ack_first in [true, false] {
        let mut m = start(music(), t);
        if ack_first {
            assert_eq!(m.handle(ack(1, true), t), Accepted { id: 1 });
        }
        let wrong = json!({"source":"apps","app":"local.one-2","error":"unavailable"});
        assert_eq!(m.handle(seen(2, Some(1), wrong), t), Observed);
        let stale = json!({"source":{"hdmi":1},"app":"music","error":"offline"});
        assert_eq!(m.handle(seen(3, Some(1), stale), t), Observed);
        assert!(view(&m).get("error").is_none());
        let failure = json!({"source":"apps","app":"music","ready":true,"error":"offline"});
        assert_eq!(
            m.handle(seen(4, Some(1), failure), t),
            Failed {
                id: 1,
                error: AppError::Offline
            }
        );
        assert_eq!(view(&m)["ready"], false);
        assert_eq!(view(&m)["error"], "offline");
        assert_eq!(
            m.handle(ack(1, true), t),
            Ignored {
                reason: UnrelatedReply
            }
        );
        assert!(m.deadline().is_none());
        assert_eq!(
            m.handle(Input::Return { id: 2 }, t),
            Simulate {
                id: 2,
                target: port(1)
            }
        );
    }
}

#[test]
fn preloaded_app_is_not_ready_and_a_later_view_can_invalidate_the_match() {
    let t = Instant::now();
    let mut m = manager(Mode::Simulate);
    m.handle(seen(1, None, apps("music", false)), t);
    assert_eq!(
        m.handle(request(1, music()), t),
        Simulate {
            id: 1,
            target: music()
        }
    );
    m.handle(seen(2, Some(1), apps("music", true)), t);
    m.handle(seen(3, Some(1), apps("music", false)), t);
    assert_eq!(m.handle(ack(1, true), t), Accepted { id: 1 });
    assert_eq!(
        m.handle(seen(4, Some(1), apps("music", true)), t),
        Confirmed { id: 1 }
    );
}

#[test]
fn untagged_stock_input_always_wins_and_late_responses_cannot_reclaim_it() {
    let t = Instant::now();
    for port_number in 1..=5 {
        let mut m = start(port(5), t);
        assert_eq!(m.handle(hdmi(2, port_number), t), Overridden { id: 1 });
        assert_eq!(
            m.handle(ack(1, true), t),
            Ignored {
                reason: UnrelatedReply
            }
        );
        assert_eq!(
            m.handle(seen(100, Some(1), apps("music", true)), t),
            Ignored {
                reason: UnrelatedReply
            }
        );
        assert_eq!(view(&m)["source"]["hdmi"], port_number);
        assert_eq!(m.handle(seen(3, None, apps("music", true)), t), Observed);
        assert_eq!(
            m.handle(Input::Return { id: 2 }, t),
            Simulate {
                id: 2,
                target: port(port_number)
            }
        );
    }
}

#[test]
fn a_delayed_reply_cannot_confirm_a_new_request_for_the_same_port() {
    let t = Instant::now();
    for n in 1..=5 {
        let original = 1 + n % 5;
        for accepted in [false, true] {
            let mut m = manager(Mode::Simulate);
            assert_eq!(m.handle(hdmi(1, original), t), Observed);
            let target = port(n);
            for id in 1..=2 {
                assert_eq!(
                    m.handle(request(id, target.clone()), t),
                    Simulate {
                        id,
                        target: target.clone()
                    }
                );
                if id == 1 {
                    assert_eq!(m.handle(ack(1, true), t), Accepted { id: 1 });
                    assert_eq!(m.handle(hdmi(2, original), t), Overridden { id: 1 });
                }
            }
            if accepted {
                assert_eq!(m.handle(ack(2, true), t), Accepted { id: 2 });
            }
            let before = serde_json::to_value(&m).unwrap();
            let deadline = m.deadline();
            let result = json!({"source": {"hdmi": n}, "signal": "present"});
            for late in [ack(1, true), seen(100, Some(1), result.clone())] {
                assert_eq!(
                    m.handle(late, t + Duration::from_millis(100)),
                    Ignored {
                        reason: UnrelatedReply
                    }
                );
                assert_eq!(serde_json::to_value(&m).unwrap(), before);
                assert_eq!(m.deadline(), deadline);
            }
            if !accepted {
                assert_eq!(
                    m.handle(ack(2, true), t + Duration::from_secs(1)),
                    Accepted { id: 2 }
                );
            }
            assert_eq!(
                m.handle(seen(3, Some(2), result), t + Duration::from_secs(1)),
                Confirmed { id: 2 }
            );
        }
    }
}

#[test]
fn refusals_and_replays_do_not_queue_or_move_a_source() {
    let t = Instant::now();
    let mut m = start(port(2), t);
    assert_eq!(
        m.handle(request(1, port(5)), t),
        Ignored {
            reason: RepeatedRequest
        }
    );
    assert_eq!(m.handle(request(2, port(3)), t), Ignored { reason: Busy });
    assert_eq!(
        m.handle(ack(2, true), t),
        Ignored {
            reason: UnrelatedReply
        }
    );
    assert_eq!(m.handle(ack(1, false), t), Rejected { id: 1 });
    assert_eq!(
        m.handle(request(2, port(3)), t),
        Ignored {
            reason: RepeatedRequest
        }
    );
    assert_eq!(
        m.handle(ack(1, true), t),
        Ignored {
            reason: UnrelatedReply
        }
    );
    assert!(m.deadline().is_none());
    assert_eq!(view(&m)["source"]["hdmi"], 1);
}

#[test]
fn deadline_does_not_slide_no_retries_and_recovery_requires_an_independent_read() {
    let t = Instant::now();
    let mut m = start(music(), t);
    let later = t + Duration::from_millis(1999);
    assert_eq!(m.handle(ack(1, true), later), Accepted { id: 1 });
    assert_eq!(
        m.handle(ack(1, false), later),
        Ignored {
            reason: UnrelatedReply
        }
    );
    assert_eq!(
        m.handle(seen(2, Some(1), apps("music", false)), later),
        Observed
    );
    assert_eq!(
        m.handle(seen(1, Some(1), apps("music", true)), later),
        Ignored {
            reason: StaleObservation
        }
    );
    assert_eq!(
        m.handle(hdmi(2, 5), later),
        Ignored {
            reason: StaleObservation
        }
    );
    assert_eq!(m.deadline(), Some(t + TIMEOUT));
    assert!(m.expire(later).is_none());
    let due = t + TIMEOUT;
    assert_eq!(m.expire(due), Some(TimedOut { id: 1 }));
    assert!(m.expire(due + TIMEOUT).is_none());
    assert!(m.current().is_none());
    assert_eq!(
        m.handle(seen(3, Some(1), apps("music", true)), due),
        Ignored {
            reason: UnrelatedReply
        }
    );
    assert_eq!(
        m.handle(Input::Return { id: 2 }, due),
        Ignored {
            reason: NoObservation
        }
    );
    assert_eq!(m.handle(hdmi(3, 2), due), Observed);
    assert_eq!(
        m.handle(request(2, music()), due),
        Ignored {
            reason: RepeatedRequest
        }
    );
    assert_eq!(
        m.handle(request(3, music()), due),
        Simulate {
            id: 3,
            target: music()
        }
    );
}

#[test]
fn evidence_on_the_deadline_cannot_complete_a_request() {
    let t = Instant::now();
    let mut m = start(music(), t);
    m.handle(ack(1, true), t);
    assert_eq!(
        m.handle(seen(2, Some(1), apps("music", true)), t + TIMEOUT),
        TimedOut { id: 1 }
    );
    assert!(m.current().is_none());
}

#[test]
fn disconnect_clears_history_and_pending_work_but_remembers_sequence_numbers() {
    let t = Instant::now();
    let mut m = start(port(5), t);
    m.handle(ack(1, true), t);
    assert_eq!(m.handle(Input::Lost {}, t), Lost);
    assert!(m.current().is_none());
    assert!(m.deadline().is_none());
    assert_eq!(
        m.handle(hdmi(1, 5), t),
        Ignored {
            reason: StaleObservation
        }
    );
    assert_eq!(
        m.handle(ack(1, true), t),
        Ignored {
            reason: UnrelatedReply
        }
    );
    assert_eq!(m.handle(seen(2, None, apps("music", true)), t), Observed);
    assert_eq!(
        m.handle(Input::Return { id: 1 }, t),
        Ignored {
            reason: RepeatedRequest
        }
    );
    assert_eq!(
        m.handle(Input::Return { id: 2 }, t),
        Ignored {
            reason: NoPreviousInput
        }
    );
    assert_eq!(m.handle(hdmi(3, 4), t), Observed);
    assert_eq!(
        m.current().unwrap().source,
        Source::Hdmi(4.try_into().unwrap())
    );
}

#[test]
fn need_initial_view_and_explicit_catalog() {
    let t = Instant::now();
    let mut m = manager(Mode::Simulate);
    assert_eq!(
        m.handle(request(0, music()), t),
        Ignored {
            reason: RepeatedRequest
        }
    );
    assert_eq!(
        m.handle(request(1, port(3)), t),
        Ignored {
            reason: NoObservation
        }
    );
    assert_eq!(
        m.handle(hdmi(0, 5), t),
        Ignored {
            reason: StaleObservation
        }
    );
    m.handle(hdmi(1, 1), t);
    assert_eq!(
        m.handle(request(1, port(3)), t),
        Ignored {
            reason: RepeatedRequest
        }
    );
    let app = Target::App(AppId::try_from("unknown".to_owned()).unwrap());
    assert_eq!(m.handle(request(2, app), t), Ignored { reason: UnknownApp });
    assert!(m.deadline().is_none());
}

#[test]
fn invalid_identifiers_ranges_and_ambiguous_commands_are_rejected() {
    for name in [
        "",
        "Mixed",
        "é",
        "a b",
        "../music",
        "a/b",
        "a:b",
        "-one",
        "a\n",
        &"a".repeat(65),
    ] {
        assert!(AppId::try_from(name.to_owned()).is_err());
    }
    assert!(AppId::try_from("a".repeat(64)).is_ok());
    for bad in [
        json!({"op":"request","id":1,"target":{"hdmi":0}}),
        json!({"op":"request","id":1,"target":{"hdmi":6}}),
        json!({"op":"request","id":1,"target":{"hdmi":1,"app":"music"}}),
        json!({"op":"ack","id":1}),
        json!({"op":"observe","seq":1,"view":{"source":"apps","path":"invalid"}}),
        json!({"op":"observe","seq":1,"view":{"source":{"hdmi":"1"}}}),
        json!({"op":"request","id":-1,"target":{"app":"music"}}),
        json!({"op":"return","id":1,"target":{"hdmi":5}}),
        json!({"op":"lost","also":"invalid"}),
        json!({"op":"status","also":"invalid"}),
    ] {
        assert!(
            serde_json::from_value::<Input>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}
