// SPDX-License-Identifier: GPL-2.0-or-later
//! Movie transport. The virtual monotonic clock drives independent
//! audio and video deadlines. Never count the UI loop as a media clock.
use crate::{
    Result, avi, captions,
    display::Display,
    media,
    pcm::{PERIOD, Sound},
    screen,
    tv::{Page, Seek, Tv},
};
use std::time::{Duration, Instant};

const LEAD: Duration = Duration::from_millis(12);
// While a UHD restart is still prerolling, poll the decoder this often
// instead of blocking the transport loop.
const PREROLL_POLL: Duration = Duration::from_millis(4);

#[derive(Debug)]
pub enum Failure {
    Media(&'static str),
    Display(&'static str),
}

fn pts(frame: usize) -> Duration {
    Duration::from_nanos((frame as u64 * 1_000_000_000).div_ceil(media::FPS as u64))
}

fn picture_at(t: Duration, lead: Duration, timeline: media::Timeline) -> usize {
    ((t + lead).as_nanos() * media::FPS as u128 / 1_000_000_000).min(timeline.frames() as u128 - 1)
        as usize
}

// Start on a 10 ms PCM boundary with the matching (already due) picture.
fn start_at(requested: Duration, timeline: media::Timeline) -> (Duration, usize, usize) {
    let t = requested.min(timeline.duration() - PERIOD);
    let block = (t.as_micros() / PERIOD.as_micros()) as usize;
    let position = PERIOD * block as u32;
    let frame = (position.as_micros() * media::FPS as u128 / 1_000_000) as usize;
    (position, block, frame)
}

pub struct Source {
    pub video: media::Video,
    pub resume: Duration,
    pub captions: Option<captions::Track>,
}

pub struct Player {
    captions: Option<captions::Track>,
    video: media::Video,
    sound: Sound,
    plane: Option<crate::uhd::Plane>,
    origin: Option<Instant>,
    position: Duration,
    frame: usize,
    pending: Option<usize>,
    waiting: bool,
    // A UHD restart is still decoding toward the requested picture.
    restarting: bool,
    // The last picture reported as presented.
    presented: Option<usize>,
}

impl Player {
    pub fn open() -> Result<Self> {
        let file = std::fs::read("/first-light.avi").map_err(|_| "missing First Light")?;
        Self::start(Source {
            video: avi::parse(&file)?,
            resume: Duration::ZERO,
            captions: captions::Track::parse(
                include_bytes!("../ui/first-light.srt"),
                None,
                media::Timeline::CLIP,
            ),
        })
    }

    pub fn start(source: Source) -> Result<Self> {
        let Source {
            video,
            resume,
            captions,
        } = source;
        let (position, block, frame) = start_at(resume, video.timeline);
        let plane = matches!(
            video.encoding,
            media::Encoding::Mp4(crate::avc::Resolution::Uhd)
        )
        .then(crate::uhd::Plane::open)
        .transpose()?;
        let sound = Sound::open(video.pages.clone(), video.timeline, block)?;
        Ok(Self {
            captions,
            video,
            sound,
            plane,
            origin: None,
            position,
            frame,
            pending: None,
            waiting: false,
            restarting: false,
            presented: None,
        })
    }

    pub fn request(&mut self) -> Option<usize> {
        if self.pending.is_some() {
            return None;
        }
        let second = self.frame / media::FPS;
        let ahead = if matches!(self.video.encoding, media::Encoding::Rle(_)) {
            self.video.pages.retain_near(second);
            1
        } else {
            // A page may contain the previous picture's last PCM block.
            // Wait for that block before reusing its slot. The compressed
            // 4K ring has room to absorb multi-second transfer hiccups.
            let slots = if self.plane.is_some() {
                media::UHD_PAGES
            } else {
                3
            };
            let keep_previous = self.position() < Duration::from_secs(second as u64) + PERIOD;
            slots - 1 - usize::from(keep_previous)
        };
        self.pending = (second..=(second + ahead).min(self.video.timeline.seconds() - 1))
            .find(|&n| self.video.pages.get(n).is_none());
        self.pending
    }

    pub fn delivered(&mut self, second: usize) {
        if self.pending == Some(second) {
            self.pending = None;
        }
    }

    pub fn position(&self) -> Duration {
        self.origin
            .map_or(self.position, |t| t.elapsed())
            .min(self.video.timeline.duration())
    }

    fn lead(&self) -> Duration {
        // The ARM converts one full YUV picture before the page flip.
        match self.video.encoding {
            media::Encoding::Rle(_) | media::Encoding::Mp4(crate::avc::Resolution::Uhd) => LEAD,
            media::Encoding::Mp4(crate::avc::Resolution::Hd) => Duration::from_millis(21),
            media::Encoding::Mp4(crate::avc::Resolution::FullHd) => Duration::from_millis(31),
        }
    }
    pub fn deadline(&self) -> Option<Instant> {
        if self.restarting {
            return Some(Instant::now() + PREROLL_POLL);
        }
        // Start drawing just before the requested presentation time. A
        // flip waits for the modeled 60 Hz panel, not a 24 Hz interrupt.
        let next = self.frame + 1;
        self.origin.map(|t| {
            t + if next < self.video.timeline.frames()
                && self.video.pages.get(next / media::FPS).is_none()
            {
                pts(next)
            } else if next < self.video.timeline.frames() {
                pts(next) - self.lead()
            } else {
                self.video.timeline.duration()
            }
        })
    }

    // Returns the picture actually latched. A late UHD decoder can
    // repeat or skip pictures during continuous playback. `None` means
    // a UHD restart is still prerolling. The buffering screen is shown
    // once and the next update tries the same picture again.
    fn draw(
        &mut self,
        display: &mut Display,
        tv: &Tv,
        continuous: bool,
    ) -> std::result::Result<Option<usize>, Failure> {
        let index = display.back_index();
        let pixels = display.back_buffer();
        let shown = if let Some(plane) = &mut self.plane {
            let Some(shown) = plane
                .prepare(&self.video, self.frame, index, continuous)
                .map_err(Failure::Media)?
            else {
                if !std::mem::replace(&mut self.restarting, true) {
                    screen::buffering(pixels, tv);
                    display.present().map_err(Failure::Display)?;
                }
                return Ok(None);
            };
            self.restarting = false;
            pixels.fill(0);
            shown
        } else {
            self.video
                .draw(self.frame, pixels)
                .map_err(Failure::Media)?;
            self.frame
        };
        screen::transport(pixels, tv, self.frame, &self.video, self.captions.as_ref());
        display.present().map_err(Failure::Display)?;
        Ok(Some(shown))
    }

    pub fn update(
        &mut self,
        display: &mut Display,
        tv: &Tv,
        changed: bool,
        seek: Option<Seek>,
    ) -> std::result::Result<bool, Failure> {
        let volume = if tv.muted { 0 } else { tv.volume };
        if let Some(seek) = seek {
            let step = Duration::from_secs(1);
            let target = match seek {
                Seek::Backward => self.position().saturating_sub(step),
                Seek::Forward => self.position() + step,
                Seek::Absolute(t) => t,
            };
            let (position, block, frame) = start_at(target, self.video.timeline);
            self.sound.seek(block).map_err(Failure::Media)?;
            self.origin = None;
            self.position = position;
            self.frame = frame;
            // A seek starts a new run of pictures. Report the first one
            // even when it precedes the last picture shown.
            self.presented = None;
            // A new target replaces any restart still prerolling.
            self.restarting = false;
        }
        let position = self.position();
        if position >= self.video.timeline.duration() {
            println!("LUMO clip complete");
            if let Ok(status) = std::fs::read_to_string("/proc/self/status")
                && let Some(peak) = status.lines().find(|s| s.starts_with("VmHWM:"))
            {
                println!("LUMO guest init {peak}");
            }
            return Ok(false);
        }
        let next = if self.origin.is_some() && tv.page == Page::Player {
            picture_at(position, self.lead(), self.video.timeline)
        } else {
            self.frame
        };
        if self.video.pages.get(next / media::FPS).is_none() {
            // Let the last complete second finish. A late range freezes
            // both clocks instead of skipping ahead through missing data.
            if self.origin.is_some() && position < pts(next) {
                return Ok(true);
            }
            if self.origin.take().is_some() {
                let boundary = next / media::FPS;
                self.frame = boundary * media::FPS;
                self.position = Duration::from_secs(boundary as u64);
                self.sound.seek(boundary * 100).map_err(Failure::Media)?;
            }
            if !self.waiting || changed || seek.is_some() {
                display
                    .draw(|p| screen::buffering(p, tv))
                    .map_err(Failure::Display)?;
                println!("LUMO waiting for media");
            }
            self.waiting = true;
            return Ok(true);
        }
        let resumed = std::mem::take(&mut self.waiting);
        if tv.page == Page::Paused {
            if self.origin.take().is_some() {
                self.position = position;
                self.sound
                    .set(None, volume, tv.alternate_audio())
                    .map_err(Failure::Media)?;
            }
            if changed || seek.is_some() || resumed || self.restarting {
                self.draw(display, tv, false)?;
            }
        } else if let Some(start) = self.origin {
            if changed || next / media::FPS != self.frame / media::FPS {
                self.sound
                    .set(Some(start), volume, tv.alternate_audio())
                    .map_err(Failure::Media)?;
            }
            let frame = next;
            if frame > self.frame {
                self.frame = frame;
                // Continuous playback never restarts the decoder.
                let shown = self
                    .draw(display, tv, true)?
                    .ok_or(Failure::Media("The virtual HDR10 decoder is unavailable."))?;
                // Report only newly presented pictures so repeats count
                // as drops in the lab checks.
                if self.presented.is_none_or(|n| shown > n) {
                    self.presented = Some(shown);
                    println!("LUMO picture {} {}", shown, start.elapsed().as_micros());
                }
            }
        } else {
            let Some(shown) = self.draw(display, tv, false)? else {
                return Ok(true);
            };
            // Anchor after the first picture actually latched, excluding
            // initial decode and the time spent paused from both clocks.
            self.origin = Some(Instant::now() - self.position);
            self.sound
                .set(self.origin, volume, tv.alternate_audio())
                .map_err(Failure::Media)?;
            // A start, seek or end of buffering presents a new picture at
            // the anchored position. Resuming from pause repeats one.
            if self.presented.is_none_or(|n| shown > n) {
                println!("LUMO picture {} {}", shown, self.position.as_micros());
            }
            self.presented = Some(shown);
        }
        Ok(true)
    }
}

#[test]
fn seeks_start_on_a_whole_audio_block_with_the_matching_frame() {
    let timeline = media::Timeline::from_ticks(108_000_000_000).unwrap();
    assert_eq!(
        start_at(Duration::from_millis(9_304_008), timeline),
        (Duration::from_secs(9304), 930_400, 223_296)
    );
    assert_eq!(
        start_at(Duration::MAX, timeline),
        (Duration::from_millis(10_799_990), 1_079_999, 259_199)
    );
    assert_eq!(
        start_at(Duration::from_millis(3725), media::Timeline::CLIP),
        (Duration::from_millis(3720), 372, 89)
    );
    assert_eq!(
        start_at(Duration::MAX, media::Timeline::CLIP),
        (Duration::from_millis(7990), 799, 191)
    );
    for n in 0..800 {
        let (t, block, frame) = start_at(PERIOD * n, media::Timeline::CLIP);
        assert_eq!(block, n as usize);
        assert!(pts(frame) <= t && t < pts(frame + 1));
    }
}

#[test]
fn absolute_deadlines_do_not_round_down_or_accumulate_drift() {
    for n in 1..media::FRAMES {
        let scheduled = pts(n) - LEAD;
        assert_eq!(
            picture_at(
                scheduled - Duration::from_nanos(1),
                LEAD,
                media::Timeline::CLIP
            ),
            n - 1
        );
        assert_eq!(picture_at(scheduled, LEAD, media::Timeline::CLIP), n);
    }
    assert_eq!(pts(media::FRAMES), media::Timeline::CLIP.duration());
    assert_eq!(
        picture_at(
            media::Timeline::CLIP.duration(),
            LEAD,
            media::Timeline::CLIP
        ),
        media::FRAMES - 1
    );
}
