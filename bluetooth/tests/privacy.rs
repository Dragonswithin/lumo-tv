// SPDX-License-Identifier: GPL-2.0-or-later
//! A controller which predates the optional LE privacy commands. Running
//! this against the pinned dependency exercises the real startup path.
use bt_hci::ReadHciError;
use bt_hci::transport::{PacketKind, PacketToController, PacketToHost, Transport};
use std::{
    cell::RefCell,
    collections::VecDeque,
    convert::Infallible,
    future::poll_fn,
    io::Read,
    pin::pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};
use trouble_host::prelude::*;

#[derive(Default)]
struct Bench {
    replies: VecDeque<Vec<u8>>,
    timeout: u8,
    resolution: u8,
    refused: u8,
}

struct Sim(Rc<RefCell<Bench>>);
type Failure = ReadHciError<Infallible>;
impl embedded_io::ErrorType for Sim {
    type Error = Failure;
}
impl Transport for Sim {
    async fn read<'a, P: PacketToHost<'a>>(&self, rx: &'a mut [u8]) -> Result<P, Failure> {
        let bytes = poll_fn(|_| match self.0.borrow_mut().replies.pop_front() {
            Some(event) => Poll::Ready(event),
            None => Poll::Pending,
        })
        .await;
        P::read_hci(PacketKind::Event, &mut bytes.as_slice(), rx)
    }
    async fn write<P: PacketToController>(&self, tx: &P) -> Result<(), Failure> {
        assert!(matches!(P::KIND, PacketKind::Cmd));
        let mut data = vec![0; tx.size()];
        tx.write_hci(&mut data[..])
            .map_err(|_| Failure::InvalidValue)?;
        let mut bench = self.0.borrow_mut();
        let mut reply = vec![0x0e, 4, 1, data[0], data[1], 0];
        match u16::from_le_bytes([data[0], data[1]]) {
            0x0c01 | 0x0c63 | 0x2001 | 0x0c33 | 0x2005 => {}
            0x1009 => panic!("Unexpected hardware address read"),
            0x200f => reply.push(4),
            0x2002 => reply.extend([27, 0, 15]),
            0x202d => {
                bench.resolution += 1;
                reply[5] = bench.refused;
            }
            0x202e => {
                bench.timeout += 1;
                reply[5] = bench.refused;
            }
            0x0c03 => panic!("Radio reset during startup"),
            _ => panic!("Unexpected command"),
        }
        reply[1] = (reply.len() - 2) as u8;
        bench.replies.push_back(reply);
        Ok(())
    }
}

fn start(privacy: bool, host_only: bool, status: u8) -> bool {
    let seen = Rc::new(RefCell::new(Bench {
        refused: status,
        ..Bench::default()
    }));
    let controller = ExternalController::<_, 1>::new(Sim(seen.clone()));
    let mut resources = HostResources::<DefaultPacketPool, 3, 6, 1, 3>::new();
    let mut bytes = [0; 16];
    std::fs::File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut bytes)
        .unwrap();
    let host = trouble_host::new(controller, &mut resources)
        .set_random_address(Address::random([1, 0, 0, 0, 0, 0xc0]));
    let stack = if privacy {
        host.enable_privacy(IdentityResolvingKey::from_le_bytes(bytes).unwrap())
            .build()
    } else {
        let stack = host.build();
        if host_only {
            stack.resolve_peers_on_host();
        }
        stack
            .add_bond_information(BondInformation::new(
                Address::random([2, 0, 0, 0, 0, 0xc0]).into(),
                LongTermKey::from_le_bytes(bytes),
                SecurityLevel::Encrypted,
                true,
            ))
            .unwrap();
        stack
    };
    let mut runner = stack.runner();
    let mut task = pin!(runner.run());
    let mut cx = Context::from_waker(Waker::noop());
    let failed = (0..100).any(|_| matches!(task.as_mut().poll(&mut cx), Poll::Ready(Err(_))));
    let seen = seen.borrow();
    assert_eq!(
        (seen.timeout, seen.resolution),
        if privacy {
            (1, 0)
        } else if host_only {
            (0, 0)
        } else {
            (0, 1)
        }
    );
    failed
}

#[test]
fn only_optional_unsupported_privacy_is_skipped() {
    const UNKNOWN_COMMAND: u8 = 1;
    const HARDWARE_FAILURE: u8 = 3;
    assert!(!start(false, true, HARDWARE_FAILURE));
    assert!(!start(false, false, UNKNOWN_COMMAND));
    assert!(start(false, false, HARDWARE_FAILURE));
    assert!(start(true, false, UNKNOWN_COMMAND));
}
