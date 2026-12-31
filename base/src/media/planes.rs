// SPDX-License-Identifier: GPL-2.0-or-later
//! Take the newest visible frame of a clear turned AVC file from Player.
//! The media owner calls this only after the decoder shows a new frame of
//! this stream and drops it before closing, changing or reusing that decoder.
//! Nothing here sees a protected stream. Processor addresses never leave
//! this module. The renderer gets only ordinary, tightly packed I420.
use super::{call, expect};
use crate::chip::Chip;
use crate::memory::Shared;
use lumo_line::cast::video::Code;
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::ptr::{NonNull, null_mut};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAIN: u32 = 0;
const MODE_WORDS: usize = 23;
const PAGE: u32 = 4096;
// Only the AVC stores of the first controller. Exclude the compressed
// queues, display buffers and every other controller.
const FIRST: u32 = 0x1230_0000;
const END: u32 = 0x1f10_0000;

fn invalid() -> Error {
    ErrorKind::InvalidData.into()
}

/// Verify the current guard too. Its high address is the first byte of
/// the last page. Group 3 is our processor. A second overlapping entry,
/// a different grant or the absence of a readable record rules out a copy.
fn readable(table: &str) -> bool {
    let hex = |word: Option<&str>| u32::from_str_radix(word?.strip_prefix("0x")?, 16).ok();
    let mut seen = false;
    for line in table.lines() {
        let mut words = line.split_ascii_whitespace();
        if words.next() != Some("pman0:") {
            continue;
        }
        let (Some(first), Some(last)) = (hex(words.next()), hex(words.next())) else {
            return false;
        };
        if first > last || !(first | last).is_multiple_of(PAGE) {
            return false;
        }
        if first >= END || last < FIRST {
            continue;
        }
        if seen
            || first != FIRST
            || last != END - PAGE
            || hex(words.next()) != Some(0x0178_033e)
            || words.next() != Some("0x00011101(-rwx)")
            || words.next().is_some()
        {
            return false;
        }
        seen = true;
    }
    seen
}

/// Whether pictures of this size can be copied. It is what the decoder takes, in whole pairs.
pub(super) fn dimensions([w, h]: [u16; 2]) -> bool {
    (16..=1920).contains(&w) && (16..=1088).contains(&h) && (w | h).is_multiple_of(2)
}

fn permitted(player: bool, code: Code, sealed: bool, degrees: u16, size: [u16; 2]) -> bool {
    player && code == Code::H264 && !sealed && matches!(degrees, 90 | 180 | 270) && dimensions(size)
}

/// Both rectangles are before the turn. Use visible, never sampled,
/// for the movie's aspect. Times are cumulative for one stream only.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Stats {
    pub visible: [u16; 2],
    pub sampled: [u16; 2],
    pub held: u64,
    pub late: u64,
    pub get_us: u64,
    pub copy_us: u64,
    pub release_us: u64,
}

pub(super) struct Reader {
    chip: Arc<Chip>,
    mode: Shared,
    device: File,
    stats: Stats,
}

