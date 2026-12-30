// SPDX-License-Identifier: GPL-2.0-or-later
//! The parent owns discovery and passes only the already claimed
//! interface 0. No USB configuration, firmware commands or device reset.
use bt_hci::transport::PacketKind;
use bt_hci::{FromHciBytes, event::Event};
use lumo_bluetooth::diagnostics;
use lumo_bluetooth::wire::{self, Wire};
#[path = "usb/queue.rs"]
mod queue;
#[cfg(any(target_arch = "arm", test))]
pub(crate) use queue::{DISCARD, REAP, SUBMIT};
use std::fs::File;
use std::io::{self, Error, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[repr(C)]
struct Control {
    kind: u8,
    request: u8,
    value: u16,
    interface: u16,
    length: u16,
    millis: u32,
    data: *const u8,
}
#[repr(C)]
struct Transfer {
    endpoint: u32,
    length: u32,
    millis: u32,
    data: *const u8,
}
fn checked(result: i32) -> io::Result<usize> {
    usize::try_from(result).map_err(|_| Error::last_os_error())
}
#[cfg(any(target_arch = "arm", test))]
pub(crate) const CONTROL: u32 = libc::_IOWR::<Control>(USB, 0) as u32;
#[cfg(any(target_arch = "arm", test))]
pub(crate) const BULK: u32 = libc::_IOWR::<Transfer>(USB, 2) as u32;
const USB: u32 = b'U' as u32;
fn send(file: &File, kind: PacketKind, bytes: &[u8]) -> io::Result<()> {
    let count = match kind {
        PacketKind::Cmd => {
            let mut command = Control {
                kind: 0x20,
                request: 0,
                value: 0,
                interface: 0,
                length: bytes.len() as u16,
                millis: 1200,
                data: bytes.as_ptr(),
            };
            // SAFETY: USBDEVFS_CONTROL sends exactly the given read-only bytes.
            checked(unsafe {
                libc::ioctl(
                    file.as_raw_fd(),
                    libc::_IOWR::<Control>(USB, 0),
                    &raw mut command,
                )
            })?
        }
        PacketKind::AclData => {
            let mut acl = Transfer {
                endpoint: 2,
                length: bytes.len() as u32,
                millis: 1200,
                data: bytes.as_ptr(),
            };
            // SAFETY: USBDEVFS_BULK sends to an OUT endpoint within this slice.
            checked(unsafe {
                libc::ioctl(
                    file.as_raw_fd(),
                    libc::_IOWR::<Transfer>(USB, 2),
                    &raw mut acl,
                )
            })?
        }
        _ => return Err(ErrorKind::InvalidData.into()),
    };
    if count != bytes.len() {
        return Err(ErrorKind::WriteZero.into());
    }
    Ok(())
}

const IDLE: Duration = Duration::from_millis(100);

/// USB transfer boundaries can fall inside one HCI packet. Do not
/// search inside a transfer for a new header, especially in HID data.
/// A complete event ending on a full 16-byte interrupt packet may be
/// followed by one stray byte. Retaining it makes the next LE event
/// code (0x3e) look like a length of 62. A short interrupt transfer
/// ends a packet, so one byte alone cannot start a two-byte header.
/// Within a pending event a one-byte final transfer is legitimate.
#[derive(Default)]
struct Reader {
    events: bool,
    bytes: Vec<u8>,
    gap: bool,
    deadline: Option<Instant>,
    discarded: u8,
    empty_since: Option<Instant>,
    last_event: Option<Instant>,
    after_full: bool,
}

impl Reader {
    fn size(&self, data: &[u8]) -> Option<usize> {
        match data {
            [_, n, ..] if self.events => Some(2 + usize::from(*n)),
            [_, _, a, b, ..] => Some(4 + usize::from(u16::from_le_bytes([*a, *b]))),
            _ => None,
        }
    }

    /// A new transfer after a gap may begin the next packet instead of
    /// finishing the last one. Be stricter here than on a healthy link.
    fn starts(&self, data: &[u8]) -> bool {
        let Some(size) = self.size(data) else {
            return false;
        };
        if size < data.len() || size > 259 {
            return false;
        }
        if self.events {
            // Disconnect, encryption, command complete or status, hardware
            // error, completed packets, key refresh and LE meta events.
            // An interrupt shorter than the endpoint maximum ends here.
            if data.len() < 16 && size != data.len() {
                return false;
            }
            return matches!(
                data,
                [0x05 | 0x08 | 0x0f, 4, ..]
                    | [0x0e, 4..=255, ..]
                    | [0x10, 1, ..]
                    | [0x13, 5..=255, ..]
                    | [0x30, 3, ..]
                    | [0x3e, 1..=255, 1..=255, ..]
            );
        }
        // Resume only on a first ACL fragment with an L2CAP header. A
        // continuation of a lost packet cannot safely start a new one.
        let [lo, hi, _, _, a, b, c, d, ..] = data else {
            return false;
        };
        let handle = u16::from_le_bytes([*lo, *hi]);
        matches!(handle >> 12, 0 | 2)
            && handle & 0xfff <= 0xeff
            && u16::from_le_bytes([*c, *d]) != 0
            && 8 + usize::from(u16::from_le_bytes([*a, *b])) >= size
    }

    fn discard(&mut self) -> io::Result<()> {
        diagnostics::partial(self.events);
        self.bytes.clear();
        self.after_full = false;
        self.deadline = None;
        self.gap = false;
        self.discarded += 1;
        // Even a maximum length event spans at most 17 interrupt
        // transfers. A second whole packet without framing is a fault.
        if self.discarded >= 34 {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    fn receive(&mut self, input: io::Result<&[u8]>, now: Instant) -> io::Result<Option<Vec<u8>>> {
        // Reader receipt after queue reordering, not bus or controller time.
        // A batch of released completions may share one timestamp. Include
        // successful empty transfers and interleaved events, never errors.
        let after_full = std::mem::take(&mut self.after_full);
        let previous = if self.events && input.is_ok() {
            self.last_event.replace(now)
        } else {
            None
        };
        if matches!(input, Ok([])) {
            diagnostics::empty(self.events);
            let first = *self.empty_since.get_or_insert(now);
            if now.duration_since(first) >= Duration::from_secs(1) {
                return Err(ErrorKind::TimedOut.into());
            }
            // A healthy endpoint blocks. Bound CPU use if it instead
            // completes immediately with zero bytes.
            std::thread::sleep(Duration::from_millis(2));
            return Ok(None);
        }
        self.empty_since = None;
        let data = match input {
            Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::TimedOut) => {
                self.gap = !self.events && !self.bytes.is_empty();
                return Ok(None);
            }
            other => other?,
        };
        if self.events {
            if data.len() == 1 && self.bytes.is_empty() {
                diagnostics::stray(after_full);
                return Ok(None);
            }
            let expected = self
                .size(&self.bytes)
                .map(|size| (size - self.bytes.len()).min(16));
            if let Some(expected) = expected
                && data.len() != expected
            {
                // Only an impossible continuation length permits inspecting
                // event headers here. The expected tail is always payload.
                if self.size(data) == Some(data.len())
                    && !matches!(
                        Event::from_hci_bytes_complete(data),
                        Err(_) | Ok(Event::Unknown { .. })
                    )
                {
                    diagnostics::interleaved();
                    // We finish scanning before creating a link. Once the
                    // controller accepts LE Create Connection, a pending
                    // report must not absorb the start of Connection Complete.
                    if matches!(data, [0x0f, 4, 0, _, 0x0d, 0x20])
                        && matches!(self.bytes.as_slice(), [0x3e, _, 2 | 11 | 13, ..])
                    {
                        self.discard()?;
                    }
                    return Ok(Some(data.to_vec()));
                }
                diagnostics::wrong_length(true);
                diagnostics::event_mismatch(&self.bytes, data.len());
                if let Some(previous) = previous {
                    diagnostics::event_length(
                        expected,
                        data.len(),
                        now.saturating_duration_since(previous),
                    );
                }
                self.discard()?;
                if data.len() != 16 || self.size(data).is_none_or(|n| n <= 16) || !self.starts(data)
                {
                    return Ok(None);
                }
            }
        } else {
            // Bulk transfers are not required to fill a 16-byte interrupt
            // packet. Preserve the ACL boundary and continuation checks.
            let over = self
                .size(&self.bytes)
                .is_some_and(|size| self.bytes.len() + data.len() > size);
            if over {
                diagnostics::wrong_length(false);
            }
            if self.gap
                && matches!(data, [_, 0x10..=0x1f, ..])
                && self.size(data) == Some(data.len())
            {
                self.discard()?;
                return Ok(None);
            }
            if (self.gap || over) && self.starts(data) {
                self.discard()?;
            }
        }
        self.gap = false;
        if self.discarded != 0 && self.bytes.is_empty() && !self.starts(data) {
            self.discard()?;
            return Ok(None);
        }
        if self.bytes.len() + data.len() > 259 {
            self.discard()?;
            return Ok(None);
        }
        self.bytes.extend_from_slice(data);
        self.deadline = Some(now + IDLE);
        let Some(size) = self.size(&self.bytes) else {
            return Ok(None);
        };
        if size > 259 || self.bytes.len() > size {
            self.discard()?;
        } else if self.bytes.len() == size {
            self.after_full = self.events && size.is_multiple_of(16);
            self.discarded = 0;
            self.deadline = None;
            return Ok(Some(std::mem::take(&mut self.bytes)));
        }
        Ok(None)
    }
}

/// Set up the stop signal before installing the filter. No radio traffic
/// or worker threads until the sandbox succeeds. The two queues have to
/// be full before the controller can answer the first command.
pub fn open(sandbox: impl FnOnce() -> io::Result<()>) -> io::Result<(Wire, queue::ReaderThread)> {
    // SAFETY: the launcher supplies a live descriptor at 3. Test it before
    // allocating another descriptor so a missing one cannot be replaced.
    checked(unsafe { libc::fcntl(3, libc::F_GETFD) })?;
    // SAFETY: the launcher transfers sole ownership of the descriptor.
    let usb = Arc::new(unsafe { File::from_raw_fd(3) });
    let stop = queue::signal()?;
    sandbox()?;
    let writer = usb.clone();
    let (wire, inbox) = wire::channel(move |kind, bytes| send(&writer, kind, bytes));
    let reader = queue::start(usb, stop, inbox)?;
    Ok((wire, reader))
}

#[cfg(test)]
#[path = "usb/pieces.rs"]
mod pieces;

#[cfg(test)]
mod tests {
    use super::*;

    fn event(size: usize) -> Vec<u8> {
        let mut data = vec![0; size];
        data[..4].copy_from_slice(&[0x3e, (size - 2) as u8, 2, 1]);
        data[12] = (size - 14) as u8;
        data[13..17].copy_from_slice(&[3, 3, 18, 24]);
        data[size - 1] = 190;
        data
    }

    const ACL: [u8; 16] = [1, 32, 12, 0, 8, 0, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    const COMPLETE: [u8; 6] = [0x0e, 4, 1, 0x0c, 0x20, 0];

    fn reader(events: bool) -> Reader {
        Reader {
            events,
            ..Reader::default()
        }
    }

    #[test]
    fn empty_transfers_inside_packets_keep_real_data_including_a_split_bulk_header() {
        let now = Instant::now();
        for (events, packet) in [(true, event(32)), (false, ACL.to_vec())] {
            let mut input = reader(events);
            // Only bulk accepts a split header. LE ACL here is at most
            // 27 data bytes plus four header bytes on a 512-byte endpoint.
            for &split in if events { &[16][..] } else { &[1, 8][..] } {
                assert!(input.receive(Ok(&[]), now).unwrap().is_none());
                assert!(input.receive(Ok(&packet[..split]), now).unwrap().is_none());
                assert!(input.receive(Ok(&[]), now).unwrap().is_none());
                let mut got = None;
                for part in packet[split..].chunks(16) {
                    assert!(got.is_none());
                    got = input.receive(Ok(part), now).unwrap();
                }
                assert!(got.as_ref() == Some(&packet));
            }
        }
    }

    #[test]
    fn full_le_acl_payload_is_short_on_the_bulk_endpoint() {
        let mut acl = [0; 31];
        acl[..8].copy_from_slice(&[1, 32, 27, 0, 23, 0, 4, 0]);
        let mut input = reader(false);
        let now = Instant::now();
        assert_eq!(input.receive(Ok(&acl), now).unwrap().unwrap(), acl);
        assert!(!input.after_full);
        assert!(input.receive(Ok(&acl[..1]), now).unwrap().is_none());
        assert_eq!(input.receive(Ok(&acl[1..]), now).unwrap().unwrap(), acl);
    }

    #[test]
    fn only_continuous_empty_successes_expire_after_one_second() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        for events in [true, false] {
            let mut input = reader(events);
            input.receive(Ok(&[]), at(0)).unwrap();
            input
                .receive(Err(ErrorKind::TimedOut.into()), at(500))
                .unwrap();
            input.receive(Ok(&[]), at(1000)).unwrap();
            input.receive(Ok(&[]), at(1999)).unwrap();
            let error = input.receive(Ok(&[]), at(2000)).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::TimedOut);
        }
    }

    #[test]
    fn a_late_remainder_is_kept_but_a_new_event_does_not_fill_a_gap() {
        let now = Instant::now();
        let mut input = reader(true);
        let ad = event(32);
        input.receive(Ok(&ad[..16]), now).unwrap();
        input
            .receive(Err(ErrorKind::Interrupted.into()), now)
            .unwrap();
        input.receive(Err(ErrorKind::TimedOut.into()), now).unwrap();
        let got = input.receive(Ok(&ad[16..]), now).unwrap();
        assert!(got.as_ref() == Some(&ad));

        // An interrupted read is not proof that a fragment was lost.
        // An exact fit is tested separately with a payload shaped like
        // a reply. A different length can carry a complete event.
        for size in [20, 32] {
            let mut input = reader(true);
            input.receive(Ok(&event(size)[..16]), now).unwrap();
            input.receive(Err(ErrorKind::TimedOut.into()), now).unwrap();
            let got = input.receive(Ok(&COMPLETE), now).unwrap();
            assert!(got.as_deref() == Some(COMPLETE.as_slice()));
        }
    }

    #[test]
    fn only_successful_event_transfers_set_the_reader_clock() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut input = reader(true);
        input.receive(Ok(&event(32)[..16]), now).unwrap();
        assert_eq!(input.last_event, Some(now));
        input
            .receive(Err(ErrorKind::TimedOut.into()), at(1))
            .unwrap();
        assert_eq!(input.last_event, Some(now));
        input.receive(Ok(&[]), at(2)).unwrap();
        assert_eq!(input.last_event, Some(at(2)));
        let reply = input.receive(Ok(&COMPLETE), at(4)).unwrap();
        assert_eq!(reply.as_deref(), Some(COMPLETE.as_slice()));
        assert_eq!(input.last_event, Some(at(4)));
        assert_eq!(input.discarded, 0);
        input.receive(Ok(&[0; 3]), at(5)).unwrap();
        assert_eq!(input.discarded, 1);
        let mut acl = reader(false);
        acl.receive(Ok(&ACL), now).unwrap();
        assert_eq!(acl.last_event, None);
    }

    #[test]
    fn a_damaged_acl_record_cannot_turn_a_continuation_into_input() {
        let now = Instant::now();
        let mut input = reader(false);
        input.receive(Ok(&ACL[..8]), now).unwrap();
        input.receive(Err(ErrorKind::TimedOut.into()), now).unwrap();
        let continuation = [1, 16, 4, 0, 0, 0, 0, 0];
        let mut embedded = vec![0];
        embedded.extend(ACL);
        for bad in [continuation.as_slice(), &continuation, &embedded] {
            assert!(input.receive(Ok(bad), now).unwrap().is_none());
        }
        assert_eq!(input.discarded, 3);
        let got = input.receive(Ok(&ACL), now).unwrap();
        assert!(got.as_deref() == Some(ACL.as_slice()));
        assert_eq!(input.discarded, 0);
    }

    #[test]
    fn malformed_streams_do_not_spin_and_real_errors_end_the_reader() {
        let now = Instant::now();
        let mut input = reader(false);
        let bad = [1, 32, 0, 1];
        for _ in 0..33 {
            assert!(input.receive(Ok(&bad), now).unwrap().is_none());
        }
        assert!(input.receive(Ok(&bad), now).is_err());
        let mut input = reader(true);
        let error = input
            .receive(Err(ErrorKind::BrokenPipe.into()), now)
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BrokenPipe);
    }
}
