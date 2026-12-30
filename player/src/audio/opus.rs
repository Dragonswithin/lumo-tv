// SPDX-License-Identifier: GPL-2.0-or-later
//! Ogg supplies the sample clock. libopus consumes exactly one complete
//! packet at a time. There is no second clock or sample-rate filter.
use super::{PATIENCE, Song, bad};
use std::{
    ffi::c_void,
    io::{Cursor, ErrorKind, Read, Result},
    ptr::NonNull,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use symphonia::core::{
    codecs::audio::well_known::CODEC_ID_OPUS,
    formats::{FormatReader, SeekMode, SeekTo, TrackType},
    units::{TimeBase, Timestamp},
};

const RATE: u32 = 48_000;
// An Opus packet carries at most 120 ms, with one or two output channels.
const PAIRS: usize = 5760;
const SET_GAIN: i32 = 4034;
const INVALID_PACKET: i32 = -4;

unsafe extern "C" {
    fn opus_decoder_create(rate: i32, channels: i32, error: *mut i32) -> *mut c_void;
    fn opus_decoder_destroy(decoder: *mut c_void);
    fn opus_decoder_ctl(decoder: *mut c_void, request: i32, ...) -> i32;
    fn opus_decode(
        decoder: *mut c_void,
        data: *const u8,
        len: i32,
        samples: *mut i16,
        frames: i32,
        fec: i32,
    ) -> i32;
}

struct Decoder(NonNull<c_void>);

// SAFETY: one stream owns the decoder. All operations require exclusive
// access and the decoder has no thread-local resources or callbacks.
unsafe impl Send for Decoder {}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: the matching create succeeded and this is the only owner.
        unsafe { opus_decoder_destroy(self.0.as_ptr()) };
    }
}

impl Decoder {
    fn new(head: &[u8]) -> Result<Self> {
        if head.len() < 19 || !head.starts_with(b"OpusHead") || head[8] >= 16 {
            return Err(bad());
        }
        if !matches!(head[9], 1 | 2) || head[18] != 0 {
            return Err(ErrorKind::Unsupported.into());
        }
        let gain = i16::from_le_bytes([head[16], head[17]]);
        let mut error = 0;
        // SAFETY: libopus writes one error code. Stereo output duplicates
        // a mono track and keeps the same buffer size for all packets.
        let ptr = unsafe { opus_decoder_create(RATE as i32, 2, &mut error) };
        let decoder = Self(NonNull::new(ptr).ok_or_else(bad)?);
        // SAFETY: SET_GAIN takes the signed Q8 dB value as a C int.
        if error != 0 || unsafe { opus_decoder_ctl(ptr, SET_GAIN, i32::from(gain)) } != 0 {
            return Err(bad());
        }
        Ok(decoder)
    }

    // Only INVALID_PACKET is recoverable. Keep size, state and decoder
    // errors separate from a rejected packet inside a running song.
    fn decode(&mut self, packet: &[u8], pcm: &mut [i16; 2 * PAIRS]) -> Result<Option<usize>> {
        // Include room for all 48 small frames and their length fields.
        // Empty input would request loss concealment, not an ordinary packet.
        if packet.is_empty() || packet.len() > 65_536 {
            return Err(bad());
        }
        // SAFETY: input length fits i32, the output has room for PAIRS
        // stereo frames, and neither slice is retained after the call.
        let count = unsafe {
            opus_decode(
                self.0.as_ptr(),
                packet.as_ptr(),
                packet.len() as i32,
                pcm.as_mut_ptr(),
                PAIRS as i32,
                0,
            )
        };
        match count {
            INVALID_PACKET => Ok(None),
            1.. if count <= PAIRS as i32 => Ok(Some(count as usize)),
            _ => Err(bad()),
        }
    }
}

struct Stream {
    format: Box<dyn FormatReader>,
    until: Arc<Mutex<Instant>>,
    decoder: Decoder,
    track: u32,
    target: i64,
    // No concealment until the first usable audio, including after a jump.
    missing: Option<u64>,
    pcm: Box<[i16; 2 * PAIRS]>,
    ready: Cursor<Vec<u8>>,
}

