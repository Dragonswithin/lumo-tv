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
    "queue.rs",
    "pipe.rs",
];

pub fn source(file: &str) -> u8 {
    let name = file.rsplit('/').next().unwrap_or("");
    FILES.iter().position(|&f| name == f).unwrap_or(0) as u8
}

// Twelve bytes for the exit site and controller, then nine original u32
// totals, five queue totals, then three pairs of event length counters.
// All counters are little-endian.
// Eight links leave room for recent disconnects beside four active links.
pub const LENGTHS: usize = 68;
pub const HEADER: usize = LENGTHS + 6 * 4;
pub const LINKS: usize = 8;
pub const SIZE: usize = HEADER + LINKS * 12;
const _: () = assert!(SIZE <= 384);
pub struct Report(pub [u8; SIZE]);

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [reason, file, a, b, c, d, lo, hi, scan, answered, status, ..] = self.0;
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
        let totals = self.0[12..LENGTHS].as_chunks::<4>().0;
        write!(f, " retries {}", u32::from_le_bytes(totals[0]))?;
        for (name, counts) in ["events", "ACL"]
            .into_iter()
            .zip(totals[1..9].as_chunks::<4>().0)
        {
            let [received, empty, partial, skipped] = counts.map(u32::from_le_bytes);
            write!(
                f,
                " {name} received {received} empty {empty} partial {partial} skipped {skipped}"
            )?;
        }
        let [interleaved, event_length, event_idle, acl_length, acl_idle] =
            [9, 10, 11, 12, 13].map(|i| u32::from_le_bytes(totals[i]));
        write!(
            f,
            " events interleaved {interleaved} wrong length {event_length} idle {event_idle} ACL wrong length {acl_length} idle {acl_idle}"
        )?;
        if matches!(self.0[11], 16 | 64) {
            write!(f, " read {}", self.0[11])?;
        }
        let lengths = self.0[LENGTHS..HEADER].as_chunks::<4>().0;
        let pairs = [0, 1, 2, 3, 4, 5].map(|i| u32::from_le_bytes(lengths[i]));
        let mismatches = pairs != [0; 6];
        if mismatches {
            // Receipt by the reader, after ordering. Each pair is below
            // 2 ms / at least 2 ms since the previous event transfer.
            let [short, short_late, full, full_late, other, other_late] = pairs;
            write!(
                f,
                " reader <2/2+ms got:need short:16 {short}/{short_late} 16:short {full}/{full_late} other {other}/{other_late}"
            )?;
        }
        let links = self.0[HEADER..].as_chunks::<12>().0;
        // Allow space for Base's prefix even when every count is saturated.
        // Share the timing headings for a long history so no link gets cut off.
        let verbose_limit = if mismatches { 4 } else { 6 };
        let compact = links.iter().filter(|l| matches!(l[7], 1 | 2)).count() > verbose_limit;
        if compact {
            write!(f, " (interval ms latency timeout ms connected)")?;
        }
        for (i, &[a, b, c, d, e, g, reason, state, h, j, k, l]) in links.iter().enumerate() {
            let interval = u32::from(u16::from_le_bytes([a, b])) * 5; // 1.25 ms units
            let latency = u16::from_le_bytes([c, d]);
            let timeout = u32::from(u16::from_le_bytes([e, g])) * 10;
            let seconds = u32::from_le_bytes([h, j, k, l]);
            match state {
                1 => write!(f, " link {} active", i + 1)?,
                2 => write!(f, " link {} reason {reason:02x}", i + 1)?,
                _ => continue,
            }
            let ms = interval / 4;
            let fraction = interval % 4 * 25;
            if compact {
                write!(f, " {ms}.{fraction:02} {latency} {timeout} {seconds}s")?;
            } else {
                write!(
                    f,
                    " interval {ms}.{fraction:02}ms latency {latency} timeout {timeout}ms connected {seconds}s"
                )?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_links_and_saturated_totals_fit_one_log_entry() {
        let mut raw = [255; SIZE];
        raw[0] = Reason::Panic as u8;
        raw[1] = source("channel_manager.rs");
        raw[8] = 1;
        raw[11] = 64;
        for i in 0..LINKS {
            raw[HEADER + i * 12 + 7] = 2;
            let line = format!("<6>lumo: Bluetooth worker {}\n", Report(raw));
            assert!(line.len() <= 960);
            assert!(line.contains(" read 64 "));
            assert_eq!(line.matches(" reason ff ").count(), i + 1);
            assert_eq!(line.matches("4294967295s").count(), i + 1);
            assert!(line.contains("ACL wrong length 4294967295 idle 4294967295"));
            assert!(line.contains("short:16 4294967295/4294967295"));
            assert!(line.ends_with("4294967295s\n"));
        }
    }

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
