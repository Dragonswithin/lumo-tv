// SPDX-License-Identifier: GPL-2.0-or-later
//! One software H.264 decoder in the isolated player. A decoded frame holds
//! a reference to FFmpeg's planes until it is displayed or discarded.
use crate::pictures::{Channel, Shape};
use std::ffi::{c_int, c_void};
use std::io::{ErrorKind, Result};
use std::ptr::{NonNull, null, null_mut};
use std::sync::Once;
use std::time::Duration;

/// Two thirds of a picture in 1080p without any compression. The connection also carries larger
/// packets, but only the TV's own decoder has a use for them.
const LARGEST: usize = 2 * 1024 * 1024;
/// FFmpeg's Annex B reader can reserve 4 KiB of bookkeeping per NAL
/// unit, even for a tiny slice. Permit one per KiB at this limit,
/// bounding those initial reserves to 8 MiB per decoding thread.
const UNITS: usize = LARGEST / 1024;

fn bounded_units(bytes: &[u8]) -> bool {
    // Short packets cannot hold too many three-byte start codes.
    if bytes.len() <= UNITS * 3 {
        return true;
    }
    let mut count = 0;
    let mut i = 2;
    while i < bytes.len() {
        if bytes[i] == 0 {
            i += 1;
        } else {
            if bytes[i] == 1 && bytes[i - 1] == 0 && bytes[i - 2] == 0 {
                count += 1;
                if count > UNITS {
                    return false;
                }
            }
            // A nonzero byte rules out both of the next two positions
            // as the end of 00 00 01. This also counts 00 00 00 01.
            i += 3;
        }
    }
    true
}

#[link(name = "castcodec", kind = "static")]
#[cfg_attr(target_arch = "arm", link(name = "avcodec", kind = "static"))]
#[cfg_attr(target_arch = "arm", link(name = "avutil", kind = "static"))]
#[cfg_attr(not(target_arch = "arm"), link(name = "avcodec"))]
#[cfg_attr(not(target_arch = "arm"), link(name = "avutil"))]
unsafe extern "C" {
    fn lumo_h264_quiet();
    fn lumo_h264_open() -> *mut c_void;
    fn lumo_h264_hurry(ctx: *mut c_void, is_late: c_int);
    fn lumo_h264_push(ctx: *mut c_void, bytes: *const u8, len: c_int, pts: i64) -> c_int;
    fn lumo_h264_next(
        ctx: *mut c_void,
        out: *mut *mut c_void,
        pts: *mut i64,
        shape: *mut c_int,
    ) -> c_int;
    #[cfg(test)]
    fn lumo_h264_copy(frame: *const c_void, pixels: *mut u8, len: c_int) -> c_int;
    fn lumo_h264_pack(
        frame: *const c_void,
        to: *mut u8,
        len: c_int,
        width: c_int,
        height: c_int,
    ) -> c_int;
    fn avcodec_free_context(ctx: *mut *mut c_void);
    fn av_frame_free(frame: *mut *mut c_void);
}

pub struct Decoder(NonNull<c_void>);

pub struct Frame {
    handle: NonNull<c_void>,
    pub shape: Shape,
    pub pts: i64,
}

impl Decoder {
    pub fn open() -> Result<Self> {
        static LOG: Once = Once::new();
        // SAFETY: silence the process-wide logger before any decoder
        // starts a worker. Keep sender data out of the TV logs.
        LOG.call_once(|| unsafe { lumo_h264_quiet() });
        // SAFETY: creates a new owned decoder, without external callbacks.
        let ctx = unsafe { lumo_h264_open() };
        Ok(Decoder(NonNull::new(ctx).ok_or(ErrorKind::Unsupported)?))
    }

    /// Whether the next packets are too late for all the work.
    pub fn hurry(&mut self, is_late: bool) {
        // SAFETY: only sets a number of the live decoder.
        unsafe { lumo_h264_hurry(self.0.as_ptr(), is_late.into()) };
    }

