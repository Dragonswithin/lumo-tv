// SPDX-License-Identifier: GPL-2.0-or-later
//! H4 transport between the model's otherwise unused reset UART and
//! Linux's virtual HCI driver. The isolated lab supplies the controller.
//! There is no physical UART or firmware-loading procedure here.
use crate::{linux, uio::Device};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::fd::AsRawFd,
    thread,
};

const READY: u32 = 1 << 24;
const MAX_FRAME: usize = 4096;

// The controller only sends Events and LE ACL data. The UART may deliver
// a header a byte at a time. Each /dev/vhci write must be a complete frame.
fn packet_size(data: &[u8]) -> io::Result<Option<usize>> {
    let n = match data {
        [4, _, n, ..] => 3 + usize::from(*n),
        [2, _, _, lo, hi, ..] => 5 + usize::from(u16::from_le_bytes([*lo, *hi])),
        [] | [2 | 4, ..] => return Ok(None),
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    if n > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Some(n))
}

pub fn start() -> io::Result<u16> {
    let uart = Device::open("virtual-h4").map_err(io::Error::other)?;
    let mut vhci = File::options().read(true).write(true).open("/dev/vhci")?;
    vhci.write_all(&[0xff, 0])?; // VHCI create primary device
    let mut reply = [0; 4];
    if vhci.read(&mut reply)? != 4 || reply[..2] != [0xff, 0] {
        return Err(io::ErrorKind::InvalidData.into());
    }
    thread::Builder::new()
        .name("virtual-h4".into())
        .spawn(move || {
            if let Err(e) = relay(vhci, uart) {
                println!("LUMO Bluetooth transport stopped {e}");
            }
        })?;
    Ok(u16::from_le_bytes([reply[2], reply[3]]))
}

fn relay(mut file: File, uart: Device) -> io::Result<()> {
    let regs = uart.map(0, 4096).map_err(io::Error::other)?;
    let mut outgoing = [0; MAX_FRAME];
    let mut incoming = Vec::with_capacity(MAX_FRAME);
    let mut wait = 1;
    loop {
        let mut busy = false;
        if linux::readable(file.as_raw_fd(), wait).map_err(io::Error::other)? {
            let size = file.read(&mut outgoing)?;
            if size == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            for byte in &outgoing[..size] {
                regs.put_word(4, u32::from(*byte));
            }
            busy = true;
        }
        for _ in 0..MAX_FRAME {
            if regs.word(0) & READY == 0 {
                break;
            }
            busy = true;
            incoming.push(regs.word(4) as u8);
            if packet_size(&incoming)? == Some(incoming.len()) {
                if file.write(&incoming)? != incoming.len() {
                    return Err(io::ErrorKind::WriteZero.into());
                }
                incoming.clear();
            }
        }
        // Only this simulated UART lacks an IRQ. Back off between bursts.
        wait = if busy { 0 } else { (wait + 1).min(16) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn virtual_h4_waits_for_a_whole_event_or_acl_header() {
        assert_eq!(packet_size(&[4, 14]).unwrap(), None);
        assert_eq!(packet_size(&[4, 14, 4]).unwrap(), Some(7));
        assert_eq!(packet_size(&[2, 1, 0, 3]).unwrap(), None);
        assert_eq!(packet_size(&[2, 1, 0, 3, 2]).unwrap(), Some(520));
        assert!(packet_size(&[2, 0, 0, 255, 255]).is_err());
        assert!(packet_size(&[1]).is_err());
    }
}
