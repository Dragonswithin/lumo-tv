// SPDX-License-Identifier: GPL-2.0-or-later
//! One fixed record on the worker's private error pipe at exit. Base only
//! prints its own vocabulary and numbers, never text supplied by the worker.
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    Done,
    Start,
    EventRead,
    AclRead,
    EventParsing,
    Links,
    ScanStart,
    ScanStop,
    HostRunner,
    BaseSocket,
    TimeLimit,
    Panic,
    UsbWrite,
    Cleanup,
    Phone,
}

const REASONS: &[&str] = &[
    "done",
    "start",
    "event read",
    "ACL read",
    "event parsing",
    "links",
    "scan start",
    "scan stop",
    "host runner",
    "Base socket",
    "time limit",
    "panic",
    "USB write",
    "cleanup",
    "phone",
];

const FILES: &[&str] = &[
    "other",
    "main.rs",
    "lib.rs",
    "survey.rs",
    "usb.rs",
    "wire.rs",
    "device.rs",
    "remote.rs",
    "bonds.rs",
    "clean.rs",
    "descriptor.rs",
    "parameters.rs",
    "passive.rs",
    "sandbox.rs",
    "host.rs",
    "scan.rs",
    "controller.rs",
    "event.rs",
    "connection.rs",
    "channel_manager.rs",
    "mod.rs",
];

pub fn source(file: &str) -> u8 {
    let name = file.rsplit('/').next().unwrap_or("");
    FILES.iter().position(|&f| name == f).unwrap_or(0) as u8
}

pub const SIZE: usize = 18;
pub struct Report(pub [u8; SIZE]);

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [
            reason,
            file,
            a,
            b,
            c,
            d,
            lo,
            hi,
            scan,
            answered,
            status,
            retry,
            z0,
            z1,
            p0,
            p1,
            e0,
            e1,
        ] = self.0;
        let word = REASONS.get(reason as usize).unwrap_or(&"unknown");
        write!(f, "{word}")?;
        if reason == Reason::Panic as u8 {
            let file = FILES.get(file as usize).unwrap_or(&"other");
            write!(f, " {file}:{}", u32::from_le_bytes([a, b, c, d]))?;
        }
        if (lo, hi) != (0, 0) {
            write!(f, " command {:04x}", u16::from_le_bytes([lo, hi]))?;
            match scan {
                1 => write!(f, " start")?,
                2 => write!(f, " stop")?,
                _ => (),
            }
            if answered == 1 {
                write!(f, " status {status:02x}")?;
            } else {
                write!(f, " unanswered")?;
            }
        }
        write!(
            f,
            " retries {retry} empty {} partial {} skipped {}",
            u16::from_le_bytes([z0, z1]),
            u16::from_le_bytes([p0, p1]),
            u16::from_le_bytes([e0, e1])
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worker_cannot_supply_log_text() {
        let mut raw = [b'x'; SIZE];
        raw[0] = Reason::Panic as u8;
        raw[1] = source("/private/usb.rs");
        let text = Report(raw).to_string();
        assert!(text.starts_with("panic usb.rs:"));
        assert!(!text.contains("private") && !text.contains("xxx"));
        assert_eq!(source("anything else"), 0);
        assert_eq!(Reason::Phone as usize + 1, REASONS.len());
    }
}
