// SPDX-License-Identifier: GPL-2.0-or-later
//! The private Base ↔ Bluetooth stream. One reader and one writer in
//! each process. Payloads are opaque, never for formatting or logging.
use std::io::{self, ErrorKind, Read, Write};

pub const INPUTS: u8 = 1;
pub const PHONE: u8 = 2;
pub const AWAKE: u8 = 4;
pub const LIMIT: usize = 512;
/// The channel (PSM) over LE on which a phone finds this stream. The Bluetooth worker opens
/// it, and the code for a first pairing names it.
pub const CHANNEL: u8 = 129;

/// On the private socket from Phone Control to Base only, prefix each
/// reply chunk with its length and one bit for a recognized controller.
/// The opposite direction and both directions over LE are plain TLS bytes.
/// Keep partial headers across nonblocking writes and short reads.
#[derive(Default)]
pub struct Replies {
    head: [u8; 2],
    done: usize,
    left: usize,
}

impl Replies {
    pub fn send(&mut self, out: &mut impl Write, data: &[u8], known: bool) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        if self.left == 0 {
            self.left = data.len().min(LIMIT);
            self.head = (self.left as u16 | (u16::from(known) << 15)).to_be_bytes();
            self.done = 0;
        }
        while self.done < 2 {
            let n = out.write(&self.head[self.done..])?;
            if n == 0 {
                return Err(ErrorKind::WriteZero.into());
            }
            self.done += n;
        }
        let n = out.write(&data[..self.left.min(data.len())])?;
        if n == 0 {
            return Err(ErrorKind::WriteZero.into());
        }
        self.left -= n;
        Ok(n)
    }

    /// At most one read per call. None means only header bytes arrived.
    pub fn take(
        &mut self,
        input: &mut impl Read,
        data: &mut [u8; LIMIT],
    ) -> io::Result<Option<(usize, bool)>> {
        if self.left == 0 {
            let n = input.read(&mut self.head[self.done..])?;
            if n == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            self.done += n;
            if self.done == 2 {
                self.left = (u16::from_be_bytes(self.head) & 0x7fff) as usize;
                if !(1..=LIMIT).contains(&self.left) {
                    return Err(ErrorKind::InvalidData.into());
                }
                self.done = 0;
            }
            return Ok(None);
        }
        let n = input.read(&mut data[..self.left])?;
        if n == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.left -= n;
        Ok(Some((n, self.head[0] & 0x80 != 0)))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Frame {
    /// Current inputs, remote and screen state. Only Base sends this.
    Mode(u8),
    /// Static random address, most significant byte first.
    Address([u8; 6]),
    /// One new channel. A number is never reused within this stream.
    Open(u32),
    Data(u32, Vec<u8>),
    /// Phone Control has verified this channel's existing controller.
    /// No identity or request details leave that service.
    Recognized(u32),
    Close(u32),
}

fn valid(flags: u8) -> bool {
    flags & !(INPUTS | PHONE | AWAKE) == 0
}

pub fn read(reader: &mut impl Read) -> io::Result<Frame> {
    let mut head = [0; 7];
    reader.read_exact(&mut head)?;
    let [op, a, b, c, d, x, y] = head;
    let id = u32::from_be_bytes([a, b, c, d]);
    let len = u16::from_be_bytes([x, y]) as usize;
    match (op, id, len) {
        (b'M', 0, 1) => {
            let mut body = [0];
            reader.read_exact(&mut body)?;
            if !valid(body[0]) {
                return Err(ErrorKind::InvalidData.into());
            }
            Ok(Frame::Mode(body[0]))
        }
        (b'A', 0, 6) => {
            let mut bytes = [0; 6];
            reader.read_exact(&mut bytes)?;
            Ok(Frame::Address(bytes))
        }
        (b'O', 1.., 0) => Ok(Frame::Open(id)),
        (b'R', 1.., 0) => Ok(Frame::Recognized(id)),
        (b'C', 1.., 0) => Ok(Frame::Close(id)),
        (b'D', 1.., 1..=LIMIT) => {
            let mut body = vec![0; len];
            reader.read_exact(&mut body)?;
            Ok(Frame::Data(id, body))
        }
        _ => Err(ErrorKind::InvalidData.into()),
    }
}

pub fn write(writer: &mut impl Write, frame: &Frame) -> io::Result<()> {
    let (op, id, payload): (u8, u32, &[u8]) = match frame {
        Frame::Mode(flags) if valid(*flags) => (b'M', 0, std::slice::from_ref(flags)),
        Frame::Address(bytes) => (b'A', 0, bytes),
        Frame::Open(id) if *id != 0 => (b'O', *id, &[]),
        Frame::Recognized(id) if *id != 0 => (b'R', *id, &[]),
        Frame::Close(id) if *id != 0 => (b'C', *id, &[]),
        Frame::Data(id, bytes) if *id != 0 && (1..=LIMIT).contains(&bytes.len()) => {
            (b'D', *id, bytes)
        }
        _ => return Err(ErrorKind::InvalidInput.into()),
    };
    let [a, b, c, d] = id.to_be_bytes();
    let [x, y] = (payload.len() as u16).to_be_bytes();
    writer.write_all(&[op, a, b, c, d, x, y])?;
    writer.write_all(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_write_cannot_change_the_flag_or_split_the_tls_stream() {
        let mut writer = Replies::default();
        let mut first = [0; 1];
        assert_eq!(
            writer
                .send(&mut first.as_mut_slice(), &[7; 2], false)
                .unwrap_err()
                .kind(),
            ErrorKind::WriteZero
        );
        let mut tail = [0; 2];
        assert_eq!(
            writer
                .send(&mut tail.as_mut_slice(), &[7; 2], true)
                .unwrap(),
            1
        );
        let mut rest = Vec::new();
        assert_eq!(writer.send(&mut rest, &[7], true).unwrap(), 1);
        assert_eq!(writer.send(&mut rest, &[8; 513], true).unwrap(), 512);
        let mut reader = Replies::default();
        let mut data = [0; LIMIT];
        let mut flags = Vec::new();
        for b in first.into_iter().chain(tail).chain(rest) {
            if let Some((n, flag)) = reader.take(&mut &[b][..], &mut data).unwrap() {
                assert_eq!(n, 1);
                assert_eq!(data[0], if flag { 8 } else { 7 });
                flags.push(flag);
            }
        }
        assert_eq!(flags.len(), LIMIT + 2);
        assert_eq!(&flags[..2], &[false, false]);
        assert!(flags[2..].iter().all(|f| *f));
        for invalid in [[0x80, 0], [0x82, 1]] {
            assert!(
                Replies::default()
                    .take(&mut invalid.as_slice(), &mut data)
                    .is_err()
            );
        }
    }

    #[test]
    fn binary_frames_are_bounded_and_keep_stream_boundaries() {
        let frames = [
            Frame::Mode(AWAKE | INPUTS | PHONE),
            Frame::Address([1, 2, 3, 4, 5, 6]),
            Frame::Open(258),
            Frame::Data(258, vec![0; LIMIT]),
            Frame::Recognized(258),
            Frame::Close(258),
        ];
        let mut bytes = Vec::new();
        for item in &frames {
            write(&mut bytes, item).unwrap();
        }
        assert!(bytes[21..28] == [b'O', 0, 0, 1, 2, 0, 0]);
        let mut stream = bytes.as_slice();
        for expected in frames {
            assert!(read(&mut stream).is_ok_and(|item| item == expected));
        }
        assert!(stream.is_empty());
        for item in [
            Frame::Mode(8),
            Frame::Open(0),
            Frame::Data(1, vec![]),
            Frame::Data(1, vec![0; LIMIT + 1]),
        ] {
            assert!(write(&mut Vec::new(), &item).is_err());
        }
        for mut stream in [
            &[b'M', 0, 0, 0, 0, 0, 1, 8][..],
            &[b'D', 0, 0, 0, 1, 2, 1],
            &[b'A', 0, 0, 0, 0, 0, 6, 1],
            &[b'C', 0, 0, 0, 0, 0, 0],
        ] {
            assert!(read(&mut stream).is_err());
        }
    }
}