    /// Supply exactly one access unit. None drains delayed pictures at EOS.
    pub fn push(&mut self, packet: Option<(&[u8], i64)>) -> Result<()> {
        let (bytes, len, pts) = match packet {
            Some((data, stamp))
                if (4..=LARGEST).contains(&data.len())
                    && stamp != i64::MIN
                    && bounded_units(data) =>
            {
                (data.as_ptr(), data.len() as i32, stamp)
            }
            Some(_) => return Err(ErrorKind::InvalidData.into()),
            None => (null(), 0, 0),
        };
        // SAFETY: the live decoder takes a private copy before returning.
        if unsafe { lumo_h264_push(self.0.as_ptr(), bytes, len, pts) } < 0 {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    pub fn take(&mut self) -> Result<Option<Frame>> {
        let (mut raw, mut pts, mut description) = (null_mut(), i64::MIN, [0; 6]);
        // SAFETY: all outputs are valid for the call. Success transfers a
        // complete AVFrame with one reference, even if its format is rejected.
        let status = unsafe {
            lumo_h264_next(
                self.0.as_ptr(),
                &mut raw,
                &mut pts,
                description.as_mut_ptr(),
            )
        };
        match status {
            0 => return Ok(None),
            1 if !raw.is_null() => {}
            _ => return Err(ErrorKind::InvalidData.into()),
        }
        let [w, h, full, sd, num, den] = description;
        let Some(shape) = Shape::new([w, h, full, sd]).filter(|_| pts != i64::MIN) else {
            // SAFETY: raw holds the reference just received.
            unsafe { av_frame_free(&mut raw) };
            return Err(ErrorKind::InvalidData.into());
        };
        Ok(Some(Frame {
            handle: NonNull::new(raw).unwrap(),
            shape: shape.with_aspect(num, den),
            pts,
        }))
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: the only owner, with no further calls possible.
        unsafe { avcodec_free_context(&mut self.0.as_ptr()) };
    }
}

impl Frame {
    pub fn send(&self, screen: &mut Channel, ahead: Duration) -> Result<bool> {
        screen.publish_mapped(Some(self.shape), ahead, |pixels| {
            // SAFETY: the slot is writable for the exact packed picture
            // length and only lent after the previous reader's receipt.
            // The C adapter checks dimensions and the three source planes.
            let size = pixels.len() as c_int;
            let written = unsafe {
                lumo_h264_pack(
                    self.handle.as_ptr(),
                    pixels.as_mut_ptr(),
                    size,
                    self.shape.width as c_int,
                    self.shape.height as c_int,
                )
            };
            Ok(written == size)
        })
    }

    /// Independent reference packing for the decoder and channel tests.
    #[cfg(test)]
    pub fn copy(&self, pixels: &mut Vec<u8>) -> Result<()> {
        let size = self.shape.bytes();
        pixels
            .try_reserve_exact(size.saturating_sub(pixels.len()))
            .map_err(|_| ErrorKind::OutOfMemory)?;
        pixels.resize(size, 0);
        // SAFETY: the frame's lifetime covers this call and the result
        // must exactly fill the checked, tightly packed I420 destination.
        let actual =
            unsafe { lumo_h264_copy(self.handle.as_ptr(), pixels.as_mut_ptr(), size as i32) };
        if actual != size as i32 {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(())
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        // SAFETY: release this frame's own reference to the decoded buffers.
        unsafe { av_frame_free(&mut self.handle.as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn bound_both_lengths_of_annex_b_start_codes() {
        let mut bytes = [0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 9, 0xf0].repeat(UNITS / 2);
        assert!(bounded_units(&bytes));
        bytes.extend([0, 0, 3, 1]);
        assert!(bounded_units(&bytes));
        bytes.extend([0, 0, 1, 9]);
        assert!(!bounded_units(&bytes));
        assert!(!bounded_units(&[0, 0, 0, 1, 9].repeat(UNITS + 1)));
    }

    fn one_frame(size: &str) -> Frame {
        let stream = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i"])
            .arg(format!("testsrc2=size={size}:rate=30"))
            .args([
                "-frames:v",
                "1",
                "-c:v",
                "libx264",
                "-threads",
                "1",
                "-f",
                "h264",
                "pipe:1",
            ])
            .output()
            .unwrap();
        assert!(stream.status.success());
        let mut decoder = Decoder::open().unwrap();
        decoder.push(Some((&stream.stdout, 0))).unwrap();
        if let Some(frame) = decoder.take().unwrap() {
            return frame;
        }
        decoder.push(None).unwrap();
        decoder.take().unwrap().unwrap()
    }

    #[test]
    fn tight_and_padded_planes_match_the_packed_image_across_a_size_change() {
        let (mut player, mut screen) = Channel::test_pair().unwrap();
        let mut received = vec![];
        for size in ["1280x720", "130x90", "854x480", "1920x1080", "1080x1920"] {
            // The frame keeps the planes alive after the decoder closes.
            let frame = one_frame(size);
            let mut expected = vec![];
            frame.copy(&mut expected).unwrap();
            assert!(frame.send(&mut player, Duration::ZERO).unwrap());
            assert!(!player.ready().unwrap());
            let shape = frame.shape;
            drop(frame);
            assert_eq!(screen.take(&mut received).unwrap(), Some(shape));
            assert_eq!(received.len(), expected.len());
            assert!(received == expected);
            assert!(player.ready().unwrap());
        }
    }

    #[test]
    fn reject_a_description_that_no_longer_matches_the_decoder() {
        let (mut player, _screen) = Channel::test_pair().unwrap();
        let mut frame = one_frame("160x90");
        frame.shape.width -= 2;
        assert!(!frame.send(&mut player, Duration::ZERO).unwrap());
        assert!(player.ready().unwrap());
    }
}
