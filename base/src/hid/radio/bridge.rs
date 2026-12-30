// SPDX-License-Identifier: GPL-2.0-or-later
//! Carry one opaque TLS stream between the two private sockets. Only
//! Phone Control authenticates callers and reads requests. No address,
//! credentials, bytes or channel identifiers go to a log or screen.
use super::{Read, Result, UnixStream, Write};
use lumo_line::transport::{self, Frame, LIMIT, PHONE};
use std::io::ErrorKind;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_millis(300);

pub(super) struct Bridge {
    pub wire: UnixStream,
    pub phone: Option<UnixStream>,
    pub address: Option<[u8; 6]>,
    pub flags: u8,
    last: u32,
    reply: transport::Replies,
    recognized: bool,
    // A partial frame must not hold up a key, shutdown or a mode change.
    partial: Vec<u8>,
}

impl Bridge {
    pub fn new(wire: UnixStream) -> Result<Self> {
        wire.set_write_timeout(Some(TIMEOUT))?;
        Ok(Self {
            wire,
            phone: None,
            address: None,
            flags: 0,
            last: 0,
            reply: Default::default(),
            recognized: false,
            partial: Vec::new(),
        })
    }

    pub fn mode(&mut self, flags: u8) -> Result<()> {
        if flags & PHONE == 0 {
            self.phone = None;
            self.address = None;
        }
        self.flags = flags;
        transport::write(&mut self.wire, &Frame::Mode(flags))
    }

    /// Whether a phone with a valid key is there now.
    pub fn has_phone(&self) -> bool {
        self.recognized && self.phone.is_some()
    }

    fn close(&mut self, id: u32) -> Result<()> {
        if id == self.last {
            self.phone = None;
        }
        transport::write(&mut self.wire, &Frame::Close(id))
    }

    /// Transfer at most one block per poll. Stop at EOF or a failed
    /// write. A new channel never inherits a request from the old one.
    pub fn read_phone(&mut self) -> Result<()> {
        let Some(pipe) = &mut self.phone else {
            return Ok(());
        };
        let mut bytes = [0; LIMIT];
        match self.reply.take(pipe, &mut bytes) {
            Err(_) => self.close(self.last),
            Ok(None) => Ok(()),
            Ok(Some((n, known))) => {
                if known && !self.recognized {
                    self.recognized = true;
                    transport::write(&mut self.wire, &Frame::Recognized(self.last))?;
                }
                transport::write(&mut self.wire, &Frame::Data(self.last, bytes[..n].to_vec()))
            }
        }
    }

    pub fn read_radio(&mut self) -> Result<()> {
        // Read at most the remainder of this frame. The stream may be
        // split anywhere, even within the fixed seven-byte header.
        let mut buf = [0; LIMIT + 7];
        let need = if self.partial.len() < 7 {
            7
        } else {
            7 + usize::from(u16::from_be_bytes([self.partial[5], self.partial[6]]))
        };
        if need > buf.len() || need <= self.partial.len() {
            return Err(ErrorKind::InvalidData.into());
        }
        let n = self.wire.read(&mut buf[..need - self.partial.len()])?;
        if n == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        self.partial.extend_from_slice(&buf[..n]);
        if self.partial.len() < 7 {
            return Ok(());
        }
        let length = usize::from(u16::from_be_bytes([self.partial[5], self.partial[6]]));
        if length > LIMIT {
            return Err(ErrorKind::InvalidData.into());
        }
        if self.partial.len() < 7 + length {
            return Ok(());
        }
        let frame = transport::read(&mut self.partial.as_slice())?;
        self.partial.clear();
        self.accept(frame, || UnixStream::connect("/tmp/lumo-phone/bluetooth"))
    }

