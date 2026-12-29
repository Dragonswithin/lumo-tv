// SPDX-License-Identifier: GPL-2.0-or-later
//! Backing storage for an immutable I420 sample in the guest experiment.
use super::buffers::{Planes, Pool};
use std::io::{Read, Result};
use std::ops::Deref;

pub enum Pixels {
    Owned(Box<[u8]>),
    Shared(Planes),
}

impl Pixels {
    pub(super) fn read(input: &mut impl Read, length: usize, pool: Option<&Pool>) -> Result<Self> {
        if let Some(pool) = pool
            && let Some(slot) = pool.read(input, length)?
        {
            return Ok(Self::Shared(slot));
        }
        // A full pool leaves the input untouched. Preserve the old transport
        // for this sample. Never wait here holding up sound or a seek.
        let mut data = vec![0; length].into_boxed_slice();
        input.read_exact(&mut data)?;
        Ok(Self::Owned(data))
    }
}

impl Deref for Pixels {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes,
            Self::Shared(slot) => slot,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::{Frame, MAGIC, Message, PictureFormat};
    use std::io;
    use std::os::unix::fs::DirBuilderExt;

    #[test]
    fn the_fifth_picture_keeps_its_bytes_and_cannot_displace_a_held_slot() -> Result<()> {
        let path = std::env::temp_dir().join(format!("movie-pictures-{}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        let pool = Pool::create(&path)?;
        std::fs::remove_dir(&path)?;
        let page = Frame::read(MAGIC.as_slice().chain(io::repeat(0)))?;
        let receive = |i: u8| -> Result<_> {
            let mut bytes = b"LWV1\x20\0\x12\0\x01\0".to_vec();
            bytes.extend((0..864).map(|x| i.wrapping_add(x as u8)));
            bytes.push(0xad);
            let mut stream = bytes.as_slice();
            let Message::Picture(next) = Message::buffered(&mut stream, Some(&page), Some(&pool))?
            else {
                panic!("expected a picture")
            };
            assert_eq!(stream, &[0xad]);
            let video = next.video().unwrap();
            assert_eq!(video.format, PictureFormat::Full709);
            assert_eq!(&*video.planes, &bytes[10..874]);
            Ok(next)
        };
        let mut frames = (0..5).map(receive).collect::<Result<Vec<_>>>()?;
        for (i, frame) in frames.iter().enumerate() {
            let video = frame.video().unwrap();
            assert_eq!(video.planes[0], i as u8);
            assert_eq!(matches!(video.planes, Pixels::Shared(_)), i < 4);
        }
        let first = frames.remove(0);
        let held = first.clone();
        let Pixels::Shared(slot) = &first.video().unwrap().planes else {
            unreachable!()
        };
        let index = slot.slot();
        slot.begin()?;
        slot.release();
        drop(first);
        assert!(matches!(
            receive(5)?.video().unwrap().planes,
            Pixels::Owned(_)
        ));
        drop(held);
        let fresh = receive(6)?;
        assert!(matches!(&fresh.video().unwrap().planes, Pixels::Shared(p) if p.slot() == index));
        assert_eq!(frames[0].video().unwrap().planes[0], 1);
        Ok(())
    }
}
