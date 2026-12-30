// SPDX-License-Identifier: GPL-2.0-or-later
//! The private Base ↔ Bluetooth stream. One reader and one writer in
//! each process. Payloads are opaque, never for formatting or logging.
use std::io::{self, ErrorKind, Read, Write};

pub const INPUTS: u8 = 1;
pub const PHONE: u8 = 2;
pub const AWAKE: u8 = 4;
pub const LIMIT: usize = 512;

#[derive(Clone, PartialEq, Eq)]
pub enum Frame {
    /// Current inputs, remote and screen state. Only Base sends this.
    Mode(u8),
    /// Static random address, most significant byte first.
    Address([u8; 6]),
    /// One new channel. A number is never reused within this stream.
    Open(u32),
    Data(u32, Vec<u8>),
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
    fn binary_frames_are_bounded_and_keep_stream_boundaries() {
        let frames = [
            Frame::Mode(AWAKE | INPUTS | PHONE),
            Frame::Address([1, 2, 3, 4, 5, 6]),
            Frame::Open(258),
            Frame::Data(258, vec![0; LIMIT]),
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
