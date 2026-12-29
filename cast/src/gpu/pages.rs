// SPDX-License-Identifier: GPL-2.0-or-later
//! Read the browser's completed page while pictures continue using the
//! previous controls. Only the screen loop can acknowledge a browser flip.
//!
//! The compositor keeps the page in a texture. To upload a whole one takes as long as three pictures
//! of the movie, and Google's receiver moves its progress bar at every picture for the first five
//! seconds. So this reader remembers what the texture has and hands over only the part that differs.
//! For that the compositor has to get every tile, in this order, also when its page is out of date.
use crate::frames::{FRAME, ROW, WIDTH};
use crate::pictures::Mapping;
use crate::screen::Page;
use std::fs::File;
use std::io::{ErrorKind, Read, Result, Write};
use std::ops::Range;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(2);
const W: usize = WIDTH as usize;
const PITCH: usize = ROW as usize;
const CONTROLS: u32 = 32;
const TWO_AREAS: u32 = 37; // CAST_PAGE_PAIR in cast/gpu/page.h
type Rect = [u32; 4];

// A split through the middle of a word saves little. Look every
// eight rows, at most 60 KiB of BGRA apart, while scanning once.
const BAND: usize = 8;
const BANDS: usize = (crate::frames::HEIGHT as usize).div_ceil(BAND);

/// All bits of a pixel, those that say how much it covers, and those of its color.
const ALL: u32 = !0;
const COVER: u32 = 0xff00_0000;
const COLOR: u32 = !COVER;

/// Where the movie is on the screen.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) columns: Range<usize>,
    pub(super) rows: Range<usize>,
}

impl Place {
    /// The parts of a row of the page, each with the bits that count there: these `bits` in front of the
    /// movie, and only the color beside it. The screen is black there already, so black over it
    /// changes nothing. With an upright movie the page has black on two thirds of the screen.
    fn parts(&self, y: usize, bits: u32) -> [(Range<usize>, u32); 3] {
        let movie = match self.rows.contains(&y) {
            true => self.columns.clone(),
            false => 0..0,
        };
        [
            (0..movie.start, COLOR),
            (movie.clone(), bits),
            (movie.end..W, COLOR),
        ]
    }
}

// Read a row once for both the occupied area and the upload. On the TV
// separate scans took 78 ms on average even when just a bar moved.
const GROUP: usize = 16;
const GROUPS: usize = W / GROUP;
const _: () = assert!(W.is_multiple_of(GROUP));
type Summary = [[u32; 2]; GROUPS];

/// One word collects every set bit in these pixels. The second word
/// collects every difference from the retained texture.
#[cfg(any(test, not(target_arch = "arm")))]
fn summarize_scalar(new: &[u8; PITCH], old: &[u8; PITCH], out: &mut Summary) {
    for ((new, old), words) in new
        .as_chunks::<{ 4 * GROUP }>()
        .0
        .iter()
        .zip(old.as_chunks::<{ 4 * GROUP }>().0)
        .zip(out)
    {
        *words = [0; 2];
        for (&new, &old) in new.as_chunks::<4>().0.iter().zip(old.as_chunks::<4>().0) {
            let word = u32::from_le_bytes(new);
            words[0] |= word;
            words[1] |= word ^ u32::from_le_bytes(old);
        }
    }
}

#[cfg(not(target_arch = "arm"))]
use summarize_scalar as summarize;