impl Reader {
    pub fn open(
        chip: Arc<Chip>,
        player: bool,
        code: Code,
        sealed: bool,
        degrees: u16,
        size: [u16; 2],
    ) -> Result<Self> {
        if !permitted(player, code, sealed, degrees, size) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let mut table = String::new();
        File::open("/proc/pman/secure")?
            .take(16_385)
            .read_to_string(&mut table)?;
        if table.len() > 16_384 || !readable(&table) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        // This driver maps uncached. The shared pool driver can cache
        // addresses outside its own pool, so never use it for the planes.
        let device = File::options()
            .read(true)
            .custom_flags(libc::O_SYNC | libc::O_NOFOLLOW)
            .open("/dev/hidtvreg")?;
        Ok(Self {
            mode: chip.shared(MODE_WORDS)?,
            chip,
            device,
            stats: Stats {
                visible: size,
                sampled: sampled(size),
                ..Stats::default()
            },
        })
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// None means that the processor has no frame yet. There is no poll
    /// loop and the budget never prevents the matching release.
    pub fn take(&mut self, out: &mut Vec<u8>, budget: Duration) -> Result<Option<[u16; 2]>> {
        let start = Instant::now();
        let mode = call(
            &self.chip,
            "AVCore_GetVideoMode",
            &[MAIN, self.mode.address(), MODE_WORDS as u32 * 4],
        )?;
        match mode.values().first() {
            Some(0) => return Ok(None),
            Some(1) => {}
            _ => return Err(invalid()),
        }
        let layout = Layout::read(self.stats.visible, self.mode.read())?;
        let size = layout.bytes();
        out.try_reserve_exact(size.saturating_sub(out.len()))
            .map_err(|_| ErrorKind::OutOfMemory)?;
        out.resize(size, 0);

        let at = Instant::now();
        let answer = call(&self.chip, "AVCore_VideoGetFrame", &[MAIN])?;
        let get = at.elapsed();
        let taken = held(
            answer.values(),
            &mut self.stats,
            get,
            |y, uv| layout.copy(&self.device, y, uv, out),
            |number| expect(&self.chip, "AVCore_VideoReleaseFrame", &[MAIN, number], 1),
        )?;
        if taken && start.elapsed() > budget {
            self.stats.late += 1;
        }
        Ok(taken.then_some(self.stats.sampled))
    }
}

fn held(
    reply: &[u32],
    stats: &mut Stats,
    get: Duration,
    copy: impl FnOnce(u32, u32) -> Result<()>,
    release: impl FnOnce(u32) -> Result<()>,
) -> Result<bool> {
    let (y, uv, token) = match *reply {
        [0, ..] => return Ok(false),
        [1, y, uv, _, _, token, ..] => (y, uv, token),
        _ => return Err(invalid()),
    };
    stats.held += 1;
    stats.get_us += get.as_micros() as u64;
    let at = Instant::now();
    let copied = copy(y, uv);
    stats.copy_us += at.elapsed().as_micros() as u64;
    // No fallible early return after acquisition. Release once even
    // after an invalid plane, mapping error or failed copy.
    let at = Instant::now();
    let released = release(token);
    stats.release_us += at.elapsed().as_micros() as u64;
    released?;
    copied?;
    Ok(true)
}

fn sampled([w, h]: [u16; 2]) -> [u16; 2] {
    [w, h.div_ceil(4) * 2]
}

struct Layout {
    width: usize,
    rows: usize,
    pitch: usize,
}

impl Layout {
    fn read([w, h]: [u16; 2], mode: [u32; MODE_WORDS]) -> Result<Self> {
        // Words 0 and 1 can describe a nominal format even on a small
        // movie. Word 6 carries both the byte pitch and a sample depth.
        let pitch = (mode[6] >> 6) & 0xffff;
        if !dimensions([w, h])
            || mode[2] != u32::from(w)
            || mode[3] != u32::from(h)
            || (mode[6] >> 22) & 3 != 0
            || !pitch.is_multiple_of(32)
            || !(u32::from(w)..=1920).contains(&pitch)
        {
            return Err(invalid());
        }
        Ok(Self {
            width: w.into(),
            rows: h.into(),
            pitch: pitch as usize,
        })
    }

    fn bytes(&self) -> usize {
        self.width * self.rows.div_ceil(4) * 3
    }

    fn spans(&self, y: u32, uv: u32) -> Result<[Span; 2]> {
        // The chroma row is supplied separately and need not begin
        // at line 1088. Require room for all visible rows in this store.
        let delta = uv.checked_sub(y).ok_or_else(invalid)? as usize;
        if !(self.rows * self.pitch..=1088 * self.pitch).contains(&delta)
            || !delta.is_multiple_of(self.pitch)
        {
            return Err(invalid());
        }
        Ok([
            Span::new(y, self.rows * self.pitch)?,
            Span::new(uv, self.rows / 2 * self.pitch)?,
        ])
    }

    fn copy(&self, device: &File, y: u32, uv: u32, out: &mut [u8]) -> Result<()> {
        let [y, uv] = self.spans(y, uv)?;
        let luma = Mapping::open(device, y)?;
        let chroma = Mapping::open(device, uv)?;
        // SAFETY: both mappings cover all rows at this pitch. The
        // processor holds the frame until both have been unmapped.
        unsafe { self.pack(luma.data(), chroma.data(), out) }
    }

