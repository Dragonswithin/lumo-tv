// SPDX-License-Identifier: GPL-2.0-or-later
//! Send a checked picture and the receiver's controls to the compositor.
//! The renderer sees pixels only. The screen helper owns the display layer.
use super::{
    Pipes,
    pages::{Pages, Place, Tile},
};
use crate::{
    frames::{HEIGHT, WIDTH},
    pictures::{Channel, Shape},
    screen::Page,
};
use std::fs::File;
use std::io::{self, Result, Write};
use std::time::Duration;
use std::time::Instant;

const W: usize = WIDTH as usize;
const H: usize = HEIGHT as usize;

// Both a fresh upload and a paused redraw use the most recent textures.
const DRAW_STAGED: [u32; 7] = [11, 0, 0, 0, 0, 0, 0];

fn frame(shape: Shape) -> [u32; 7] {
    let (w, h) = shape.aspect.fit(shape.width, shape.height);
    let format = match (shape.full, shape.sd) {
        (false, true) => 33,
        (false, false) => 34,
        (true, true) => 35,
        (true, false) => 36,
    };
    [
        format,
        ((W - w) / 2) as u32,
        ((H - h) / 2) as u32,
        w as u32,
        h as u32,
        shape.width as u32,
        shape.height as u32,
    ]
}

/// Where the compositor puts it.
fn place(shape: Shape) -> Place {
    let [_, x, y, w, h, ..] = frame(shape).map(|word| word as usize);
    Place {
        columns: x..x + w,
        rows: y..y + h,
    }
}

#[derive(PartialEq, Eq)]
enum Controls {
    Empty,
    Ready { visible: bool },
    Refit,
}

/// Geometry of the last page selected for drawing. No pixels or page addresses.
struct LastPage {
    areas: [[u32; 4]; 2],
    since: u64,
}

impl LastPage {
    fn sizes(&self) -> [[u32; 2]; 2] {
        self.areas.map(|[_, _, w, h]| [w, h])
    }
}

#[derive(Default)]
struct Coverage {
    last: Option<LastPage>,
    most: u64,
    sizes: [[u32; 2]; 2],
}

impl Coverage {
    fn count(&mut self, pictures: u64) {
        if let Some(last) = &self.last {
            let n = pictures - last.since;
            if n > self.most {
                self.most = n;
                self.sizes = last.sizes();
            }
        }
    }

    fn change(&mut self, areas: [[u32; 4]; 2], pictures: u64) {
        if self.last.as_ref().is_none_or(|last| last.areas != areas) {
            self.count(pictures);
            self.last = Some(LastPage {
                areas,
                since: pictures,
            });
        }
    }

    fn report(mut self, pictures: u64, line: &mut String) {
        use std::fmt::Write;
        self.count(pictures);
        if let Some(last) = self.last {
            let [[w, h], [w2, h2]] = last.sizes();
            let [[a, b], [a2, b2]] = self.sizes;
            let _ = writeln!(
                line,
                "video: gpu last areas {w}x{h} {w2}x{h2} over {} new pictures, longest {a}x{b} {a2}x{b2} over {}",
                pictures - last.since,
                self.most
            );
        }
    }
}

pub struct Movie {
    gpu: Pipes,
    shape: Option<Shape>,
    fresh: bool,
    pages: Pages,
    finished: Option<Tile>,
    layout: Controls,
    coverage: Coverage,
    draws: u64,
    repeats: u64,
    controls: u64,
    uploads: u64,
    timing: crate::timing::Graphics,
}

impl Movie {
    /// Complete the private window check before accepting any pictures.
    pub fn open(device: &File, channel: &Channel) -> Result<Self> {
        let pages = Pages::start(device)?;
        Ok(Self::new(
            Pipes::connect(device, channel.reader()?, &pages.overlay)?,
            pages,
        ))
    }

