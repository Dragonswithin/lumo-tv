// SPDX-License-Identifier: GPL-2.0-or-later
//! Only the isolated lab. Standard input is the private control socket;
//! standard output is a bidirectional datagram pair to a virtual controller.
use bt_hci::transport::PacketKind;
use lumo_bluetooth::{Mode, run, wire};
use std::io;
use std::os::{
    fd::{AsFd, FromRawFd},
    unix::net::{UnixDatagram, UnixStream},
};
use std::process::ExitCode;

fn serve() -> io::Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mode = match args.as_slice() {
        [] => Mode::Input,
        [op] if op == "listen" => Mode::Listen,
        [op, fd] if op == "remote" => {
            let fd: i32 = fd.parse().map_err(|_| io::ErrorKind::InvalidInput)?;
            if fd < 3 || unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            // SAFETY: the offline lab passed this open stream as a
            // distinct descriptor, exclusively for the virtual channel.
            Mode::Remote(unsafe { UnixStream::from_raw_fd(fd) })
        }
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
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
    run(control, wire, mode, std::path::Path::new("."))
}
fn main() -> ExitCode {
    std::panic::set_hook(Box::new(|_| {}));
    if serve().is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