    fn accept(&mut self, frame: Frame, connect: impl FnOnce() -> Result<UnixStream>) -> Result<()> {
        match frame {
            Frame::Address(a) if self.flags & PHONE != 0 => self.address = Some(a),
            Frame::Open(id) => {
                if id <= self.last {
                    if id == self.last && self.phone.is_some() {
                        return Err(ErrorKind::InvalidData.into());
                    }
                    return self.close(id);
                }
                if self.phone.is_some() {
                    return Err(ErrorKind::InvalidData.into());
                }
                self.last = id;
                self.reply = Default::default();
                self.recognized = false;
                if self.address.is_none() {
                    return self.close(id);
                }
                match connect() {
                    Ok(pipe) if pipe.set_write_timeout(Some(TIMEOUT)).is_ok() => {
                        self.phone = Some(pipe)
                    }
                    _ => return self.close(id),
                }
            }
            Frame::Close(id) if id == self.last => self.phone = None,
            Frame::Data(id, bytes) if id == self.last => {
                if let Some(pipe) = &mut self.phone
                    && pipe.write_all(&bytes).is_err()
                {
                    return self.close(id);
                }
            }
            Frame::Mode(_) | Frame::Recognized(_) => return Err(ErrorKind::InvalidData.into()),
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::transport::{AWAKE, INPUTS};

    #[test]
    fn incomplete_headers_and_late_bytes_never_cross_visits() {
        let (wire, mut child) = UnixStream::pair().unwrap();
        let mut b = Bridge::new(wire).unwrap();
        b.mode(PHONE | AWAKE).unwrap();
        assert!(transport::read(&mut child).unwrap() == Frame::Mode(PHONE | AWAKE));
        let mut msg = vec![];
        transport::write(&mut msg, &Frame::Address([0xc1; 6])).unwrap();
        for byte in msg {
            child.write_all(&[byte]).unwrap();
            b.read_radio().unwrap();
        }
        assert_eq!(b.address, Some([0xc1; 6]));
        let (stream, mut client) = UnixStream::pair().unwrap();
        b.accept(Frame::Open(1), || Ok(stream)).unwrap();
        let mut sender = transport::Replies::default();
        sender.send(&mut client, &[5; LIMIT], false).unwrap();
        b.read_phone().unwrap();
        b.read_phone().unwrap();
        assert!(transport::read(&mut child).unwrap() == Frame::Data(1, vec![5; LIMIT]));
        for n in [7, 8] {
            sender.send(&mut client, &[n], true).unwrap();
            b.read_phone().unwrap();
            b.read_phone().unwrap();
            if n == 7 {
                assert!(transport::read(&mut child).unwrap() == Frame::Recognized(1));
            }
            assert!(transport::read(&mut child).unwrap() == Frame::Data(1, vec![n]));
        }
        assert!(b.accept(Frame::Recognized(1), || panic!()).is_err());
        client.write_all(&[0x80]).unwrap();
        b.read_phone().unwrap();
        b.mode(PHONE).unwrap();
        assert!(transport::read(&mut child).unwrap() == Frame::Mode(PHONE));
        b.accept(Frame::Data(1, vec![6]), || panic!()).unwrap();
        let mut answer = [0];
        client.read_exact(&mut answer).unwrap();
        assert_eq!(answer, [6]);
        b.mode(INPUTS | AWAKE).unwrap();
        assert!(transport::read(&mut child).unwrap() == Frame::Mode(INPUTS | AWAKE));
        assert!(b.address.is_none() && b.phone.is_none());
        assert_eq!(client.read(&mut answer).unwrap(), 0);
        b.accept(Frame::Open(2), || panic!()).unwrap();
        assert!(transport::read(&mut child).unwrap() == Frame::Close(2));
        b.mode(PHONE).unwrap();
        assert!(transport::read(&mut child).unwrap() == Frame::Mode(PHONE));
        b.accept(Frame::Address([0xc2; 6]), || panic!()).unwrap();
        let (stream, mut next) = UnixStream::pair().unwrap();
        b.accept(Frame::Open(3), || Ok(stream)).unwrap();
        sender.send(&mut next, &[10], false).unwrap();
        b.read_phone().unwrap();
        b.read_phone().unwrap();
        assert!(transport::read(&mut child).unwrap() == Frame::Data(3, vec![10]));
        b.accept(Frame::Close(1), || panic!()).unwrap();
        b.accept(Frame::Data(1, vec![9]), || panic!()).unwrap();
        b.accept(Frame::Data(3, vec![8]), || panic!()).unwrap();
        next.read_exact(&mut answer).unwrap();
        assert_eq!(answer, [8]);
        drop(next);
        b.read_phone().unwrap();
        assert!(transport::read(&mut child).unwrap() == Frame::Close(3));
    }
}
