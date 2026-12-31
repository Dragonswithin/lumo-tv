// SPDX-License-Identifier: GPL-2.0-or-later
//! The renderer accepts bounded geometry, pixels and row fills.
//! No GL calls, media URLs, layers or display memory locations cross here.
use super::{BAND, BLACK, Band, Bounds, Frame, HEIGHT, Picture, Playback, WIDTH};
use std::io::{Error, Read, Result};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Motion {
    pub area: Bounds,
    /// The change in scrollLeft or scrollTop. Two zeroes request a fade.
    pub delta: (i32, i32),
}

impl Motion {
    pub fn full_fade(self) -> bool {
        self.area == (0, 0, WIDTH, HEIGHT) && self.delta == (0, 0)
    }

    pub(super) fn read(mut input: impl Read) -> Result<Self> {
        let mut words = [[0u8; 2]; 6];
        for w in &mut words {
            input.read_exact(w)?;
        }
        let [x, y, w, h, dx, dy] = words.map(|w| i32::from(i16::from_le_bytes(w)));
        if x < 0
            || y < 0
            || w <= 0
            || h <= 0
            || x + w > WIDTH as i32
            || y + h > HEIGHT as i32
            || dx.abs() > w
            || dy.abs() > h
            || (dx != 0 && dy != 0)
        {
            return Err(Error::other("invalid web movement"));
        }
        Ok(Self {
            area: (x as usize, y as usize, w as usize, h as usize),
            delta: (dx, dy),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureFormat {
    Limited601,
    Limited709,
    Full601,
    Full709,
}

/// One complete, tightly packed SDR picture in presentation order. The
/// source paces delivery. The Y, U and V planes have no stride padding.
pub struct Video {
    pub format: PictureFormat,
    pub width: usize,
    pub height: usize,
    pub planes: Box<[u8]>,
}

/// One picture of a clear film that has to be turned, as Base has copied it from the decoder. The
/// visible size is the one before the turn and before Base has left out rows. No web app can send
/// one: `Message` has no words for it.
pub struct PlainFrame {
    pub serial: u32,
    pub width: usize,
    pub height: usize,
    pub visible: (usize, usize),
    pub clockwise: u16,
    pub full_range: bool,
    pub sd: bool,
    pub pixels: Vec<u8>,
}

impl PlainFrame {
    /// Pass None at the start of playback and after a seek. Only a previous
    /// local sample of this segment can share its pending flips.
    pub fn into_frame(self, previous: Option<&Frame>) -> Result<Frame> {
        let (w, h) = (self.width, self.height);
        let (mut x, mut y) = self.visible;
        // Nothing is larger than a picture of the decoder.
        if w < 2
            || h < 2
            || (w | h) & 1 != 0
            || w > WIDTH
            || h > 1088
            || self.pixels.len() != w * h * 3 / 2
            || !(1..=4096).contains(&x)
            || !(1..=4096).contains(&y)
            || !matches!(self.clockwise, 0 | 90 | 180 | 270)
        {
            return Err(Error::other("invalid local I420 sample"));
        }
        if matches!(self.clockwise, 90 | 270) {
            (x, y) = (y, x);
        }
        let format = match (self.full_range, self.sd) {
            (false, true) => PictureFormat::Limited601,
            (false, false) => PictureFormat::Limited709,
            (true, true) => PictureFormat::Full601,
            (true, false) => PictureFormat::Full709,
        };
        let last = previous.filter(|f| f.plain().is_some());
        let playback = Playback {
            clip: last
                .and_then(|p| p.0.video.as_ref())
                .map(|v| v.clip.clone())
                .unwrap_or_default(),
            sample: Arc::new(Video {
                format,
                width: w,
                height: h,
                planes: self.pixels.into_boxed_slice(),
            }),
            plain: Some((fit(x, y), self.clockwise)),
            controls: None,
        };
        let frame = if let Some(page) = last {
            page.with_video(Some(playback))
        } else {
            // Reuse one black band throughout. There is no Web page to
            // paint while waiting for the first complete video exchange.
            let black = Arc::new(Band::new(vec![BLACK; WIDTH * BAND]));
            Frame::unnumbered(Picture {
                bands: vec![black; HEIGHT.div_ceil(BAND)],
                changed: None,
                motion: None,
                fade: None,
                video: Some(playback),
            })
        };
        Ok(frame.numbered(self.serial))
    }
}

impl Frame {
    /// Destination of a local sample and its clockwise rotation in degrees.
    pub fn plain(&self) -> Option<(Bounds, u16)> {
        self.0.video.as_ref()?.plain
    }

    /// Mark a freshly decoded picture as the first of a new playback
    /// segment. A seek may keep the player controls and underlying
    /// page, but a pending draw from before the seek must expire.
    pub fn begin_segment(&mut self) -> Result<()> {
        let playback = std::sync::Arc::get_mut(&mut self.0)
            .and_then(|picture| picture.video.as_mut())
            .ok_or_else(|| Error::other("expected an unpublished movie picture"))?;
        playback.clip = Default::default();
        Ok(())
    }
}

/// Full-width, premultiplied BGRA rows anchored at the top and bottom
/// of the screen. One message replaces both bands, including empty ones.
pub struct AppControls {
    pub top: u16,
    pub bottom: u16,
    /// With spans, a table of row fills precedes the literal pixels.
    /// Only the renderer expands these into the final texture.
    pub spans: bool,
    pub payload: Box<[u8]>,
}

impl AppControls {
    pub(super) fn read(mut input: impl Read, spans: bool) -> Result<Option<Self>> {
        let mut heights = [0; 4];
        input.read_exact(&mut heights)?;
        let top = u16::from_le_bytes([heights[0], heights[1]]);
        let bottom = u16::from_le_bytes([heights[2], heights[3]]);
        let rows = usize::from(top) + usize::from(bottom);
        if rows == 0 && !spans {
            return Ok(None);
        }
        // Bound the complete replacement to half a canvas before
        // allocating or reading any part of the payload.
        if !(1..=HEIGHT / 2).contains(&rows) {
            return Err(Error::other("invalid app control heights"));
        }
        let raw = rows * WIDTH * 4;
        let table = if spans { rows * 8 } else { 0 };
        let mut payload = vec![0; table];
        let count = if spans {
            input.read_exact(&mut payload)?;
            let mut size = table;
            for &[x0, x1, n0, n1, b, g, r, a] in payload.as_chunks::<8>().0 {
                let x = usize::from(u16::from_le_bytes([x0, x1]));
                let n = usize::from(u16::from_le_bytes([n0, n1]));
                if x + n > WIDTH || b.max(g).max(r) > a {
                    return Err(Error::other("invalid app control span"));
                }
                // At most 540 rows, each with at most WIDTH literals.
                size += n * 4;
            }
            if size >= raw {
                return Err(Error::other("app control spans exceed the raw budget"));
            }
            size
        } else {
            raw
        };
        payload.resize(count, 0);
        let pixels = &mut payload[table..];
        input.read_exact(pixels)?;
        if pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|&[b, g, r, a]| b.max(g).max(r) > a)
        {
            return Err(Error::other("invalid premultiplied app controls"));
        }
        Ok(Some(Self {
            top,
            bottom,
            spans,
            payload: payload.into_boxed_slice(),
        }))
    }
}

impl Video {
    pub(super) fn read(mut input: impl Read) -> Result<Self> {
        let mut info = [[0u8; 2]; 3];
        for w in &mut info {
            input.read_exact(w)?;
        }
        let width = usize::from(u16::from_le_bytes(info[0]));
        let height = usize::from(u16::from_le_bytes(info[1]));
        if !(2..=WIDTH).contains(&width)
            || !(2..=HEIGHT).contains(&height)
            || (width | height) & 1 != 0
        {
            return Err(Error::other("invalid I420 dimensions"));
        }
        // The same six-byte description used by the TV's software
        // decoder: two dimensions, full-range flag, SD matrix flag.
        let format = match info[2] {
            [0, 1] => PictureFormat::Limited601,
            [0, 0] => PictureFormat::Limited709,
            [1, 1] => PictureFormat::Full601,
            [1, 0] => PictureFormat::Full709,
            _ => return Err(Error::other("unknown video color matrix")),
        };
        let mut planes = vec![0; width * height * 3 / 2].into_boxed_slice();
        input.read_exact(&mut planes)?;
        Ok(Self {
            format,
            width,
            height,
            planes,
        })
    }

    /// Square source pixels. Keep both edges visible and center any bars.
    pub fn fit(&self) -> Bounds {
        fit(self.width, self.height)
    }
}

fn fit(width: usize, height: usize) -> Bounds {
    let (w, h) = if width * HEIGHT >= WIDTH * height {
        (WIDTH, ((WIDTH * height + width / 2) / width).max(1))
    } else {
        (((HEIGHT * width + height / 2) / height).max(1), HEIGHT)
    };
    ((WIDTH - w) / 2, (HEIGHT - h) / 2, w, h)
}

#[cfg(test)]
mod tests {
    use super::super::{Frame, MAGIC, Message};
    use super::*;
    use std::io::{self, Read};
    use std::sync::Arc;

    const SCREEN: Bounds = (0, 0, WIDTH, HEIGHT);

    fn local(width: usize, height: usize, clockwise: u16) -> PlainFrame {
        PlainFrame {
            serial: 74,
            width,
            height,
            visible: (1920, 1080),
            clockwise,
            full_range: true,
            sd: false,
            pixels: vec![9; width * height * 3 / 2],
        }
    }

    #[test]
    fn local_video_fits_the_visible_picture_after_turning_without_reordering_samples() {
        let mut first = local(1920, 1088, 90);
        first.pixels[0] = 17;
        let original = first.pixels.as_ptr();
        let frame = first.into_frame(None).unwrap();
        assert_eq!(frame.serial(), 74);
        let video = frame.video().unwrap();
        assert_eq!(video.planes.as_ptr(), original);
        assert_eq!(video.planes[0], 17);
        assert_eq!(video.format, PictureFormat::Full709);
        assert_eq!(frame.plain(), Some(((656, 0, 608, 1080), 90)));
        assert_eq!(frame.row(WIDTH - 1, HEIGHT - 1, 1), &[BLACK]);
        let upright = PlainFrame {
            visible: (720, 1280),
            ..local(720, 540, 0)
        };
        let other = upright.into_frame(Some(&frame)).unwrap();
        assert!(frame.same_clip(&other) && frame.same_page(&other));
        assert_eq!(other.plain(), Some(((656, 0, 608, 1080), 0)));
        let mut sampled = local(1920, 540, 270).into_frame(Some(&other)).unwrap();
        assert_eq!(sampled.plain(), Some(((656, 0, 608, 1080), 270)));
        sampled.begin_segment().unwrap();
        assert!(!frame.same_clip(&sampled));
        let flipped = local(1920, 540, 180).into_frame(None).unwrap();
        assert_eq!(flipped.plain(), Some((SCREEN, 180)));
        assert!(!sampled.same_clip(&flipped));
    }

    #[test]
    fn local_limits_are_closed_to_invalid_samples_and_the_web_wire() {
        for bad in [
            PlainFrame {
                width: usize::MAX,
                ..local(2, 2, 0)
            },
            PlainFrame {
                visible: (0, 720),
                ..local(2, 2, 0)
            },
            PlainFrame {
                pixels: vec![0; 5],
                ..local(2, 2, 0)
            },
            PlainFrame {
                pixels: vec![0; 7],
                ..local(2, 2, 0)
            },
            local(2, 2, 360),
            local(3, 2, 0),
            local(2, 0, 0),
            local(2226, 1088, 0),
        ] {
            assert!(bad.into_frame(None).is_err());
        }
        let first = local(2, 2, 0).into_frame(None).unwrap();
        let web = picture(
            &first,
            video_header(2, 2, 1, 0).as_slice().chain(io::repeat(0)),
        );
        assert!(web.plain().is_none());
        assert!(!web.same_clip(&first));
        assert!(
            !local(2, 2, 90)
                .into_frame(Some(&web))
                .unwrap()
                .same_clip(&web)
        );
        assert!(
            Message::following(
                video_header(2224, 1088, 0, 0)
                    .as_slice()
                    .chain(io::repeat(0)),
                Some(&web)
            )
            .is_err()
        );
    }

    fn message(tag: &[u8; 4], fields: &[i16]) -> Vec<u8> {
        let mut bytes = tag.to_vec();
        for n in fields {
            bytes.extend_from_slice(&n.to_le_bytes());
        }
        bytes
    }

    fn picture(previous: &Frame, data: impl Read) -> Frame {
        let Message::Picture(frame) = Message::following(data, Some(previous)).unwrap() else {
            panic!("expected a complete frame");
        };
        frame
    }

    fn patch() -> Vec<u8> {
        let mut bytes = message(b"LWR1", &[1919, 1079, 1, 1]);
        bytes.extend_from_slice(&[1, 2, 3, 0]);
        bytes
    }

    fn video_header(width: i16, height: i16, full: u8, sd: u8) -> Vec<u8> {
        let mut bytes = message(b"LWV1", &[width, height]);
        bytes.extend([full, sd]);
        bytes
    }

    #[test]
    fn movement_only_describes_its_exact_predecessor_and_endpoint() {
        let page = Frame::read_pixels(io::repeat(0)).unwrap();
        let old = picture(&page, patch().as_slice());
        for (dx, dy) in [(0, 0), (-100, 0), (100, 0), (0, -16), (0, 16)] {
            let mut bytes = message(b"LWM1", &[1820, 1064, 100, 16, dx, dy]);
            bytes.extend(patch());
            let next = picture(&old, bytes.as_slice());
            assert_eq!(
                next.movement_from(&old),
                Some(Motion {
                    area: (1820, 1064, 100, 16),
                    delta: (dx.into(), dy.into())
                })
            );
            assert_eq!(next.damage_since(&old), (1919, 1079, 1, 1));
            assert_eq!(next.movement_from(&page), None);
            assert_eq!(next.damage_since(&page), SCREEN);
            assert_eq!(next.row(1919, 1079, 1), [0xff03_0201]);
            assert_eq!(
                picture(&next, patch().as_slice()).movement_from(&next),
                None
            );
        }

        let mut full = message(b"LWM1", &[0, 0, 1920, 1080, 0, 0]);
        full.extend(MAGIC);
        let next = picture(&old, full.as_slice().chain(io::repeat(5)));
        assert_eq!(next.movement_from(&old).unwrap().area, SCREEN);
        assert_eq!(next.damage_since(&old), SCREEN);
        assert_eq!(next.row(0, 0, 1), [0xff05_0505]);
        let weak = Arc::downgrade(&old.0);
        drop(old);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn later_paints_share_only_the_original_full_fade_identity() {
        let page = Frame::read_pixels(io::repeat(0)).unwrap();
        let mut start = message(b"LWM1", &[0, 0, 1920, 1080, 0, 0]);
        start.extend(patch());
        let first = picture(&page, start.as_slice());
        assert!(first.movement_from(&page).unwrap().full_fade());
        assert!(!first.continues_fade(&first));
        let mut tail = b"LWF1".to_vec();
        tail.extend(patch());
        tail.extend(b"LWB0");
        let mut stream = tail.as_slice();
        let second = picture(&first, &mut stream);
        assert_eq!(stream, b"LWB0");
        assert!(second.continues_fade(&first));
        assert_eq!(second.movement_from(&first), None);
        assert_eq!(second.damage_since(&first), (1919, 1079, 1, 1));
        let latest = picture(&second, b"LWF1LWE1".as_slice().chain(io::repeat(9)));
        assert!(latest.continues_fade(&first));
        assert!(!latest.continues_fade(&second));
        assert_eq!(latest.damage_since(&second), SCREEN);
        assert_eq!(latest.movement_from(&second), None);
        assert_eq!(latest.row(0, 0, 1), [0xff09_0909]);

        let other = picture(&latest, start.as_slice());
        assert!(!latest.continues_fade(&other));
        assert!(!picture(&other, tail.as_slice()).continues_fade(&first));
        let old = Arc::downgrade(&first.0);
        drop(first);
        assert!(old.upgrade().is_none());
    }

    #[test]
    fn a_continuation_needs_an_unbroken_fade_and_one_complete_paint() {
        let page = Frame::read_pixels(io::repeat(0)).unwrap();
        let start = |fields: &[i16]| {
            let mut data = message(b"LWM1", fields);
            data.extend(patch());
            picture(&page, data.as_slice())
        };
        let first = start(&[0, 0, 1920, 1080, 0, 0]);
        let mut tail = b"LWF1".to_vec();
        tail.extend(patch());
        assert!(Message::read(tail.as_slice()).is_err());
        let film = picture(
            &first,
            video_header(2, 2, 0, 1).as_slice().chain(io::repeat(1)),
        );
        for before in [
            page.clone(),
            start(&[0, 0, 1920, 1080, 1, 0]),
            start(&[1, 0, 1919, 1080, 0, 0]),
            picture(&first, patch().as_slice()),
            picture(&film, b"LWX1".as_slice()),
            film,
        ] {
            assert!(Message::following(tail.as_slice(), Some(&before)).is_err());
        }
        for tag in [
            b"LWF1", b"LWM1", b"LWK1", b"LWB1", b"LWV1", b"LWO1", b"LWO2", b"LWX1",
        ] {
            let data = [b"LWF1".as_slice(), tag].concat();
            assert!(Message::following(data.as_slice(), Some(&first)).is_err());
        }
        for len in 0..tail.len() {
            assert!(Message::following(&tail[..len], Some(&first)).is_err());
        }
        assert_eq!(first.row(1919, 1079, 1), [0xff03_0201]);
    }

    #[test]
    fn invalid_motion_and_torn_endpoints_cannot_change_the_page() {
        let page = Frame::read_pixels(io::repeat(0)).unwrap();
        let bad = |bytes: &[u8]| assert!(Message::following(bytes, Some(&page)).is_err());
        for fields in [
            [-1, 0, 2, 2, 0, 0],
            [0, -1, 2, 2, 0, 0],
            [0, 0, 0, 2, 0, 0],
            [0, 0, 2, -1, 0, 0],
            [1919, 0, 2, 2, 0, 0],
            [0, 1079, 2, 2, 0, 0],
            [0, 0, 2, 2, -3, 0],
            [0, 0, 2, 2, 0, 3],
            [0, 0, 2, 2, 1, -1],
            [0, 0, 2, 2, i16::MIN, 0],
            [i16::MAX, 0, i16::MAX, 2, 0, 0],
        ] {
            let mut bytes = message(b"LWM1", &fields);
            bytes.extend(patch());
            bad(&bytes);
        }
        let mut bytes = message(b"LWM1", &[0, 0, 1920, 1080, 1, 0]);
        for tag in [
            b"LWM1", b"LWK1", b"LWB1", b"LWV1", b"LWO1", b"LWO2", b"LWX1",
        ] {
            bad(&[bytes.as_slice(), tag].concat());
        }
        bytes.extend(patch());
        assert!(Message::read(bytes.as_slice()).is_err());
        for n in 0..bytes.len() {
            bad(&bytes[..n]);
        }
        assert_eq!(page.row(1919, 1079, 1), [0xff00_0000]);
    }

    #[test]
    fn i420_validates_before_reading_the_planes_and_preserves_color_order() {
        for (w, h, full, sd) in [
            (0, 2, 0, 0),
            (2, 0, 0, 0),
            (3, 2, 0, 0),
            (2, 3, 0, 0),
            (1922, 2, 0, 0),
            (2, 1082, 0, 0),
            (-2, 2, 0, 0),
            (2, -2, 0, 0),
            (2, 2, 0, 2),
            (2, 2, 2, 0),
            (2, 2, 255, 255),
        ] {
            let mut packet = video_header(w, h, full, sd);
            packet.extend([0; 6]);
            let mut input = &packet[4..];
            assert!(Video::read(&mut input).is_err());
            assert_eq!(input.len(), 6);
        }
        for (full, sd, format) in [
            (0, 1, PictureFormat::Limited601),
            (0, 0, PictureFormat::Limited709),
            (1, 1, PictureFormat::Full601),
            (1, 0, PictureFormat::Full709),
        ] {
            let mut packet = video_header(2, 2, full, sd);
            let planes = [16, 56, 100, 235, 128, 192];
            packet.extend(planes);
            for end in 4..packet.len() {
                assert!(Video::read(&packet[4..end]).is_err());
            }
            packet.extend(b"LWX1");
            let mut input = &packet[4..];
            let video = Video::read(&mut input).unwrap();
            assert_eq!(video.format, format);
            assert_eq!(&*video.planes, &planes);
            assert_eq!(input, b"LWX1");
        }
    }

    #[test]
    fn video_preserves_aspect_ratio_and_centers_odd_bars() {
        for (w, h, area) in [
            (1920, 1080, SCREEN),
            (640, 360, SCREEN),
            (2, 2, (420, 0, 1080, 1080)),
            (720, 480, (150, 0, 1620, 1080)),
            (1440, 640, (0, 113, 1920, 853)),
            (2, 1080, (959, 0, 2, 1080)),
            (1920, 2, (0, 539, 1920, 2)),
        ] {
            let fields = video_header(w, h, 1, 0);
            let video = Video::read(fields[4..].chain(io::repeat(0))).unwrap();
            assert_eq!(video.fit(), area);
            assert_eq!(video.planes.len(), w as usize * h as usize * 3 / 2);
        }
    }

    #[test]
    fn dropping_frames_preserves_the_page_but_stop_invalidates_the_old_clip() {
        let page = Frame::read_pixels(io::repeat(4)).unwrap();
        let mut bytes = video_header(2, 2, 0, 0);
        bytes.extend([0; 6]);
        assert!(Message::read(bytes.as_slice()).is_err());
        assert!(Message::following(b"LWX1".as_slice(), Some(&page)).is_err());
        let first = picture(&page, bytes.as_slice());
        let middle = picture(&first, bytes.as_slice());
        let weak = Arc::downgrade(&middle.0);
        let latest = picture(&middle, bytes.as_slice());
        drop(middle);
        assert!(weak.upgrade().is_none());
        assert!(latest.same_clip(&first));
        assert!(!latest.same_clip(&page));

        let mut motion = message(b"LWM1", &[0, 0, 1920, 1080, 0, 0]);
        motion.extend(patch());
        assert!(Message::following(motion.as_slice(), Some(&latest)).is_err());
        let restored = picture(&latest, b"LWX1".as_slice());
        assert!(restored.video().is_none());
        assert_eq!(restored.row(0, 0, 1), [0xff04_0404]);
        assert_eq!(restored.damage_since(&latest), SCREEN);
        assert!(!picture(&restored, bytes.as_slice()).same_clip(&latest));
        let changed = picture(&latest, patch().as_slice());
        assert!(changed.video().is_none());
        assert_eq!(changed.damage_since(&latest), SCREEN);
        assert_eq!(changed.row(1919, 1079, 1), [0xff03_0201]);
        assert!(!picture(&changed, bytes.as_slice()).same_clip(&latest));
    }

    #[test]
    fn app_bands_are_complete_replacements_on_one_clip_only() {
        let page = Frame::read_pixels(io::repeat(4)).unwrap();
        let mut bytes = video_header(2, 2, 0, 0);
        bytes.extend([0; 6]);
        let film = picture(&page, bytes.as_slice());
        let mut both = message(b"LWO1", &[1, 2]);
        both.extend([0, 0, 128, 128].repeat(WIDTH));
        both.extend([20, 30, 40, 150].repeat(2 * WIDTH));
        both.extend(b"LWB1");
        let mut stream = both.as_slice();
        let controls = picture(&film, &mut stream);
        assert_eq!(stream, b"LWB1");
        assert_ne!(controls, film);
        assert!(controls.same_clip(&film) && controls.same_page(&page));
        assert!(Arc::ptr_eq(
            controls.video().unwrap(),
            film.video().unwrap()
        ));
        assert!(film.app_controls().is_none());
        let bands = controls.app_controls().unwrap();
        assert_eq!((bands.top, bands.bottom), (1, 2));
        assert!(!bands.spans);
        assert_eq!(&*bands.payload, &both[8..both.len() - 4]);
        let second = picture(&controls, bytes.as_slice());
        assert!(!Arc::ptr_eq(second.video().unwrap(), film.video().unwrap()));
        assert!(Arc::ptr_eq(second.app_controls().unwrap(), bands));
        let old = Arc::downgrade(bands);
        let bottom = message(b"LWO1", &[0, 1]);
        let replacement = picture(&second, bottom.as_slice().chain(io::repeat(5)));
        let bands = replacement.app_controls().unwrap();
        assert_eq!((bands.top, bands.bottom), (0, 1));
        assert_eq!(bands.payload.len(), WIDTH * 4);
        drop(second);
        drop(controls);
        assert!(old.upgrade().is_none());

        let clear = message(b"LWO1", &[0, 0]);
        let hidden = picture(&replacement, clear.as_slice());
        assert!(hidden.app_controls().is_none());
        assert!(Arc::ptr_eq(
            hidden.video().unwrap(),
            replacement.video().unwrap()
        ));
        assert!(picture(&hidden, bytes.as_slice()).app_controls().is_none());
        for restored in [
            picture(&replacement, b"LWX1".as_slice()),
            picture(&replacement, patch().as_slice()),
            picture(&replacement, MAGIC.as_slice().chain(io::repeat(0))),
        ] {
            assert!(restored.video().is_none() && restored.app_controls().is_none());
            assert!(Message::following(clear.as_slice(), Some(&restored)).is_err());
            let replay = picture(&restored, bytes.as_slice());
            assert!(replay.app_controls().is_none() && !replay.same_clip(&replacement));
        }
    }

    #[test]
    fn a_seek_starts_a_distinct_sequence_without_changing_the_previous_frame() {
        let mut page = Frame::read_pixels(io::repeat(2)).unwrap();
        assert!(page.begin_segment().is_err());
        let mut bytes = video_header(2, 2, 0, 0);
        bytes.extend([0; 6]);
        let original = picture(&page, bytes.as_slice());
        let mut published = original.clone();
        assert!(published.begin_segment().is_err());
        assert!(published.same_clip(&original));
        let mut first = picture(&original, bytes.as_slice());
        assert!(first.same_clip(&original));
        first.begin_segment().unwrap();
        let following = picture(&first, bytes.as_slice());
        assert!(first.same_page(&original));
        assert!(!first.same_clip(&original));
        assert!(!following.same_clip(&original));
        assert!(first.same_clip(&following));
    }

    #[test]
    fn control_spans_are_bounded_and_preserve_the_exact_sample_and_next_message() {
        let page = Frame::read_pixels(io::repeat(2)).unwrap();
        let film = picture(
            &page,
            video_header(2, 2, 0, 0).as_slice().chain(io::repeat(0)),
        );
        let header = message(b"LWO2", &[1, 1]);
        let mut bytes = header.clone();
        bytes.extend([0, 0, 0, 0, 12, 24, 18, 24]);
        bytes.extend([127, 7, 1, 0, 0, 0, 0, 128]); // Pixel 1919
        bytes.extend([31, 30, 29, 31]);
        assert!(Message::following(bytes.as_slice(), Some(&page)).is_err());
        for len in 0..bytes.len() {
            assert!(Message::following(&bytes[..len], Some(&film)).is_err());
        }
        bytes.extend(b"LWB1");
        let mut input = bytes.as_slice();
        let drawn = picture(&film, &mut input);
        let bands = drawn.app_controls().unwrap();
        assert!(bands.spans);
        assert_eq!((bands.top, bands.bottom), (1, 1));
        assert_eq!(&*bands.payload, &bytes[8..bytes.len() - 4]);
        assert!(Arc::ptr_eq(drawn.video().unwrap(), film.video().unwrap()));
        assert_eq!(input, b"LWB1");
        for (i, bad) in [(12, 25), (15, 17), (16, 128), (18, 2), (24, 32), (27, 29)] {
            let mut malformed = bytes.clone();
            malformed[i] = bad;
            assert!(Message::following(malformed.as_slice(), Some(&film)).is_err());
        }
        // Length and height errors must precede any literal read or allocation.
        for heights in [[0, 0], [0, 541], [180, 361], [-1, 0]] {
            let data = message(b"LWO2", &heights);
            let mut reader = data.as_slice().chain(io::repeat(0));
            assert!(Message::following(&mut reader, Some(&film)).is_err());
        }
        for width in [1918_u16, 1919, 1920, 1921, 65535] {
            let mut data = message(b"LWO2", &[1, 0]);
            data.extend([0, 0]);
            data.extend(width.to_le_bytes());
            data.extend([0; 4]);
            data.extend(b"LWB1");
            let mut reader = data.as_slice();
            assert!(Message::following(&mut reader, Some(&film)).is_err());
            assert_eq!(reader, b"LWB1");
        }
        let header = message(b"LWO2", &[180, 360]);
        let solid = picture(&film, header.as_slice().chain(io::repeat(0)));
        assert_eq!(solid.app_controls().unwrap().payload.len(), 540 * 8);
        assert!(film.app_controls().is_none());
    }

    #[test]
    fn app_bands_require_video_bounded_heights_and_complete_premultiplied_pixels() {
        let page = Frame::read_pixels(io::repeat(2)).unwrap();
        let film = picture(
            &page,
            video_header(2, 2, 0, 0).as_slice().chain(io::repeat(0)),
        );
        for fields in [[0, 0], [1, 0]] {
            let data = message(b"LWO1", &fields);
            assert!(Message::read(data.as_slice()).is_err());
            assert!(Message::following(data.as_slice(), Some(&page)).is_err());
        }
        for fields in [[541, 0], [0, 541], [177, 364], [-1, 1], [1, -1], [-1, -1]] {
            let mut data = message(b"LWO1", &fields);
            data.extend(b"LWX1");
            let mut stream = data.as_slice();
            assert!(Message::following(&mut stream, Some(&film)).is_err());
            assert_eq!(stream, b"LWX1");
        }
        let limit = message(b"LWO1", &[176, 364]);
        let max = picture(&film, limit.as_slice().chain(io::repeat(0)));
        assert_eq!(max.app_controls().unwrap().payload.len(), WIDTH * 540 * 4);

        let mut data = message(b"LWO1", &[1, 0]);
        data.extend([1, 2, 3, 3].repeat(WIDTH));
        for end in [4, 5, 6, 7, 8, 9, data.len() - 1] {
            assert!(Message::following(&data[..end], Some(&film)).is_err());
        }
        let last = data.len() - 4;
        for invalid in [[4, 2, 3, 3], [1, 4, 3, 3], [1, 2, 4, 3], [1, 0, 0, 0]] {
            data[last..].copy_from_slice(&invalid);
            assert!(Message::following(data.as_slice(), Some(&film)).is_err());
        }
        assert!(film.app_controls().is_none());
        assert_eq!(film.row(0, 0, 1), [0xff02_0202]);
    }
}
