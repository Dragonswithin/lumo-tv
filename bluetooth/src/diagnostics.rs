// SPDX-License-Identifier: GPL-2.0-or-later
//! One process per run. Keep the first failure and the last command's
//! local opcode and controller status, never packet content or peer data.
use lumo_line::radio::end::{Reason, SIZE, source};
use std::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, Ordering::Relaxed};

static REASON: AtomicU8 = AtomicU8::new(0);
static COMMAND: AtomicU32 = AtomicU32::new(0);
static RETRIES: AtomicU8 = AtomicU8::new(0);
static EMPTY: AtomicU16 = AtomicU16::new(0);
static PARTIAL: AtomicU16 = AtomicU16::new(0);
static SKIPPED: AtomicU16 = AtomicU16::new(0);

pub fn failed(at: Reason) {
    let _ = REASON.compare_exchange(0, at as u8, Relaxed, Relaxed);
}

fn count(n: &AtomicU16) {
    let _ = n.try_update(Relaxed, Relaxed, |x| x.checked_add(1));
}

pub fn empty() {
    count(&EMPTY);
}
pub fn partial() {
    count(&PARTIAL);
}
pub(crate) fn skipped() {
    count(&SKIPPED);
}
pub(crate) fn retry() {
    let _ = RETRIES.try_update(Relaxed, Relaxed, |x| x.checked_add(1));
}
pub(crate) fn command(op: u16, direction: u8) {
    COMMAND.store(u32::from(op) | (u32::from(direction) << 16), Relaxed);
}
pub(crate) fn answered(op: u16, status: u8) {
    if COMMAND.load(Relaxed) as u16 == op {
        COMMAND.fetch_or(1 << 20 | (u32::from(status) << 24), Relaxed);
    }
}

/// A panic may be inside the allocator or a stream lock. Only a single
/// fixed-size write to the private pipe is safe here.
pub fn finish(success: bool, panic: Option<&std::panic::PanicHookInfo<'_>>) {
    let mut raw = [0; SIZE];
    if let Some(panic) = panic {
        raw[0] = Reason::Panic as u8;
        if let Some(location) = panic.location() {
            raw[1] = source(location.file());
            raw[2..6].copy_from_slice(&location.line().to_le_bytes());
        }
    } else if !success {
        failed(Reason::Start);
        raw[0] = REASON.load(Relaxed);
    }
    let command = COMMAND.load(Relaxed);
    raw[6..8].copy_from_slice(&(command as u16).to_le_bytes());
    raw[8] = (command >> 16) as u8 & 3;
    raw[9] = (command >> 20) as u8 & 1;
    raw[10] = (command >> 24) as u8;
    raw[11] = RETRIES.load(Relaxed);
    for (out, counter) in raw[12..]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip([&EMPTY, &PARTIAL, &SKIPPED])
    {
        out.copy_from_slice(&counter.load(Relaxed).to_le_bytes());
    }
    // SAFETY: the record lives for the duration of write. No retry or
    // secondary output if the parent has already closed its read end.
    unsafe {
        libc::write(2, raw.as_ptr().cast(), raw.len());
    }
}