    fn new(gpu: Pipes, pages: Pages) -> Self {
        Self {
            gpu,
            shape: None,
            fresh: false,
            pages,
            finished: None,
            layout: Controls::Empty,
            coverage: Coverage::default(),
            draws: 0,
            repeats: 0,
            controls: 0,
            uploads: 0,
            timing: crate::timing::Graphics::default(),
        }
    }

    pub fn receive(&mut self, channel: &mut Channel) -> Result<()> {
        // Upload before releasing the file. Waiting until prepare would
        // strand the first receipt while a browser page is still missing.
        let before = self.shape;
        self.shape = channel.consume(|shape, _| {
            let (_, upload) = self.gpu.stage(frame(shape), &[])?;
            self.timing.planes.record(upload);
            Ok(())
        })?;
        self.fresh = self.shape.is_some();
        if self.shape.is_none() {
            // Retain the validated slot sequence across seeks, but the
            // next picture must replace both textures and controls.
            self.discard()?;
            self.totals();
        } else if matches!(self.layout, Controls::Ready { .. })
            && let (Some(old), Some(new)) = (before, self.shape)
            && old != new
            && place(old) != place(new)
        {
            // A wider picture can bring previously irrelevant black
            // coverage into view. Finish an old read here so the poll
            // loop returns that page's receipt with the new drawing.
            self.collect()?;
            self.layout = Controls::Refit;
        }
        Ok(())
    }

    /// Only a movie with a prior texture can continue while an update
    /// is outstanding. Its caller holds the receiver flip until ready.
    pub fn queue(&mut self, page: Page) -> Result<bool> {
        let Some(shape) = self
            .shape
            .filter(|_| matches!(self.layout, Controls::Ready { .. }))
        else {
            return Ok(false);
        };
        self.pages.queue(page, place(shape))?;
        Ok(true)
    }

    pub fn waiting(&self) -> Option<(&File, Duration)> {
        self.pages
            .remaining()
            .map(|remaining| (self.pages.control(), remaining))
    }

    /// The final movie receipt can arrive during a page read. Wait
    /// within the original deadline and let the poll loop present it.
    pub fn collect(&mut self) -> Result<()> {
        if self.pages.remaining().is_some() {
            self.finished = Some(self.pages.take()?);
        }
        Ok(())
    }

    /// The next movie begins with the page that is there then. The compositor still gets this one,
    /// because the reader only hands over what differs from it.
    pub fn discard(&mut self) -> Result<()> {
        self.collect()?;
        if let Some(tile) = self.finished.take() {
            self.stage(&tile)?;
        }
        self.layout = Controls::Empty;
        Ok(())
    }

    fn stage(&mut self, tile: &Tile) -> Result<()> {
        let start = Instant::now();
        let (sent, upload) = self.gpu.stage(tile.args, tile.header())?;
        self.timing.tail.record(sent.elapsed());
        self.timing.upload.record(upload);
        self.timing.inline += u64::from(tile.reader == std::thread::current().id());
        self.timing.read.record(tile.read);
        self.timing.scan.record(tile.scan);
        self.timing.send.record(sent - start);
        self.controls += 1;
        self.uploads += (tile.header().len() + tile.bytes) as u64;
        Ok(())
    }

    fn update(&mut self, page: Page, shape: Shape, changed: bool) -> Result<()> {
        if self.layout == Controls::Refit && (!changed || self.finished.is_some()) {
            // Preserve every delta in order. In particular the reader's
            // comparison already includes any completed, unsent patch.
            if let Some(tile) = self.finished.take() {
                self.stage(&tile)?;
            }
            self.pages.refit(place(shape))?;
        } else if self.finished.is_none() && self.pages.remaining().is_none() {
            // First frame or a new timeline. There is no previous
            // texture that can safely stand in for this page.
            self.pages.queue(page, place(shape))?;
        }
        self.collect()?;
        let tile = self.finished.take().ok_or(io::ErrorKind::InvalidData)?;
        self.stage(&tile)?;
        // Count consecutive pictures under the same blend geometry, even if the
        // bar itself changes. Discarding a late upload never selects it for a draw.
        let areas = tile.visible();
        self.coverage.change(areas, self.draws - self.repeats);
        // The first visible rectangle has a width whenever either strip
        // will be blended. Dirty bytes alone can also mean clearing it.
        self.layout = Controls::Ready {
            visible: areas[0][2] != 0,
        };
        Ok(())
    }

