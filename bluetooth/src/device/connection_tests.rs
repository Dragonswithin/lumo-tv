// SPDX-License-Identifier: GPL-2.0-or-later
//! Exercise the actual connect future, runner and command credits with
//! an in-memory HCI transport. No radio, pairing or device storage.
use super::*;
use crate::wire;
use bt_hci::transport::PacketKind;
use std::{cell::OnceCell, rc::Rc};

#[derive(Clone, Copy, PartialEq)]
enum Case {
    NoCompletion,
    FailedCompletion,
    NoCredit,
    Mixed,
    SecondSucceeds,
    Busy,
    BusyOnce,
    Rejected,
    Back,
    Saved,
}

fn attempts(case: Case) -> Vec<u16> {
    let history = Rc::new(RefCell::new(Vec::new()));
    let last_attempt = std::cell::Cell::new(None);
    let trace = history.clone();
    let mailbox = Rc::new(OnceCell::<wire::Inbox>::new());
    let replies = mailbox.clone();
    let (wire, inbox) = wire::channel(move |kind, bytes| {
        assert!(matches!(kind, PacketKind::Cmd));
        let send = |event| {
            assert!(replies.get().unwrap().put(Some((PacketKind::Event, event))));
        };
        let op = u16::from_le_bytes([bytes[0], bytes[1]]);
        let mut reply = vec![14, 4, 1, bytes[0], bytes[1], 0];
        match op {
            0x0c01 | 0x0c63 | 0x2001 | 0x0c33 | 0x2005 => {}
            0x200f => reply.push(4),
            0x2002 => reply.extend([27, 0, 15]),
            0x200e => trace.borrow_mut().push(op),
            0x200d => {
                let now = Instant::now();
                if let Some(before) = last_attempt.replace(Some(now)) {
                    assert!(now - before >= Duration::from_millis(250));
                }
                trace.borrow_mut().push(op);
                let status = match (case, trace.borrow().len()) {
                    (Case::Rejected, _) => 0x12,
                    (Case::Busy, _) | (Case::BusyOnce, 1) => 0x0c,
                    _ => 0,
                };
                let credit = u8::from(case != Case::NoCredit);
                send(vec![15, 4, status, credit, 13, 32]);
                let complete = |status| {
                    send(vec![
                        62, 19, 1, status, 1, 0, 0, 1, 7, 0, 0, 0, 0, 192, 12, 0, 0, 0, 144, 1, 0,
                    ]);
                };
                match (case, trace.borrow().len()) {
                    (Case::FailedCompletion | Case::NoCredit, _) | (Case::Mixed, 1) => {
                        complete(0x3e)
                    }
                    (Case::SecondSucceeds, 3) | (Case::Mixed, 5) => {
                        // The cancellation event trails its command reply.
                        complete(2);
                        complete(0);
                    }
                    (Case::BusyOnce, 3) => complete(0),
                    _ => {}
                }
                return Ok(());
            }
            _ => panic!("unexpected command"),
        }
        reply[1] = (reply.len() - 2) as u8;
        send(reply);
        Ok(())
    });
    assert!(mailbox.set(inbox).is_ok());
    let links = wire.links.clone();
    let mut resources = HostResources::<DefaultPacketPool, 4, 6, 1, 3>::new();
    let stack = trouble_host::new(Controller::new(wire), &mut resources)
        .set_random_address(Address::random([8, 0, 0, 0, 0, 192]))
        .build();
    stack.resolve_peers_on_host();
    let mut runner = stack.runner();
    let check = async {
        let start = connect(
            &stack,
            &links,
            Address::random([7, 0, 0, 0, 0, 192]),
            case != Case::Saved,
            // Two 250 ms pauses need to fit even if the first two
            // attempts both time out, leaving a third attempt.
            Duration::from_millis(800),
        );
        if case == Case::Back {
            let back = poll_fn(|_| {
                if history.borrow().is_empty() {
                    Poll::Pending
                } else {
                    Poll::Ready(())
                }
            });
            assert!(matches!(select(start, back).await, Either::Second(())));
        } else {
            let result = start.await;
            assert_eq!(
                result.is_ok(),
                matches!(case, Case::SecondSucceeds | Case::Mixed | Case::BusyOnce)
            );
            if result.is_ok() {
                return;
            }
        }
        if case == Case::NoCredit {
            // The failed completion resolved the pending creation, even
            // though no controller credit can be spent on a Cancel.
            assert!(links.borrow().quiet());
            return;
        }
        // The final Cancel is driven by the runner after connect returns.
        poll_fn(|_| {
            if links.borrow().quiet() && history.borrow().last() == Some(&0x200e) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    };
    assert!(matches!(
        wire::wait(with_timeout(
            Duration::from_secs(4),
            select(runner.run(), check)
        )),
        Ok(Either::Second(()))
    ));
    history.take()
}

#[test]
fn create_disallowed_after_scan_retries_only_within_the_budget() {
    let pair = [0x200d, 0x200e];
    assert_eq!(attempts(Case::Busy), pair.repeat(3));
    assert_eq!(attempts(Case::BusyOnce), [0x200d, 0x200e, 0x200d]);
    assert_eq!(attempts(Case::Rejected), pair);
}

#[test]
fn connection_retry_waits_for_cancel_and_stops_after_three() {
    let pair = [0x200d, 0x200e];
    assert_eq!(attempts(Case::NoCompletion), pair.repeat(3));
    assert_eq!(attempts(Case::SecondSucceeds), [0x200d, 0x200e, 0x200d]);
    for case in [Case::Back, Case::Saved] {
        assert_eq!(attempts(case), pair);
    }
}

#[test]
fn connection_failures_share_the_same_budget_as_elapsed_attempts() {
    let pair = [0x200d, 0x200e];
    assert_eq!(attempts(Case::FailedCompletion), pair.repeat(3));
    assert_eq!(
        attempts(Case::Mixed),
        [0x200d, 0x200e, 0x200d, 0x200e, 0x200d]
    );
}

#[test]
fn a_failed_completion_without_a_command_credit_cannot_hold_stop() {
    assert_eq!(attempts(Case::NoCredit), [0x200d]);
}
