// SPDX-License-Identifier: GPL-2.0-or-later
//! Only the isolated lab. Standard input is the private control socket;
//! standard output is a bidirectional datagram pair to a virtual controller.
use bt_hci::transport::PacketKind;
use lumo_bluetooth::{Mode, run, wire};
use std::io;
use std::os::{
    fd::AsFd,
    unix::net::{UnixDatagram, UnixStream},
};
use std::process::ExitCode;

fn serve() -> io::Result<()> {
    let control = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let bus = UnixDatagram::from(io::stdout().as_fd().try_clone_to_owned()?);
    let writer = bus.try_clone()?;
    let (wire, inbox) = wire::channel(move |kind, bytes| {
        let mut data = vec![match kind {
            PacketKind::Cmd => 1,
            PacketKind::AclData => 2,
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        }];
        data.extend_from_slice(bytes);
        writer.send(&data).map(drop)
    });
    std::thread::spawn(move || {
        let mut buffer = [0u8; 1029];
        while let Ok(n) = bus.recv(&mut buffer) {
            let kind = match buffer.get(..n).and_then(|s| s.first()) {
                Some(4) => PacketKind::Event,
                Some(2) => PacketKind::AclData,
                _ => break,
            };
            if !inbox.put(Some((kind, buffer[1..n].to_vec()))) {
                return;
            }
        }
        inbox.put(None);
    });
    run(
        control,
        wire,
        if std::env::args().nth(1).as_deref() == Some("listen") {
            Mode::Listen
        } else {
            Mode::Input
        },
        std::path::Path::new("."),
    )
}
fn main() -> ExitCode {
    std::panic::set_hook(Box::new(|_| {}));
    if serve().is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
