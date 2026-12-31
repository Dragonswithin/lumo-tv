// SPDX-License-Identifier: GPL-2.0-or-later
//! MP3 for the older browser of `streaming/media`, which may not decode it itself, see
//! `audio::BROWSER_DECODES`. Pages play their jingles and the sounds of their menus in it.
//!
//! The browser brings one frame at a time and `Mp3` makes samples of it with the decoder of
//! `player/src/audio.rs`. They go on through `audio::Plain` as if the browser had decoded them. The
//! TV's own decoder has not been tried with MP3.
use symphonia_bundle_mp3::MpaDecoder;
use symphonia_core::codecs::audio::well_known::CODEC_ID_MP3;
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::errors::Error;
use symphonia_core::packet::PacketRef;
use symphonia_core::units::{Duration, Timestamp};

pub(super) struct Mp3 {
    decoder: MpaDecoder,
    rate: u32,
    channels: usize,
}

impl Mp3 {
    pub fn open(rate: u32, channels: usize) -> Option<Self> {
        let mut wanted = AudioCodecParameters::new();
        wanted.for_codec(CODEC_ID_MP3).with_sample_rate(rate);
        let decoder = MpaDecoder::try_new(&wanted, &AudioDecoderOptions::default()).ok()?;
        Some(Self {
            decoder,
            rate,
            channels,
        })
    }

    /// Another place in the sound follows.
    pub fn reset(&mut self) {
        self.decoder.reset();
    }

    /// The samples of one frame as floats, one channel beside the other. Nothing if it is no frame of
    /// this sound.
    ///
    /// A frame can need bytes of those before it, which are missing after a jump. It is silent then,
    /// so that the sound keeps its time.
    pub fn decode(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        let pairs = samples(frame)?;
        let packet = PacketRef::new(0, Timestamp::ZERO, Duration::from(pairs as u64), frame);
        let mut bytes = Vec::new();
        let is_good = match self.decoder.decode_ref(&packet) {
            Ok(sound) => {
                let spec = sound.spec();
                if (spec.rate(), spec.channels().count()) != (self.rate, self.channels) {
                    return None;
                }
                sound.copy_bytes_to_vec_interleaved_as::<f32>(&mut bytes);
                true
            }
            Err(Error::DecodeError(_)) => false,
            Err(_) => return None,
        };
        if !is_good {
            self.decoder.reset();
            bytes.resize(pairs * self.channels * size_of::<f32>(), 0);
        }
        Some(bytes)
    }
}

/// How many samples of each channel are in a frame of layer III, by its head (ISO/IEC 11172-3, 2.4.2.3,
/// and 13818-3 for the lower rates).
fn samples(frame: &[u8]) -> Option<usize> {
    let &[0xff, kind, ..] = frame else {
        return None;
    };
    let is_layer_iii = kind & 0xe6 == 0xe2;
    is_layer_iii.then_some(if kind & 0x18 == 0x18 { 1152 } else { 576 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of silence: 128 kilobits, 44.1 kHz and stereo.
    fn silence() -> Vec<u8> {
        let mut frame = vec![0xff, 0xfb, 0x90, 0x00];
        frame.resize(417, 0);
        frame
    }

    #[test]
    fn a_frame_gives_its_samples_and_a_broken_one_as_much_silence() {
        let mut sound = Mp3::open(44_100, 2).unwrap();
        assert_eq!(sound.decode(&silence()), Some(vec![0; 1152 * 8]));
        // It says that 511 bytes of it were in frames that nobody has seen.
        let mut late = silence();
        late[4..6].fill(0xff);
        for frame in [&late, &silence()] {
            assert_eq!(sound.decode(frame), Some(vec![0; 1152 * 8]));
        }
    }

    #[test]
    fn what_is_no_frame_of_this_sound_is_refused() {
        let mut sound = Mp3::open(48_000, 2).unwrap();
        // Another rate, layer II, AAC, and too little.
        let mut second = silence();
        second[1] = 0xfd;
        for bytes in [&silence()[..], &second, &[0xff, 0xf1, 0x50, 0x80], &[0xff]] {
            assert_eq!(sound.decode(bytes), None);
        }
        assert_eq!(samples(&[0xff, 0xf3, 0x90]), Some(576));
    }
}