    pub fn totals(&mut self) {
        let coverage = std::mem::take(&mut self.coverage);
        if self.draws != 0 || self.controls != 0 {
            let mut line = format!(
                "video: gpu drawn {} repeats {} controls {} bytes {}\n",
                self.draws, self.repeats, self.controls, self.uploads
            );
            coverage.report(self.draws - self.repeats, &mut line);
            let _ = io::stderr().write_all(line.as_bytes());
            self.draws = 0;
            self.repeats = 0;
            self.controls = 0;
            self.uploads = 0;
        }
        // A clear can arrive after staging, before the first browser page.
        self.timing.report();
    }

    pub fn prepare(&mut self, page: Page, changed: bool) -> Result<Option<u32>> {
        let Some(shape) = self.shape else {
            return Ok(None);
        };
        if changed || !matches!(self.layout, Controls::Ready { .. }) {
            self.update(page, shape, changed)?;
        }
        let before = Instant::now();
        let offset = self.gpu.frame(DRAW_STAGED, &[])?;
        self.repeats += u64::from(!self.fresh);
        self.timing.draw(
            before.elapsed(),
            self.fresh,
            matches!(self.layout, Controls::Ready { visible: true }),
        );
        self.fresh = false;
        self.draws += 1;
        Ok(Some(offset))
    }

    // The GPU rotates its own slots. The screen still owns exchange receipts.
    pub fn presented(&mut self) {}
}