pub(super) fn song(
    mut format: Box<dyn FormatReader>,
    from: Duration,
    until: Arc<Mutex<Instant>>,
) -> Result<Song> {
    let track = format.default_track(TrackType::Audio).ok_or_else(bad)?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(bad)?;
    if params.codec != CODEC_ID_OPUS || track.time_base != TimeBase::try_from_recip(RATE) {
        return Err(ErrorKind::Unsupported.into());
    }
    let head = params.extra_data.as_deref().ok_or_else(bad)?;
    let decoder = Decoder::new(head)?;
    let delay = u16::from_le_bytes([head[10], head[11]]);
    let offset =
        i64::try_from(from.as_nanos() * u128::from(RATE) / 1_000_000_000).map_err(|_| bad())?;
    let start = track.start_ts.get();
    let target = start
        .checked_add(i64::from(delay))
        .and_then(|n| n.checked_add(offset))
        .ok_or_else(bad)?;
    let id = track.id;
    // RFC 7845 §4.6 recommends decoding at least 80 ms before a jump.
    // Allow another packet for the page search and decoder history.
    if offset > 8192 {
        let seek = SeekTo::Timestamp {
            ts: Timestamp::new(target - 8192),
            track_id: id,
        };
        let found = format.seek(SeekMode::Accurate, seek).map_err(|_| bad())?;
        if found.track_id != id || found.actual_ts.get() > target {
            return Err(bad());
        }
    }
    let mut stream = Stream {
        format,
        until,
        decoder,
        track: id,
        target,
        missing: None,
        pcm: Box::new([0; 2 * PAIRS]),
        ready: Cursor::default(),
    };
    if !stream.fill()? {
        return Err(bad());
    }
    Ok(Song {
        stream: Box::new(stream),
        from,
        decoded: true,
    })
}

impl Stream {
    fn fill(&mut self) -> Result<bool> {
        let until = Instant::now() + PATIENCE;
        *self.until.lock().map_err(|_| bad())? = until;
        self.ready.set_position(0);
        let bytes = self.ready.get_mut();
        bytes.clear();
        while Instant::now() < until {
            let Some(packet) = self.format.next_packet().map_err(|_| bad())? else {
                return Ok(false);
            };
            if packet.track_id != self.track {
                return Err(bad());
            }
            let decoded = self.decoder.decode(&packet.data, &mut self.pcm)?;
            let count = match decoded {
                Some(n) => n,
                None => {
                    let missing = self.missing.as_mut().ok_or_else(bad)?;
                    // Ogg's block includes the end trim. Only the useful
                    // duration counts toward a second of consecutive loss.
                    let count = usize::try_from(packet.block_dur().get()).map_err(|_| bad())?;
                    // Frames are multiples of 2.5 ms. Symphonia 0.6.1 reads
                    // only five bits of the six-bit code 3 frame count, so
                    // never guess the duration if that high bit is set.
                    if !(120..=PAIRS).contains(&count)
                        || !count.is_multiple_of(120)
                        || matches!(&*packet.data, [toc, n, ..] if toc & 3 == 3 && n & 32 != 0)
                    {
                        return Err(bad());
                    }
                    *missing += packet.dur.get();
                    if *missing >= u64::from(RATE) {
                        return Err(bad());
                    }
                    self.pcm[..2 * count].fill(0);
                    count
                }
            };
            let first = self
                .target
                .saturating_sub(packet.pts.get())
                .clamp(0, count as i64) as usize;
            let trim = usize::try_from(packet.trim_end.get()).map_err(|_| bad())?;
            let last = count.checked_sub(trim).ok_or_else(bad)?;
            if first < last {
                if decoded.is_some() {
                    self.missing = Some(0);
                }
                bytes.extend(
                    self.pcm[2 * first..2 * last]
                        .iter()
                        .flat_map(|s| s.to_le_bytes()),
                );
                return Ok(true);
            }
        }
        Err(ErrorKind::TimedOut.into())
    }
}

impl Read for Stream {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        if !out.is_empty()
            && self.ready.position() == self.ready.get_ref().len() as u64
            && !self.fill()?
        {
            return Ok(0);
        }
        self.ready.read(out)
    }
}

#[test]
fn opus_requires_a_known_channel_map_and_bounded_packets() {
    let mut head = *b"OpusHead\x01\x02\x38\x01\x80\xbb\0\0\0\0\0";
    let mut decoder = Decoder::new(&head).unwrap();
    let mut pcm = Box::new([0; 2 * PAIRS]);
    let n = decoder
        .decode(&[0xf8, 0xff, 0xfe], &mut pcm)
        .unwrap()
        .unwrap();
    assert_eq!(n, 960);
    assert!(pcm[..n * 2].iter().all(|x| x.abs() <= 1));
    assert_eq!(decoder.decode(&[0xff, 0x41, 0xff], &mut pcm).unwrap(), None);
    assert!(decoder.decode(&[], &mut pcm).is_err());
    assert!(decoder.decode(&vec![0; 65_537], &mut pcm).is_err());
    head[18] = 1;
    assert!(Decoder::new(&head).is_err());
    head[18] = 0;
    head[9] = 6;
    assert!(Decoder::new(&head).is_err());
    assert!(Decoder::new(&head[..15]).is_err());
}