    /// # Safety
    /// Each source must be readable at pitch for all visible rows,
    /// half as many for CbCr. Both begin at a multiple of 32.
    unsafe fn pack(&self, y: *const u8, uv: *const u8, out: &mut [u8]) -> Result<()> {
        if out.len() != self.bytes() {
            return Err(invalid());
        }
        let rows = self.rows.div_ceil(4);
        let (light, colors) = out.split_at_mut(rows * 2 * self.width);
        let (blue, red) = colors.split_at_mut(rows * self.width / 2);
        for (i, to) in light.chunks_exact_mut(self.width).enumerate() {
            // If h/2 is odd, duplicate the last sampled row. Never take
            // padding from the bottom just to make the plane even.
            let row = (2 * i).min(self.rows - 2);
            // SAFETY: row is visible, aligned and covered by the pitch.
            unsafe { line(y.add(row * self.pitch), to, &mut []) };
        }
        for (i, (cb, cr)) in blue
            .chunks_exact_mut(self.width / 2)
            .zip(red.chunks_exact_mut(self.width / 2))
            .enumerate()
        {
            // SAFETY: row 2*i < h/2. The two halves fit into the pitch.
            unsafe { line(uv.add(2 * i * self.pitch), cb, cr) };
        }
        Ok(())
    }
}

/// Page coverage, including a possible offset inside the first page.
#[derive(Clone, Copy)]
struct Span {
    page: u32,
    length: usize,
    offset: usize,
}

impl Span {
    fn new(at: u32, bytes: usize) -> Result<Self> {
        if !at.is_multiple_of(32)
            || !(FIRST..END).contains(&at)
            || bytes == 0
            || bytes > (END - at) as usize
        {
            return Err(invalid());
        }
        let page = at / PAGE * PAGE;
        let offset = (at - page) as usize;
        let length = (offset + bytes).next_multiple_of(PAGE as usize);
        Ok(Self {
            page,
            length,
            offset,
        })
    }
}

struct Mapping {
    start: NonNull<u8>,
    span: Span,
}

impl Mapping {
    fn open(device: &File, span: Span) -> Result<Self> {
        // SAFETY: a fresh read-only mapping with page-aligned offset
        // and whole length validated against the AVC store.
        let start = unsafe {
            libc::mmap(
                null_mut(),
                span.length,
                libc::PROT_READ,
                libc::MAP_SHARED,
                device.as_raw_fd(),
                span.page.into(),
            )
        };
        if start == libc::MAP_FAILED {
            return Err(Error::last_os_error());
        }
        if let Some(start) = NonNull::new(start.cast()) {
            return Ok(Self { start, span });
        }
        // SAFETY: even a mapping at zero would need to be released.
        unsafe { libc::munmap(start, span.length) };
        Err(invalid())
    }

    fn data(&self) -> *const u8 {
        // SAFETY: the first visible byte belongs to the mapping.
        unsafe { self.start.as_ptr().add(self.span.offset) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: the complete mapping, after the last read.
        unsafe { libc::munmap(self.start.as_ptr().cast(), self.span.length) };
    }
}

/// # Safety
/// The source is 32-byte aligned and readable for first.len() plus
/// second.len() bytes. The second plane is empty or matches the first.
unsafe fn line(from: *const u8, first: &mut [u8], second: &mut [u8]) {
    let width = first.len() + second.len();
    let mut i = 0;
    #[cfg(target_arch = "arm")]
    while i + 32 <= width {
        // SAFETY: one aligned, uncached 32-byte load. Ordinary RAM
        // gets either all bytes, or the even and odd bytes separately.
        unsafe {
            let input = from.add(i);
            if second.is_empty() {
                core::arch::asm!(
                    ".fpu neon",
                    "vld1.8 {{d0-d3}}, [{input}:256]",
                    "vst1.8 {{d0-d3}}, [{to}]",
                    input = in(reg) input, to = in(reg) first.as_mut_ptr().add(i),
                    out("d0") _, out("d1") _, out("d2") _, out("d3") _,
                    options(nostack, preserves_flags)
                );
            } else {
                core::arch::asm!(
                    ".fpu neon",
                    "vld1.8 {{d0-d3}}, [{input}:256]",
                    "vuzp.8 q0, q1",
                    "vst1.8 {{d0-d1}}, [{cb}]",
                    "vst1.8 {{d2-d3}}, [{cr}]",
                    input = in(reg) input,
                    cb = in(reg) first.as_mut_ptr().add(i / 2),
                    cr = in(reg) second.as_mut_ptr().add(i / 2),
                    out("d0") _, out("d1") _, out("d2") _, out("d3") _,
                    options(nostack, preserves_flags)
                );
            }
        }
        i += 32;
    }
    // A small even tail, or the whole row on the test host.
    while i < width {
        // SAFETY: exactly one aligned pair, never a padding byte.
        let [a, b] = unsafe { from.add(i).cast::<u16>().read_volatile() }.to_ne_bytes();
        if second.is_empty() {
            first[i] = a;
            first[i + 1] = b;
        } else {
            first[i / 2] = a;
            second[i / 2] = b;
        }
        i += 2;
    }
}

#[cfg(test)]
mod tests;