/// Each iteration consumes 16 BGRA pixels from each row, folds the
/// vectors into two pairs, then transposes the pairs for the last OR.
/// Use byte loads so that neither input has an alignment requirement.
#[cfg(target_arch = "arm")]
fn summarize(new: &[u8; PITCH], old: &[u8; PITCH], out: &mut Summary) {
    const _: () = assert!(GROUP == 16 && GROUPS > 0 && PITCH == GROUPS * 64);
    // SAFETY: the two fixed inputs contain GROUPS blocks of 64 bytes.
    // The exclusive result holds exactly GROUPS pairs of words. These
    // are ordinary copied bytes in RAM, never device mappings.
    unsafe {
        core::arch::asm!(
            ".fpu neon",
            "2:",
            "vld1.8 {{d0-d3}}, [{new}]!",
            "vld1.8 {{d4-d7}}, [{old}]!",
            "vld1.8 {{d8-d11}}, [{new}]!",
            "vld1.8 {{d12-d15}}, [{old}]!",
            "veor q2, q2, q0",
            "veor q3, q3, q1",
            "veor q6, q6, q4",
            "veor q7, q7, q5",
            "vorr q0, q0, q1",
            "vorr q4, q4, q5",
            "vorr q2, q2, q3",
            "vorr q6, q6, q7",
            "vorr q0, q0, q4",
            "vorr q2, q2, q6",
            "vorr d0, d0, d1",
            "vorr d4, d4, d5",
            "vtrn.32 d0, d4",
            "vorr d0, d0, d4",
            "vst1.32 {{d0}}, [{out}]!",
            "subs {left}, {left}, #1",
            "bne 2b",
            new = inout(reg) new.as_ptr() => _,
            old = inout(reg) old.as_ptr() => _,
            out = inout(reg) out.as_mut_ptr() => _,
            left = inout(reg) GROUPS => _,
            out("d0") _, out("d1") _, out("d2") _, out("d3") _,
            out("d4") _, out("d5") _, out("d6") _, out("d7") _,
            out("d8") _, out("d9") _, out("d10") _, out("d11") _,
            out("d12") _, out("d13") _, out("d14") _, out("d15") _,
            options(nostack)
        );
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Bounds {
    const EMPTY: Self = Self {
        left: W,
        top: usize::MAX,
        right: 0,
        bottom: 0,
    };

    /// A group that straddles the edge of the movie can use different
    /// masks on its two sides. Confirm those fragments pixel by pixel.
    /// Elsewhere only a possible extension needs its exact column.
    fn add(
        &mut self,
        y: usize,
        mut columns: Range<usize>,
        included: impl Fn(usize) -> bool,
    ) -> bool {
        if columns.len() != GROUP || columns.start < self.left {
            let Some(x) = columns.clone().find(|&x| included(x)) else {
                return false;
            };
            self.left = self.left.min(x);
        }
        if columns.end > self.right
            && let Some(x) = columns.rfind(|&x| included(x))
        {
            self.right = self.right.max(x + 1);
        }
        self.top = self.top.min(y);
        self.bottom = y + 1;
        true
    }

    /// Only the outermost two occupied groups of a span can extend
    /// the bounds. At either edge skip a partial group whose set bits
    /// all lie on the other side of the movie boundary.
    fn span<const WORD: usize>(
        &mut self,
        y: usize,
        part: Range<usize>,
        groups: &Summary,
        mask: u32,
        included: impl Fn(usize) -> bool,
    ) {
        let start = part.start / GROUP;
        let end = part.end.div_ceil(GROUP);
        let mut marked = groups[start..end]
            .iter()
            .enumerate()
            .filter(|(_, summary)| summary[WORD] & mask != 0)
            .map(|(i, _)| {
                let at = (i + start) * GROUP;
                part.start.max(at)..part.end.min(at + GROUP)
            });
        if marked.any(|columns| self.add(y, columns, &included)) {
            marked.rev().any(|columns| self.add(y, columns, &included));
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn pixels(self) -> usize {
        if self.bottom == 0 {
            return 0;
        }
        (self.bottom - self.top) * (self.right - self.left)
    }

    fn rect(self) -> Rect {
        if self.bottom == 0 {
            return [0; 4];
        }
        [
            self.left,
            self.top,
            self.right - self.left,
            self.bottom - self.top,
        ]
        .map(|n| n as u32)
    }
}

// Find the least work with one horizontal cut. There is no overlap,
// so translucent controls can never be blended twice. Leave small
// changes in one operation. A 1 MiB saving is about 5 ms of the
// measured 45 ms full-page upload on this TV.
fn areas(bands: &[Bounds; BANDS]) -> [Rect; 2] {
    let mut lower = [Bounds::EMPTY; BANDS];
    let mut whole = Bounds::EMPTY;
    for i in (0..BANDS).rev() {
        whole = whole.union(bands[i]);
        lower[i] = whole;
    }
    const MINIMUM: usize = (1 << 20) / 4;
    let mut best = whole.pixels();
    let mut result = [whole.rect(), [0; 4]];
    if best > MINIMUM {
        let mut upper = Bounds::EMPTY;
        for (band, rest) in bands.iter().zip(&lower[1..]) {
            upper = upper.union(*band);
            let cost = upper.pixels() + rest.pixels();
            if cost < best && cost + MINIMUM <= whole.pixels() {
                best = cost;
                result = [upper.rect(), rest.rect()];
            }
        }
    }
    result
}

/// With no old bits under the masks, each difference equals the
/// new value. Read just one row. In particular, never read 8 MiB
/// of retained pixels to find a few moving controls.
#[cfg(not(target_arch = "arm"))]
fn against_empty(new: &[u8; PITCH], out: &mut Summary) {
    for (group, words) in new.as_chunks::<{ 4 * GROUP }>().0.iter().zip(out) {
        let bits = group
            .as_chunks::<4>()
            .0
            .iter()
            .fold(0, |bits, &p| bits | u32::from_le_bytes(p));
        *words = [bits; 2];
    }
}

#[cfg(target_arch = "arm")]
fn against_empty(new: &[u8; PITCH], out: &mut Summary) {
    const _: () = assert!(GROUP == 16 && GROUPS > 0 && PITCH == GROUPS * 64);
    // SAFETY: as in summarize, each group reads one unaligned 64-byte
    // block of copied pixels and writes one exclusive pair of words.
    unsafe {
        core::arch::asm!(
            ".fpu neon",
            "2:",
            "vld1.8 {{d0-d3}}, [{new}]!",
            "vld1.8 {{d4-d7}}, [{new}]!",
            "vorr q0, q0, q1",
            "vorr q2, q2, q3",
            "vorr q0, q0, q2",
            "vorr d0, d0, d1",
            "vrev64.32 d1, d0",
            "vorr d0, d0, d1",
            "vst1.32 {{d0}}, [{out}]!",
            "subs {left}, {left}, #1",
            "bne 2b",
            new = inout(reg) new.as_ptr() => _,
            out = inout(reg) out.as_mut_ptr() => _,
            left = inout(reg) GROUPS => _,
            out("d0") _, out("d1") _, out("d2") _, out("d3") _,
            out("d4") _, out("d5") _, out("d6") _, out("d7") _,
            options(nostack)
        );
    }
}

/// Which retained pixels can affect another comparison at this fit.
/// A black margin can cover just one column of the movie. Keep the group
/// that contains it, even when that thin strip extends down the full page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Empty,
    One(u8),
    Many,
}

const _: () = assert!(GROUPS <= 256);

struct Retained {
    movie: Place,
    rows: [Row; crate::frames::HEIGHT as usize],
}

/// Color matters anywhere, even without alpha. A group across a movie
/// edge may have all of its coverage in the margin. Only count coverage
/// on the movie side when deciding which groups need the retained pixels.
fn contents(groups: &Summary, new: &[[u8; 4]], picture: Range<usize>) -> Row {
    let mut color = groups
        .iter()
        .enumerate()
        .filter(|(_, [bits, _])| bits & COLOR != 0);
    let mut row = match color.next() {
        Some((i, _)) if color.next().is_none() => Row::One(i as u8),
        Some(_) => return Row::Many,
        None => Row::Empty,
    };
    let mut x = picture.start;
    while x < picture.end {
        let group = x / GROUP;
        let end = ((group + 1) * GROUP).min(picture.end);
        if groups[group][0] & COVER != 0
            && (end - x == GROUP || new[x..end].iter().any(|p| p[3] != 0))
        {
            let hit = Row::One(group as u8);
            if row != Row::Empty && row != hit {
                return Row::Many;
            }
            row = hit;
        }
        x = end;
    }
    row
}

/// With one retained group the fast single-input scan still supplies
/// all new coverage. Replace only this group's differences. The edge
/// checks in Bounds::span continue to compare individual masked pixels.
fn compare_row(row: Row, new: &[u8; PITCH], old: &[u8; PITCH], groups: &mut Summary) {
    if row == Row::Many {
        summarize(new, old, groups);
        return;
    }
    against_empty(new, groups);
    if let Row::One(i) = row {
        const BLOCK: usize = GROUP * 4;
        let i = usize::from(i);
        let new = &new.as_chunks::<BLOCK>().0[i];
        let old = &old.as_chunks::<BLOCK>().0[i];
        let mut changed = 0;
        for (&a, &b) in new.as_chunks::<4>().0.iter().zip(old.as_chunks::<4>().0) {
            changed |= u32::from_le_bytes(a) ^ u32::from_le_bytes(b);
        }
        groups[i][1] = changed;
    }
}

type Regions = ([Rect; 2], [Rect; 2]);

#[cfg(test)]
fn regions(new: &[u8], old: &[u8], movie: &Place) -> Regions {
    scan(new, old, movie, None).0
}

fn scan(new: &[u8], old: &[u8], movie: &Place, before: Option<&Retained>) -> (Regions, Retained) {
    let before = before.filter(|c| c.movie == *movie);
    let mut retained = Retained {
        movie: movie.clone(),
        rows: [Row::Empty; crate::frames::HEIGHT as usize],
    };
    let mut visible = [Bounds::EMPTY; BANDS];
    let mut dirty = [Bounds::EMPTY; BANDS];
    let mut groups = [[0; 2]; GROUPS];
    let rows = new
        .as_chunks::<PITCH>()
        .0
        .iter()
        .zip(old.as_chunks::<PITCH>().0);
    for (y, (new, old)) in rows.enumerate() {
        let prior = before.map_or(Row::Many, |c| c.rows[y]);
        compare_row(prior, new, old, &mut groups);
        let (new, old) = (new.as_chunks::<4>().0, old.as_chunks::<4>().0);
        let parts = movie.parts(y, ALL);
        retained.rows[y] = contents(&groups, new, parts[1].0.clone());
        if prior == Row::Empty && retained.rows[y] == Row::Empty {
            continue;
        }
        // Both versions are blank everywhere outside this group under
        // the current masks. A changed fit or a second group takes the
        // full comparison. Keep the exact mask on either side of an edge.
        let narrow = match (prior, retained.rows[y]) {
            (Row::One(a), Row::One(b)) if a == b => Some(a),
            (Row::Empty, Row::One(i)) | (Row::One(i), Row::Empty) => Some(i),
            _ => None,
        };
        for (mut part, compare) in parts {
            if let Some(i) = narrow {
                let start = usize::from(i) * GROUP;
                part.start = part.start.max(start);
                part.end = part.end.min(start + GROUP);
            }
            if part.is_empty() {
                continue;
            }
            let cover = if compare == ALL { COVER } else { COLOR };
            visible[y / BAND].span::<0>(y, part.clone(), &groups, cover, |x| {
                u32::from_le_bytes(new[x]) & cover != 0
            });
            dirty[y / BAND].span::<1>(y, part, &groups, compare, |x| {
                (u32::from_le_bytes(new[x]) ^ u32::from_le_bytes(old[x])) & compare != 0
            });
        }
    }
    ((areas(&visible), areas(&dirty)), retained)
}

pub(super) struct Tile {
    /// What one sees of the page.
    pub(super) args: [u32; 7],
    /// First upload rectangle, then only on a split, the second
    /// visible and second upload rectangles. Pixels share one slot.
    part: [u8; 48],
    pub(super) bytes: usize,
    // Withhold the only writer while this tile is waiting for a GPU
    // acknowledgement. The next capture cannot reuse those pixels yet.
    writer: Option<Mapping>,
    pub(super) reader: std::thread::ThreadId,
    pub(super) read: Duration,
    pub(super) scan: Duration,
    recycle: SyncSender<Mapping>,
}

impl Tile {
    /// The same visible rectangles as the renderer receives. The other two are only uploads.
    pub(super) fn visible(&self) -> [Rect; 2] {
        let [_, x, y, w, h, ..] = self.args;
        let second = self.part[16..32].as_chunks::<4>().0;
        [
            [x, y, w, h],
            std::array::from_fn(|i| u32::from_le_bytes(second[i])),
        ]
    }

    pub(super) fn header(&self) -> &[u8] {
        if self.args[0] == TWO_AREAS {
            &self.part
        } else {
            &self.part[..16]
        }
    }
}

impl Drop for Tile {
    fn drop(&mut self) {
        if let Some(writer) = self.writer.take() {
            let _ = self.recycle.try_send(writer);
        }
    }
}

enum Source {
    Flip(Page),
    // The receiver can overwrite its slots as soon as the flip is
    // acknowledged. Re-evaluate only our private copy on a resize.
    Retained,
}

/// The reader's own side.
struct Reader {
    device: File,
    recycle: SyncSender<Mapping>,
    page: Vec<u8>,
    /// What the compositor's texture has once it got every tile so far. It begins empty.
    shown: Vec<u8>,
    retained: Option<Retained>,
}

impl Reader {
    fn capture(&mut self, source: Source, movie: &Place, mut writer: Mapping) -> Result<Tile> {
        let start = Instant::now();
        match source {
            Source::Flip(page) => {
                self.page.resize(FRAME as usize, 0);
                self.shown.resize(FRAME as usize, 0);
                if let Err(error) = self
                    .device
                    .read_exact_at(&mut self.page, u64::from(page.offset()))
                {
                    // The texture is unchanged. Never rescan a partial read.
                    self.page.clear();
                    let _ = self.recycle.try_send(writer);
                    return Err(error);
                }
            }
            Source::Retained if self.page.is_empty() => {
                let _ = self.recycle.try_send(writer);
                return Err(ErrorKind::InvalidInput.into());
            }
            Source::Retained => {}
        }
        let copied = Instant::now();
        let (([[x, y, w, h], second], dirty), retained) =
            scan(&self.page, &self.shown, movie, self.retained.as_ref());
        let kind = if second[2] != 0 || dirty[1][2] != 0 {
            TWO_AREAS
        } else {
            CONTROLS
        };
        let mut part = [0; 48];
        let words = [dirty[0], second, dirty[1]].into_iter().flatten();
        for (field, word) in part.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *field = word.to_le_bytes();
        }
        let bytes = dirty.iter().map(|r| (r[2] * r[3]) as usize * 4).sum();
        let pixels = writer.pixels(bytes)?;
        let mut offset = 0;
        for rect in dirty {
            let [left, top, width, height] = rect.map(|n| n as usize);
            for y in top..top + height {
                let row = y * PITCH + left * 4..y * PITCH + (left + width) * 4;
                pixels[offset..offset + row.len()].copy_from_slice(&self.page[row.clone()]);
                offset += row.len();
                self.shown[row.clone()].copy_from_slice(&self.page[row]);
            }
        }
        // Every difference under the current masks has now been
        // copied to shown. A failed read never advances this state.
        self.retained = Some(retained);
        Ok(Tile {
            args: [kind, x, y, w, h, 0, 0],
            part,
            bytes,
            writer: Some(writer),
            reader: std::thread::current().id(),
            read: copied - start,
            scan: copied.elapsed(),
            recycle: self.recycle.clone(),
        })
    }
}

pub(super) struct Pages {
    pub(super) overlay: File,
    spare: Receiver<Mapping>,
    requests: Option<SyncSender<(Source, Place, Mapping)>>,
    results: Receiver<Result<Tile>>,
    control: File,
    deadline: Option<Instant>,
    worker: Option<JoinHandle<()>>,
}

impl Pages {
    pub(super) fn start(device: &File) -> Result<Self> {
        let device = device.try_clone()?;
        // The screen helper's private /tmp contains only this anonymous
        // slot. The renderer never needs access to the framebuffer.
        #[cfg(not(test))]
        let path = std::path::PathBuf::from("/tmp/cast-overlay");
        #[cfg(test)]
        let path = {
            use std::sync::atomic::{AtomicU32, Ordering};
            static NEXT: AtomicU32 = AtomicU32::new(0);
            std::env::temp_dir().join(format!(
                "cast-overlay-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ))
        };
        let (writer, overlay) = Mapping::overlay(&path)?;
        let (requests, jobs) = sync_channel::<(Source, Place, Mapping)>(1);
        let (finished, results) = sync_channel(1);
        let (recycle, spare) = sync_channel(1);
        recycle
            .try_send(writer)
            .map_err(|_| ErrorKind::BrokenPipe)?;
        let (control, mut wake) = UnixStream::pair()?;
        control.set_nonblocking(true)?;
        wake.set_nonblocking(true)?;
        let worker = Builder::new().name("cast-page".into()).spawn(move || {
            // The two pages take memory only from the first movie on that needs this.
            let mut reader = Reader {
                device,
                recycle,
                page: Vec::new(),
                shown: Vec::new(),
                retained: None,
            };
            while let Ok((source, movie, writer)) = jobs.recv() {
                let tile = reader.capture(source, &movie, writer);
                // Publish first, then signal. There is room for exactly one
                // outstanding result and its byte, even for a failed read.
                if finished.try_send(tile).is_err() || wake.write_all(&[1]).is_err() {
                    break;
                }
            }
        })?;
        Ok(Self {
            overlay,
            spare,
            requests: Some(requests),
            results,
            control: File::from(OwnedFd::from(control)),
            deadline: None,
            worker: Some(worker),
        })
    }

    pub(super) fn queue(&mut self, page: Page, movie: Place) -> Result<()> {
        self.request(Source::Flip(page), movie)
    }

    pub(super) fn refit(&mut self, movie: Place) -> Result<()> {
        self.request(Source::Retained, movie)
    }

    fn request(&mut self, source: Source, movie: Place) -> Result<()> {
        if self.deadline.is_some() {
            return Err(ErrorKind::WouldBlock.into());
        }
        let writer = self.spare.try_recv().map_err(|_| ErrorKind::WouldBlock)?;
        let end = Instant::now() + LIMIT;
        self.requests
            .as_ref()
            .ok_or(ErrorKind::BrokenPipe)?
            .try_send((source, movie, writer))
            .map_err(|_| ErrorKind::BrokenPipe)?;
        self.deadline = Some(end);
        Ok(())
    }

    pub(super) fn remaining(&self) -> Option<Duration> {
        self.deadline
            .map(|end| end.saturating_duration_since(Instant::now()))
    }

    pub(super) fn control(&self) -> &File {
        &self.control
    }

    /// A drain can arrive before the readiness byte. Wait only for the
    /// remainder of the original request budget. Never queue over a timeout.
    pub(super) fn take(&mut self) -> Result<Tile> {
        let end = self.deadline.ok_or(ErrorKind::InvalidInput)?;
        loop {
            match self.control.read(&mut [0]) {
                Ok(1) => break,
                Ok(_) => return Err(ErrorKind::BrokenPipe.into()),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => (),
                Err(e) => return Err(e),
            }
            let left = end
                .checked_duration_since(Instant::now())
                .ok_or(ErrorKind::TimedOut)?;
            lumo_line::wait(&[self.control.as_fd()], left)?;
        }
        self.deadline = None;
        self.results.try_recv().map_err(|_| ErrorKind::BrokenPipe)?
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        self.requests.take();
        if self.deadline.is_some() {
            let _ = self.take();
        }
        // Once idle, the disconnected request channel ends the worker.
        // If a device read timed out, do not block the display on a join.
        // The worker owns its descriptor and can only discard its result.
        if self.deadline.is_none()
            && let Some(worker) = self.worker.take()
        {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::{COUNT, HEIGHT, OFFSET};
    use std::sync::atomic::{AtomicU32, Ordering};

    fn screen() -> Result<File> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "cast-page-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let file = File::create_new(&path)?;
        std::fs::remove_file(path)?;
        file.set_len(u64::from(OFFSET + COUNT * FRAME))?;
        Ok(file)
    }

    /// A movie that fills the screen.
    fn full() -> Place {
        Place {
            columns: 0..W,
            rows: 0..HEIGHT as usize,
        }
    }

    /// The page over an upright movie of 720x1280: black beside it, and a hole for it.
    fn upright() -> (Vec<u8>, Place) {
        let mut page = [0, 0, 0, 255].repeat(W * HEIGHT as usize);
        for row in page.as_chunks_mut::<PITCH>().0 {
            row[656 * 4..1264 * 4].fill(0);
        }
        let movie = Place {
            columns: 656..1264,
            rows: 0..HEIGHT as usize,
        };
        (page, movie)
    }

    fn fill(page: &mut [u8], [x, y, w, h]: [usize; 4], pixel: [u8; 4]) {
        for row in page.as_chunks_mut::<PITCH>().0[y..y + h].iter_mut() {
            row.as_chunks_mut::<4>().0[x..x + w].fill(pixel);
        }
    }

    fn seen(page: &[u8], movie: &Place) -> [Rect; 2] {
        regions(page, &vec![0; page.len()], movie).0
    }

    #[test]
    fn what_one_sees_of_a_page_has_every_pixel_that_covers_the_movie() {
        let mut page = vec![0; 4 * PITCH];
        assert_eq!(seen(&page, &full()), [[0; 4], [0; 4]]);
        page[0..4].copy_from_slice(&[7, 5, 2, 0]);
        page[4..8].copy_from_slice(&[7, 5, 2, 9]);
        page[2 * PITCH + 8..2 * PITCH + 12].copy_from_slice(&[4, 8, 12, 255]);
        assert_eq!(seen(&page, &full()), [[1, 0, 2, 3], [0; 4]]);
        fill(&mut page, [0, 1, W, 2], [1; 4]);
        assert_eq!(seen(&page, &full()), [[0, 0, WIDTH, 3], [0; 4]]);
    }

    #[test]
    fn black_beside_an_upright_movie_is_nothing_that_one_sees() {
        let (mut page, movie) = upright();
        assert_eq!(seen(&page, &movie), [[0; 4], [0; 4]]);
        fill(&mut page, [1400, 900, 300, 40], [90; 4]);
        assert_eq!(seen(&page, &movie), [[1400, 900, 300, 40], [0; 4]]);
        // In front of the movie even black covers something.
        fill(&mut page, [900, 540, 1, 1], [0, 0, 0, 1]);
        assert_eq!(
            seen(&page, &movie),
            [[900, 540, 1, 1], [1400, 900, 300, 40]]
        );
        // Before the page has a hole for the movie.
        let page = [0, 0, 0, 255].repeat(W * HEIGHT as usize);
        assert_eq!(seen(&page, &movie), [[656, 0, 608, 1080], [0; 4]]);
    }

    #[test]
    fn black_above_and_below_a_wide_movie_is_nothing_either() {
        let mut page = [0, 0, 0, 255].repeat(W * HEIGHT as usize);
        fill(&mut page, [0, 140, W, 800], [0; 4]);
        page[1000 * PITCH + 7 * 4] = 3;
        let movie = Place {
            columns: 0..W,
            rows: 140..940,
        };
        assert_eq!(seen(&page, &movie), [[7, 1000, 1, 1], [0; 4]]);
    }

    #[test]
    fn both_masks_match_each_pixel_even_at_a_movie_edge() {
        // Include mixed groups, top/bottom borders and isolated changes
        // on both sides of the last boundary of a row.
        for shift in 0..GROUP {
            let movie = Place {
                columns: 632 + shift..(W - 632 - shift),
                rows: 1..5,
            };
            let mut new = vec![0u8; 6 * PITCH];
            let mut old = new.clone();
            for x in [
                0,
                16,
                631 + shift,
                632 + shift,
                W - 633 - shift,
                W - 632 - shift,
                W - 1,
            ] {
                for y in [0, 1, 4, 5] {
                    for channel in 0..4 {
                        let at = y * PITCH + x * 4 + channel;
                        let mask = if movie.columns.contains(&x) && movie.rows.contains(&y) {
                            [channel == 3, true]
                        } else {
                            [channel != 3, channel != 3]
                        };
                        let one = [x as u32, y as u32, 1, 1];
                        let marked = |yes| [if yes { one } else { [0; 4] }, [0; 4]];
                        new[at] = 1 << (x % 8);
                        assert_eq!(
                            regions(&new, &old, &movie),
                            (marked(mask[0]), marked(mask[1]))
                        );
                        old[at] = new[at];
                        assert_eq!(regions(&new, &old, &movie), (marked(mask[0]), [[0; 4]; 2]));
                        new[at] = 0;
                        assert_eq!(regions(&new, &old, &movie), ([[0; 4]; 2], marked(mask[1])));
                        old[at] = 0;
                    }
                }
            }
        }
    }

    #[test]
    fn moving_controls_match_independent_pixel_checks_through_refits() {
        let mut seed = 1955u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed as usize
        };
        const LINES: usize = 3 * BAND;
        let mut shown = vec![0; LINES * PITCH];
        let mut clear = None;
        for n in 0..96 {
            let edge = (n / 3) % GROUP;
            let movie = Place {
                columns: 640 + edge..1280 - edge,
                rows: (n / 6) % 9..LINES - (n / 6) % 7,
            };
            let mut page = vec![0u8; shown.len()];
            for y in 0..LINES {
                let dense = next() % 5 == 0;
                for x in 0..W {
                    let pick = next() >> 8;
                    let i = y * PITCH + x * 4;
                    if dense || pick % 3000 < 2 {
                        page[i..i + 4].copy_from_slice(&next().to_le_bytes()[..4]);
                    } else if !movie.columns.contains(&x) || !movie.rows.contains(&y) {
                        page[i + 3] = pick as u8;
                    }
                }
            }
            let mut seen = [Bounds::EMPTY; BANDS];
            let mut wrote = seen;
            let mut occupied = [Row::Empty; LINES];
            for y in 0..LINES {
                for x in 0..W {
                    let at = (y * W + x) * 4;
                    let pixel =
                        |bytes: &[u8]| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
                    let (new, old) = (pixel(&page), pixel(&shown));
                    let inside = movie.columns.contains(&x) && movie.rows.contains(&y);
                    let bits = if inside { ALL } else { COLOR };
                    if new & bits != 0 {
                        let hit = Row::One((x / GROUP) as u8);
                        occupied[y] = if occupied[y] == Row::Empty || occupied[y] == hit {
                            hit
                        } else {
                            Row::Many
                        };
                    }
                    if new & if inside { COVER } else { COLOR } != 0 {
                        seen[y / BAND].add(y, x..x + 1, |_| true);
                    }
                    if (new ^ old) & bits != 0 {
                        wrote[y / BAND].add(y, x..x + 1, |_| true);
                    }
                }
            }
            let (change, after) = scan(&page, &shown, &movie, clear.as_ref());
            assert_eq!(change, (areas(&seen), areas(&wrote)), "frame {n}");
            assert_eq!(after.rows[..LINES], occupied, "frame {n}");
            for rect in change.1 {
                let [x, top, w, h] = rect.map(|v| v as usize);
                for y in top..top + h {
                    let row = y * PITCH + x * 4..y * PITCH + (x + w) * 4;
                    shown[row.clone()].copy_from_slice(&page[row]);
                }
            }
            clear = Some(after);
        }
    }

    #[test]
    fn blank_rows_skip_the_retained_pixels_only_for_the_same_fit() {
        let (mut page, mut movie) = upright();
        // Both edges run through a group. The black pixels outside
        // the movie cover nothing there, even when fully opaque.
        movie.columns = 659..1261;
        fill(&mut page, [656, 0, 3, 1080], [0, 0, 0, 255]);
        fill(&mut page, [1261, 0, 3, 1080], [0, 0, 0, 255]);
        fill(&mut page, [120, 96, 660, 56], [3, 15, 4, 130]);
        fill(&mut page, [64, 976, 1792, 8], [45, 47, 180, 230]);
        let (_, clear) = scan(&page, &page, &movie, None);
        assert_eq!(
            clear.rows.iter().filter(|&&row| row != Row::Empty).count(),
            64
        );
        let mut next = page.clone();
        // Test two partial groups, a nonzero color without alpha,
        // coverage on its own, and a clearing of the old title.
        for x in [0, 658, 659, 1260, 1261, W - 1] {
            fill(&mut next, [x, x / 2, 1, 1], [8, 7, 1, 0]);
            fill(&mut next, [x, x / 2 + 1, 1, 1], [0, 0, 0, 255]);
        }
        fill(&mut next, [120, 96, 660, 56], [0; 4]);
        let (changes, after) = scan(&next, &page, &movie, Some(&clear));
        assert_eq!(changes, regions(&next, &page, &movie));
        assert_eq!(after.rows[96], Row::Empty);
        assert_ne!(after.rows[0], Row::Empty);
        assert_eq!(
            scan(&page, &next, &movie, Some(&after)).0,
            regions(&page, &next, &movie)
        );
        // The old opaque sides now matter, including on rows
        // previously marked empty. Compare against the actual page.
        let wider = vec![0; page.len()];
        let refit = scan(&wider, &page, &full(), Some(&clear)).0;
        assert_eq!(refit, regions(&wider, &page, &full()));
        assert_eq!(refit.1[0], [0, 0, 1920, 1080]);
    }

    #[test]
    fn a_single_column_can_move_fade_and_clear_across_a_refit() {
        let (mut page, mut movie) = upright();
        page.truncate(3 * BAND * PITCH);
        let mut shown = vec![0; page.len()];
        let mut before = None;
        for (x, alpha) in [
            (1263, 255),
            (1263, 7),
            (1263, 0),
            (656, 39),
            (664, 222),
            (657, 99),
            (661, 144),
            (1301, 17),
            (640, 111),
        ] {
            if x == 657 {
                movie.columns = 659..1261;
            }
            if x == 640 {
                movie = full();
            }
            // Black margins can share a group with the movie.
            for row in page.as_chunks_mut::<PITCH>().0 {
                row.as_chunks_mut::<4>().0.fill([0, 0, 0, 255]);
                row[movie.columns.start * 4..movie.columns.end * 4].fill(0);
            }
            fill(&mut page, [x, 0, 1, 3 * BAND], [0, 0, 0, alpha]);
            if x != 1263 {
                fill(&mut page, [x, BAND, 1, 1], [1, 2, 3, 0]);
                fill(&mut page, [x + 1, BAND + 1, 1, 1], [4, 5, 6, 122]);
                fill(&mut page, [64, 2 * BAND, 1792, BAND], [9, 7, 2, 145]);
            }
            let (change, after) = scan(&page, &shown, &movie, before.as_ref());
            assert_eq!(change, regions(&page, &shown, &movie), "column {x}");
            let one = Row::One((x / GROUP) as u8);
            assert_eq!(
                after.rows[0],
                if alpha != 0 && movie.columns.contains(&x) {
                    one
                } else {
                    Row::Empty
                }
            );
            if x == 1263 {
                let column = [[1263, 0, 1, (3 * BAND) as u32], [0; 4]];
                assert_eq!(change.0, if alpha == 0 { [[0; 4]; 2] } else { column });
                assert_eq!(change.1, column);
            } else {
                assert_eq!(after.rows[BAND], one);
                assert_eq!(after.rows[2 * BAND], Row::Many);
            }
            for [x, top, w, h] in change.1.map(|rect| rect.map(|n| n as usize)) {
                for y in top..top + h {
                    let row = y * PITCH + x * 4..y * PITCH + (x + w) * 4;
                    shown[row.clone()].copy_from_slice(&page[row]);
                }
            }
            before = Some(after);
        }
    }

    #[test]
    fn every_lane_and_bit_matches_the_simple_summary() {
        let mut new = [0; PITCH];
        let mut old = new;
        let mut expected = [[0; 2]; GROUPS];
        let mut got = [[0; 2]; GROUPS];
        let mut seed = 1u32;
        for i in 0..4 * GROUP {
            for group in 0..GROUPS {
                let at = group * 4 * GROUP + i;
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                new[at] = (seed >> 24) as u8;
                old[at] = (seed >> 8) as u8;
            }
            summarize_scalar(&new, &old, &mut expected);
            summarize(&new, &old, &mut got);
            assert_eq!(got, expected);
            summarize_scalar(&new, &[0; PITCH], &mut expected);
            against_empty(&new, &mut got);
            assert_eq!(got, expected);
            new.fill(0);
            old.fill(0);
        }
        summarize(&new, &old, &mut got);
        assert_eq!(got, [[0; 2]; GROUPS]);
    }

    /// The compositor's side: puts the new part of a tile where it belongs.
    fn packed(tile: &Tile) -> [Rect; 3] {
        let mut result = [[0; 4]; 3];
        let count = match tile.args[0] {
            CONTROLS => 1,
            TWO_AREAS => 3,
            _ => panic!("Unexpected page command"),
        };
        assert_eq!(tile.header().len(), 16 * count);
        for (out, bytes) in result.iter_mut().zip(tile.header().as_chunks::<16>().0) {
            *out = std::array::from_fn(|i| u32::from_le_bytes(bytes.as_chunks::<4>().0[i]));
        }
        result
    }

    fn upload(texture: &mut [u8], tile: &Tile, overlay: &File) -> [usize; 4] {
        let mut rows = vec![0; tile.bytes];
        overlay.read_exact_at(&mut rows, 0).unwrap();
        let [first, _, second] = packed(tile);
        let mut left = &rows[..];
        for part in [first, second] {
            let [x, y, w, h] = part.map(|n| n as usize);
            for i in y..y + h {
                let (row, rest) = left.split_at(w * 4);
                texture[i * PITCH + x * 4..][..w * 4].copy_from_slice(row);
                left = rest;
            }
        }
        assert!(left.is_empty());
        first.map(|n| n as usize)
    }

    #[test]
    fn distant_strips_share_one_slot_and_clear_even_after_a_partial_update() -> Result<()> {
        let device = screen()?;
        let mut pages = Pages::start(&device)?;
        let at = Page::new(1)?;
        let mut texture = vec![0; FRAME as usize];
        let mut page = texture.clone();
        let title = [120, 96, 660, 56];
        let bar = [64, 976, 1792, 8];
        let empty = [0; 4];
        let mut next = |page: &[u8], visible: [Rect; 2], updates: [Rect; 2]| -> Result<usize> {
            device.write_all_at(page, at.offset().into())?;
            pages.queue(at, full())?;
            let tile = pages.take()?;
            let split = visible[1] != empty || updates[1] != empty;
            assert_eq!(tile.args[0], if split { TWO_AREAS } else { CONTROLS });
            assert_eq!(&tile.args[1..5], &visible[0]);
            assert_eq!(tile.visible(), visible);
            assert_eq!(packed(&tile), [updates[0], visible[1], updates[1]]);
            upload(&mut texture, &tile, &pages.overlay);
            assert!(texture == page);
            Ok(tile.bytes)
        };
        let paint = |page: &mut [u8], rect: Rect, pixel| {
            fill(page, rect.map(|n| n as usize), pixel);
        };
        let both = [title, bar];
        paint(&mut page, title, [3, 75, 11, 110]);
        paint(&mut page, bar, [50, 15, 211, 255]);
        assert_eq!(next(&page, both, both)?, 205_184);
        let tip = [1479, 976, 3, 8];
        paint(&mut page, tip, [1, 2, 3, 4]);
        assert_eq!(next(&page, both, [tip, empty])?, 96);
        assert_eq!(next(&page, both, [empty; 2])?, 0);
        paint(&mut page, title, [0; 4]);
        assert_eq!(next(&page, [bar, empty], [title, empty])?, 147_840);
        paint(&mut page, title, [5, 7, 9, 90]);
        next(&page, both, [title, empty])?;
        page.fill(0);
        assert_eq!(next(&page, [empty; 2], both)?, 205_184);
        assert_eq!(next(&page, [empty; 2], [empty; 2])?, 0);
        Ok(())
    }

    #[test]
    fn split_only_when_the_saved_gap_pays_for_a_second_operation() {
        // At 1,024 pixels per row the threshold is 256 empty rows.
        let mut bands = [Bounds::EMPTY; BANDS];
        bands[0].add(0, 0..1024, |_| true);
        bands[256 / BAND].add(256, 0..1024, |_| true);
        assert_eq!(areas(&bands), [[0, 0, 1024, 257], [0; 4]]);
        bands[256 / BAND] = Bounds::EMPTY;
        bands[257 / BAND].add(257, 0..1024, |_| true);
        assert_eq!(areas(&bands), [[0, 0, 1024, 1], [0, 257, 1024, 1]]);
        // With three strips, separate out the largest gap.
        bands[1031 / BAND].add(1031, 0..1024, |_| true);
        assert_eq!(areas(&bands), [[0, 0, 1024, 258], [0, 1031, 1024, 1]]);
    }

    #[test]
    fn only_what_is_new_goes_to_the_compositor_and_its_texture_follows_the_page() -> Result<()> {
        let device = screen()?;
        let mut pages = Pages::start(&device)?;
        let at = Page::new(1)?;
        let mut texture = vec![0; FRAME as usize];
        let (mut page, _) = upright();
        let place = || upright().1;
        let mut next = |page: &[u8], movie: Place| -> Result<([u32; 4], [usize; 4])> {
            device.write_all_at(page, at.offset().into())?;
            let bits: Vec<_> = (0..HEIGHT as usize).map(|y| movie.parts(y, ALL)).collect();
            pages.queue(at, movie)?;
            let tile = pages.take()?;
            let part = upload(&mut texture, &tile, &pages.overlay);
            // Whatever one could see is right.
            for (y, parts) in bits.into_iter().enumerate() {
                let row = y * PITCH..(y + 1) * PITCH;
                let (new, old) = (&page[row.clone()], &texture[row]);
                let (new, old) = (new.as_chunks::<4>().0, old.as_chunks::<4>().0);
                for (part, bits) in parts {
                    assert!(new[part.clone()].iter().zip(&old[part]).all(|(&a, &b)| {
                        (u32::from_le_bytes(a) ^ u32::from_le_bytes(b)) & bits == 0
                    }));
                }
            }
            Ok((std::array::from_fn(|i| tile.args[i + 1]), part))
        };
        assert_eq!(next(&page, place())?, ([0; 4], [0; 4]));
        // A shade in front of the movie, a title and a bar.
        fill(&mut page, [656, 600, 608, 480], [0, 0, 0, 99]);
        fill(&mut page, [100, 900, 400, 50], [200, 200, 200, 255]);
        fill(&mut page, [100, 1000, 20, 8], [9, 80, 250, 255]);
        assert_eq!(
            next(&page, place())?,
            ([100, 600, 1164, 480], [100, 600, 1164, 480])
        );
        // The bar grows.
        fill(&mut page, [120, 1000, 3, 8], [9, 80, 250, 255]);
        assert_eq!(
            next(&page, place())?,
            ([100, 600, 1164, 480], [120, 1000, 3, 8])
        );
        assert_eq!(next(&page, place())?, ([100, 600, 1164, 480], [0; 4]));
        // The controls go. The texture has to forget them, though one sees nothing of the page.
        let (page, _) = upright();
        assert_eq!(next(&page, place())?, ([0; 4], [100, 600, 1164, 480]));
        // The next movie fills the screen, and the page still has its old hole.
        assert_eq!(next(&page, full())?.0, [0, 0, WIDTH, HEIGHT]);
        let page = vec![0; FRAME as usize];
        assert_eq!(next(&page, full())?.0, [0; 4]);
        assert_eq!(next(&page, place())?, ([0; 4], [0; 4]));
        Ok(())
    }

    #[test]
    fn exactly_one_request_until_collected_then_reuse_for_an_empty_page() -> Result<()> {
        let device = screen()?;
        let mut pages = Pages::start(&device)?;
        let browser = Page::new(2)?;
        let clear = Page::new(0)?;
        device.write_all_at(&[1, 2, 3, 4], u64::from(browser.offset() + FRAME - 4))?;
        assert!(!lumo_line::wait(&[pages.control().as_fd()], Duration::ZERO)?[0]);
        assert!(matches!(pages.take(), Err(e) if e.kind() == ErrorKind::InvalidInput));
        let start = Instant::now();
        pages.queue(browser, full())?;
        assert!(lumo_line::wait(&[pages.control().as_fd()], LIMIT)?[0]);
        assert_eq!(
            pages.queue(clear, full()).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        let tile = pages.take()?;
        assert!(tile.read + tile.scan <= start.elapsed());
        assert_eq!(tile.args, [32, WIDTH - 1, HEIGHT - 1, 1, 1, 0, 0]);
        let mut pixel = [0; 4];
        pages.overlay.read_exact_at(&mut pixel, 0)?;
        assert_eq!(pixel, [1, 2, 3, 4]);
        assert_eq!(tile.bytes, 4);
        assert!(!lumo_line::wait(&[pages.control().as_fd()], Duration::ZERO)?[0]);
        assert_eq!(
            pages.queue(clear, full()).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        drop(tile);
        pages.queue(clear, full())?;
        let tile = pages.take()?;
        assert_eq!(tile.args, [32, 0, 0, 0, 0, 0, 0]);
        pages.overlay.read_exact_at(&mut pixel, 0)?;
        assert_eq!(tile.bytes, 4);
        assert_eq!(pixel, [0; 4]);
        Ok(())
    }

    #[test]
    fn a_short_page_wakes_the_screen_and_never_publishes_a_partial_tile() -> Result<()> {
        let device = screen()?;
        let page = Page::new(2)?;
        device.set_len(u64::from(page.offset() + 4))?;
        let mut pages = Pages::start(&device)?;
        pages.queue(page, full())?;
        assert!(lumo_line::wait(&[pages.control().as_fd()], LIMIT)?[0]);
        assert!(matches!(pages.take(), Err(e) if e.kind() == ErrorKind::UnexpectedEof));
        pages.refit(full())?;
        assert!(matches!(pages.take(), Err(e) if e.kind() == ErrorKind::InvalidInput));
        device.set_len(u64::from(page.offset() + FRAME))?;
        device.write_all_at(&[1, 2, 3, 4], page.offset().into())?;
        pages.queue(page, full())?;
        let tile = pages.take()?;
        assert_eq!(tile.bytes, 4);
        let mut pixel = [0; 4];
        pages.overlay.read_exact_at(&mut pixel, 0)?;
        assert_eq!(pixel, [1, 2, 3, 4]);
        Ok(())
    }

    #[test]
    fn an_upload_outlives_the_worker_without_reusing_or_resizing_the_slot() -> Result<()> {
        let device = screen()?;
        let mut pages = Pages::start(&device)?;
        let page = Page::new(0)?;
        device.write_all_at(&[1, 2, 3, 4], u64::from(page.offset()))?;
        pages.queue(page, full())?;
        let previous = pages.take()?;
        device.write_all_at(&[0; 4], u64::from(page.offset()))?;
        assert_eq!(
            pages.queue(page, full()).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        let file = pages.overlay.try_clone()?;
        assert!(file.write_all_at(&[0], 0).is_err());
        assert!(file.set_len(0).is_err());
        drop(pages);
        let mut pixel = [0; 4];
        file.read_exact_at(&mut pixel, 0)?;
        assert_eq!(pixel, [1, 2, 3, 4]);
        assert_eq!(previous.bytes, 4);
        Ok(())
    }
}