impl Drop for Movie {
    fn drop(&mut self) {
        self.gpu.stop();
        self.totals();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::FRAME;
    use std::io::Read;
    use std::os::unix::fs::FileExt;

    #[test]
    fn a_final_redraw_preserves_the_longest_run_of_new_pictures() {
        let mut cover = Coverage::default();
        let title_and_bar = [[120, 96, 660, 56], [64, 976, 1792, 8]];
        cover.change(title_and_bar, 0);
        cover.change(title_and_bar, 16);
        let mut shifted = title_and_bar;
        shifted[0][0] += 1;
        cover.change(shifted, 20);
        cover.change([[0; 4]; 2], 38);
        let mut line = String::new();
        cover.report(38, &mut line);
        assert_eq!(
            line,
            "video: gpu last areas 0x0 0x0 over 0 new pictures, longest 660x56 1792x8 over 20\n"
        );
    }

    #[test]
    fn video_format_and_fitted_rectangle_keep_the_plane_dimensions() {
        for (full, sd, op) in [(0, 1, 33), (0, 0, 34), (1, 1, 35), (1, 0, 36)] {
            let shape = Shape::new([960, 720, full, sd]).unwrap();
            assert_eq!(frame(shape), [op, 240, 0, 1440, 1080, 960, 720]);
            assert_eq!(
                frame(shape.with_aspect(4, 3)),
                [op, 0, 0, 1920, 1080, 960, 720]
            );
        }
    }

    #[test]
    fn only_a_successful_stage_can_release_the_picture_before_the_first_page() -> Result<()> {
        for accepted in [true, false] {
            let (pipes, mut wire, _flips) = Pipes::test_pair()?;
            let device = File::open("/dev/null")?;
            let mut movie = Movie::new(pipes, Pages::start(&device)?);
            let (mut player, mut screen) = Channel::test_pair()?;
            let shape = Shape::new([854, 480, 0, 0]).unwrap();
            player.send(Some((shape, &vec![27; shape.bytes()])))?;
            // The helper has finished reading the instruction. The
            // renderer has not yet released the packed planes.
            std::thread::scope(|s| -> Result<()> {
                let stage = s.spawn(|| movie.receive(&mut screen));
                wire.set_read_timeout(Some(Duration::from_secs(2)))?;
                let mut cmd = [0; 32];
                wire.read_exact(&mut cmd)?;
                assert_eq!(&cmd[..8], b"LGP1\x22\0\0\0");
                assert!(!player.ready()?);
                assert_eq!(
                    player.send(None).unwrap_err().kind(),
                    io::ErrorKind::WouldBlock
                );
                wire.write_all(&[1, 0, 0, 0, if accepted { b'K' } else { b'X' }])?;
                assert_eq!(stage.join().unwrap().is_ok(), accepted);
                Ok(())
            })?;
            assert_eq!(player.ready()?, accepted);
            assert_eq!(movie.shape, accepted.then_some(shape));
            if accepted {
                assert_eq!(movie.timing.planes.to_string(), "1/1");
                player.drain()?;
                assert!(screen.drain_requested()?);
                assert!(player.cancel_drain()?);
                movie.receive(&mut screen)?;
                assert!(player.ready()? && movie.shape.is_none());
                assert_eq!(movie.timing.planes.to_string(), "0/0");
            }
        }
        Ok(())
    }

    #[test]
    fn a_clear_retires_both_pending_and_completed_reads_but_the_compositor_gets_them() -> Result<()>
    {
        for finish_first in [false, true] {
            let (pipes, mut wire, mut flips) = Pipes::test_pair()?;
            let path = std::env::temp_dir().join(format!("gpu-clear-{}", std::process::id()));
            let device = File::create_new(&path)?;
            std::fs::remove_file(path)?;
            let page = Page::new(0)?;
            let mut movie = Movie::new(pipes, Pages::start(&device)?);
            device.set_len(u64::from(page.offset() + FRAME))?;
            let (mut player, mut screen) = Channel::test_pair()?;
            let shape = Shape::new([2, 2, 0, 0]).unwrap();
            player.send(Some((shape, &[128; 6])))?;
            wire.write_all(b"\0\0\0\0K")?;
            movie.receive(&mut screen)?;
            assert!(player.ready()?);
            wire.write_all(b"\0\0\0\0KK")?;
            flips.write_all(&[1])?;
            movie.prepare(page, false)?;
            assert!(movie.queue(page)?);
            if finish_first {
                movie.collect()?;
            }
            player.send(None)?;
            wire.write_all(b"\0\0\0\0K")?;
            movie.receive(&mut screen)?;
            assert!(player.ready()?);
            assert!(
                movie.finished.is_none()
                    && movie.layout == Controls::Empty
                    && movie.waiting().is_none()
            );
            assert!(movie.prepare(page, true)?.is_none());
            drop(movie);
            let mut messages = Vec::new();
            wire.read_to_end(&mut messages)?;
            assert_eq!(messages.len(), 4 * 32 + 2 * 16);
        }
        Ok(())
    }

    #[test]
    fn a_new_flip_and_a_new_aspect_in_one_poll_use_only_the_new_page() -> Result<()> {
        let (pipes, mut wire, mut flips) = Pipes::test_pair()?;
        let path = std::env::temp_dir().join(format!("gpu-both-{}", std::process::id()));
        let device = File::create_new(&path)?;
        std::fs::remove_file(path)?;
        let mut movie = Movie::new(pipes, Pages::start(&device)?);
        let (mut player, mut screen) = Channel::test_pair()?;
        let square = Shape::new([2, 2, 0, 0]).unwrap();
        flips.write_all(&[1, 2])?;
        for (i, shape) in [square, square.with_aspect(16, 9)].into_iter().enumerate() {
            let page = Page::new(i as u8)?;
            device.set_len(u64::from(page.offset() + FRAME))?;
            device.write_all_at(&[0, 0, 0, 100 + i as u8], page.offset().into())?;
            player.send(Some((shape, &[128; 6])))?;
            wire.write_all(b"\0\0\0\0K\0\0\0\0KK")?;
            movie.receive(&mut screen)?;
            assert!(player.ready()?);
            assert!(!movie.queue(page)?);
            movie.prepare(page, true)?;
        }
        assert_eq!(movie.controls, 2);
        let mut pixel = [0; 4];
        movie.pages.overlay.read_exact_at(&mut pixel, 0)?;
        assert_eq!(pixel, [0, 0, 0, 101]);
        Ok(())
    }

    #[test]
    fn wider_movie_sees_black_coverage_without_another_receiver_flip() -> Result<()> {
        for pending in [false, true] {
            let (pipes, mut wire, mut flips) = Pipes::test_pair()?;
            let path = std::env::temp_dir().join(format!("gpu-fit-{}", std::process::id()));
            let device = File::create_new(&path)?;
            std::fs::remove_file(path)?;
            let mut movie = Movie::new(pipes, Pages::start(&device)?);
            let page = Page::new(0)?;
            let offset = u64::from(page.offset());
            device.set_len(offset + u64::from(FRAME))?;
            let marker = [0, 0, 0, 127];
            device.write_all_at(&marker, offset)?;
            let (mut player, mut screen) = Channel::test_pair()?;
            let square = Shape::new([2, 2, 0, 0]).unwrap();
            let wide = square.with_aspect(16, 9);
            flips.write_all(&[0, 1, 2, 0])?;
            player.send(Some((square, &[128; 6])))?;
            wire.write_all(b"\0\0\0\0K\0\0\0\0KK")?;
            movie.receive(&mut screen)?;
            assert!(player.ready()?);
            movie.prepare(page, true)?;
            assert_eq!(movie.uploads, 16);
            wire.read_exact(&mut [0; 112])?;
            if pending {
                // A read can still be in progress when the aspect changes.
                device.write_all_at(&marker, offset + 4)?;
                assert!(movie.queue(page)?);
            } else {
                // The receiver is free to reuse an acknowledged page.
                device.set_len(0)?;
            }
            player.send(Some((wide, &[128; 6])))?;
            wire.write_all(b"\0\0\0\0K")?;
            if pending {
                wire.write_all(b"\0\0\0\0K")?;
            }
            wire.write_all(b"\0\0\0\0KK")?;
            movie.receive(&mut screen)?;
            assert!(player.ready()? && movie.waiting().is_none());
            let drawn = movie.prepare(page, pending);
            let count = 1 + usize::from(pending);
            assert_eq!(movie.uploads, 16 + 16 * count as u64 + 4 * count as u64);
            assert!(drawn?.is_some());
            let mut bytes = vec![0; 4 * count];
            movie.pages.overlay.read_exact_at(&mut bytes, 0)?;
            assert_eq!(bytes, marker.repeat(count));
            let mut sent = vec![0; 32 + count * 48 + 32];
            wire.read_exact(&mut sent)?;
            let last = sent.len() - 80;
            assert_eq!(&sent[last..last + 8], b"LGP1\x20\0\0\0");
            assert_eq!(sent[last + 16], count as u8);
            assert_eq!(sent[last + 20], 1);
            let last = movie.coverage.last.as_ref().unwrap();
            assert_eq!(last.sizes(), [[count as u32, 1], [0; 2]]);
            assert_eq!(last.since, 1);
            // A new coded resolution with the same display geometry needs no scan.
            let larger = Shape::new([32, 18, 0, 1]).unwrap();
            player.send(Some((larger, &vec![128; larger.bytes()])))?;
            wire.write_all(b"\0\0\0\0KK")?;
            movie.receive(&mut screen)?;
            assert!(player.ready()?);
            movie.prepare(page, false)?;
            assert_eq!(movie.controls, 1 + count as u64);
            assert_eq!(movie.coverage.last.as_ref().unwrap().since, 1);
            // Shrink back. The colorless strip no longer needs to be drawn.
            player.send(Some((square, &[128; 6])))?;
            wire.write_all(b"\0\0\0\0K\0\0\0\0KK")?;
            movie.receive(&mut screen)?;
            assert!(player.ready()?);
            movie.prepare(page, false)?;
            let mut rest = [0; 64 + 112];
            wire.read_exact(&mut rest)?;
            assert_eq!(&rest[96..104], b"LGP1\x20\0\0\0");
            assert_eq!(&rest[104..144], &[0; 40]);
            // Square, wide, unchanged wide, then square again. The
            // same retained overlay is visible on both wide frames.
            assert_eq!(movie.timing.draw_counts(), [2, 2, 0]);
            assert_eq!(movie.coverage.last.as_ref().unwrap().since, 3);
            assert_eq!(movie.coverage.last.as_ref().unwrap().sizes(), [[0; 2]; 2]);
        }
        Ok(())
    }

    #[test]
    fn idle_pages_do_nothing_and_a_paused_movie_refreshes_only_controls() -> Result<()> {
        let (pipes, mut wire, mut flips) = Pipes::test_pair()?;
        let path = std::env::temp_dir().join(format!("gpu-page-{}", std::process::id()));
        let device = File::create_new(&path)?;
        std::fs::remove_file(path)?;
        let mut movie = Movie::new(pipes, Pages::start(&device)?);
        let page = Page::new(1)?;
        let offset = u64::from(page.offset());
        assert_eq!(movie.prepare(page, true)?, None);
        assert!(movie.layout == Controls::Empty);
        device.set_len(offset + u64::from(FRAME))?;
        device.write_all_at(&[1, 2, 3, 255], offset)?;

        let (mut player, mut screen) = Channel::test_pair()?;
        let shape = Shape::new([2, 2, 0, 0]).unwrap();
        player.send(Some((shape, &[128; 6])))?;
        wire.write_all(b"\0\0\0\0K")?;
        movie.receive(&mut screen)?;
        assert!(player.ready()?);
        wire.write_all(b"\0\0\0\0KK\0\0\0\0KK")?;
        flips.write_all(&[1, 2])?;
        let slot = movie.prepare(page, false)?.unwrap();
        movie.presented();
        device.write_all_at(&[0; 4], offset)?;
        assert!(movie.queue(page)?);
        assert!(movie.waiting().is_some());
        movie.collect()?;
        assert!(movie.waiting().is_none());
        assert_eq!(movie.prepare(page, true)?, Some(slot + FRAME));
        movie.presented();
        assert_eq!(
            (movie.draws, movie.repeats, movie.controls, movie.uploads),
            (2, 1, 2, 2 * (16 + 4))
        );
        assert_eq!(movie.timing.draw_counts(), [0, 1, 1]);
        assert_eq!(movie.coverage.last.as_ref().unwrap().since, 1);
        assert_eq!(movie.coverage.last.as_ref().unwrap().sizes(), [[0; 2]; 2]);

        player.send(None)?;
        movie.receive(&mut screen)?;
        assert_eq!(movie.timing.draw_counts(), [0; 3]);
        assert!(movie.coverage.last.is_none());
        assert!(movie.shape.is_none() && movie.layout == Controls::Empty);
        assert_eq!(movie.prepare(page, false)?, None);
        drop(movie);
        let mut messages = Vec::new();
        wire.read_to_end(&mut messages)?;
        assert_eq!(messages.len(), 5 * 32 + 2 * 16);
        assert_eq!(&messages[..8], b"LGP1\x22\0\0\0");
        assert_eq!(&messages[32..40], b"LGP1\x20\0\0\0");
        let pixel = [0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
        assert_eq!(&messages[64..80], &pixel);
        assert_eq!(&messages[80..88], b"LGP1\x0b\0\0\0");
        assert_eq!(&messages[112..120], b"LGP1\x20\0\0\0");
        assert_eq!(&messages[120..144], &[0; 24]);
        assert_eq!(&messages[144..160], &pixel);
        assert_eq!(&messages[160..168], b"LGP1\x0b\0\0\0");
        Ok(())
    }
}
