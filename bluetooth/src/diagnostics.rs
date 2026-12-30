// SPDX-License-Identifier: GPL-2.0-or-later
//! One process per run. Keep the first failure and the last command's
//! local opcode and controller status, never packet content or peer data.
use bt_hci::event::{Event, le::LeEvent};
use bt_hci::param::{ConnHandle, Status};
use lumo_line::radio::end::{HEADER, LINKS, PREFIX, Reason, SIZE, source};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

mod connection;
pub(crate) use connection::TRACKER;
mod mismatch;
pub use mismatch::event_mismatch;

static REASON: AtomicU8 = AtomicU8::new(0);
static COMMAND: AtomicU32 = AtomicU32::new(0);
static RETRIES: AtomicU32 = AtomicU32::new(0);
static INTERLEAVED: AtomicU32 = AtomicU32::new(0);
static STRAYS: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
static ENDPOINTS: [Endpoint; 2] = [const { Endpoint::new() }; 2];
static SHAPES: [AtomicU32; 6] = [const { AtomicU32::new(0) }; 6];

struct Endpoint {
    received: AtomicU32,
    empty: AtomicU32,
    partial: AtomicU32,
    skipped: AtomicU32,
    wrong_length: AtomicU32,
    idle: AtomicU32,
}

impl Endpoint {
    const fn new() -> Self {
        Self {
            received: AtomicU32::new(0),
            empty: AtomicU32::new(0),
            partial: AtomicU32::new(0),
            skipped: AtomicU32::new(0),
            wrong_length: AtomicU32::new(0),
            idle: AtomicU32::new(0),
        }
    }

    fn counts(&self) -> [&AtomicU32; 4] {
        [&self.received, &self.empty, &self.partial, &self.skipped]
    }
}

fn endpoint(events: bool) -> &'static Endpoint {
    &ENDPOINTS[usize::from(!events)]
}

pub fn failed(at: Reason) {
    let _ = REASON.compare_exchange(0, at as u8, Relaxed, Relaxed);
}

fn count(n: &AtomicU32) {
    let _ = n.try_update(Relaxed, Relaxed, |x| x.checked_add(1));
}

pub fn received(events: bool) {
    count(&endpoint(events).received);
}
pub fn empty(events: bool) {
    count(&endpoint(events).empty);
}
pub fn partial(events: bool) {
    count(&endpoint(events).partial);
}
pub fn interleaved() {
    count(&INTERLEAVED);
}
pub fn stray(after_full: bool) {
    count(&STRAYS[usize::from(!after_full)]);
}
pub fn wrong_length(events: bool) {
    count(&endpoint(events).wrong_length);
}
/// Split only unexpected interrupt continuations. Full interleaved events
/// have already been excluded. The gap measures receipt by the reader.
pub fn event_length(expected: usize, got: usize, gap: Duration) {
    count(&SHAPES[shape(expected, got, gap)]);
}
fn shape(expected: usize, got: usize, gap: Duration) -> usize {
    let pair = match (expected, got) {
        (16, 1..=15) => 0,
        (1..=15, 16) => 2,
        _ => 4, // Two unequal short lengths on the 16-byte endpoint.
    };
    pair + usize::from(gap >= Duration::from_millis(2))
}
/// The endpoint went idle with an unfinished record, including an early fragment.
pub fn idle(events: bool) {
    count(&endpoint(events).idle);
}
pub(crate) fn skipped(events: bool) {
    count(&endpoint(events).skipped);
}
pub(crate) fn retry() {
    count(&RETRIES);
}
pub(crate) fn command(op: u16, direction: u8) {
    COMMAND.store(u32::from(op) | (u32::from(direction) << 16), Relaxed);
}
pub(crate) fn answered(op: u16, status: u8) {
    if COMMAND.load(Relaxed) as u16 == op {
        COMMAND.fetch_or(1 << 20 | (u32::from(status) << 24), Relaxed);
    }
}

// The controller can reuse handles. Keep separate records in connection
// order, never putting a handle (or any peer field) in the exit record.
#[derive(Clone, Copy)]
struct Link {
    handle: ConnHandle,
    since: Instant,
    timing: [u16; 3],
    ended: Option<(u8, Instant)>,
}

#[derive(Default)]
struct History([Option<Link>; LINKS]);

static HISTORY: Mutex<History> = Mutex::new(History([None; LINKS]));

impl History {
    fn start(&mut self, handle: ConnHandle, timing: [u16; 3], since: Instant) {
        // Keep every active link when the history fills. Only recycle the
        // oldest closed entry, even if one link keeps reconnecting.
        let slot = self.0.iter().position(Option::is_none).or_else(|| {
            self.0
                .iter()
                .position(|l| l.is_some_and(|v| v.ended.is_some()))
        });
        if let Some(i) = slot {
            self.0[i..].rotate_left(1);
            self.0[LINKS - 1] = Some(Link {
                handle,
                since,
                timing,
                ended: None,
            });
        }
    }

    fn active(&mut self, handle: ConnHandle) -> Option<&mut Link> {
        self.0
            .iter_mut()
            .flatten()
            .find(|l| l.ended.is_none() && l.handle == handle)
    }

    fn write(&self, raw: &mut [u8; SIZE], now: Instant) {
        for (out, link) in raw[HEADER..PREFIX]
            .as_chunks_mut::<12>()
            .0
            .iter_mut()
            .zip(self.0.iter().flatten())
        {
            for (dst, field) in out[..6].as_chunks_mut::<2>().0.iter_mut().zip(link.timing) {
                *dst = field.to_le_bytes();
            }
            let stop = if let Some((reason, end)) = link.ended {
                out[6] = reason;
                out[7] = 2;
                end
            } else {
                out[7] = 1;
                now
            };
            let secs = stop.saturating_duration_since(link.since).as_secs();
            out[8..].copy_from_slice(&(secs.min(u32::MAX.into()) as u32).to_le_bytes());
        }
    }
}

pub(crate) fn observe(event: &Event<'_>) {
    if matches!(
        event,
        Event::Le(
            LeEvent::LeConnectionComplete(_)
                | LeEvent::LeEnhancedConnectionComplete(_)
                | LeEvent::LeConnectionUpdateComplete(_)
        ) | Event::DisconnectionComplete(_)
    ) && let Ok(mut history) = HISTORY.try_lock()
    {
        history.record(event, Instant::now());
    }
}

impl History {
    fn record(&mut self, event: &Event<'_>, now: Instant) {
        let (handle, interval, latency, timeout, update) = match event {
            Event::Le(LeEvent::LeConnectionComplete(e)) if e.status == Status::SUCCESS => (
                e.handle,
                e.conn_interval,
                e.peripheral_latency,
                e.supervision_timeout,
                false,
            ),
            Event::Le(LeEvent::LeEnhancedConnectionComplete(e)) if e.status == Status::SUCCESS => (
                e.handle,
                e.conn_interval,
                e.peripheral_latency,
                e.supervision_timeout,
                false,
            ),
            Event::Le(LeEvent::LeConnectionUpdateComplete(e)) if e.status == Status::SUCCESS => (
                e.handle,
                e.conn_interval,
                e.peripheral_latency,
                e.supervision_timeout,
                true,
            ),
            Event::DisconnectionComplete(e) if e.status == Status::SUCCESS => {
                if let Some(link) = self.active(e.handle) {
                    link.ended = Some((e.reason.into_inner(), now));
                }
                return;
            }
            _ => return,
        };
        let timing = [interval.as_u16(), latency, timeout.as_u16()];
        if update {
            if let Some(link) = self.active(handle) {
                link.timing = timing;
            }
        } else if self.active(handle).is_none() {
            self.start(handle, timing, now);
        }
    }
}

fn totals(
    raw: &mut [u8; SIZE],
    retries: &AtomicU32,
    endpoints: &[Endpoint; 2],
    interleaved: &AtomicU32,
    shapes: &[AtomicU32; 6],
) {
    // Keep the original counters through ACL skipped at their old offsets.
    // Only the event endpoint can carry an interleaved short event.
    let counts = std::iter::once(retries)
        .chain(endpoints.iter().flat_map(Endpoint::counts))
        .chain(std::iter::once(interleaved))
        .chain(endpoints.iter().flat_map(|e| [&e.wrong_length, &e.idle]))
        .chain(shapes);
    for (out, counter) in raw[12..HEADER]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(counts)
    {
        *out = counter.load(Relaxed).to_le_bytes();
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
    raw[11] = 16;
    totals(&mut raw, &RETRIES, &ENDPOINTS, &INTERLEAVED, &SHAPES);
    mismatch::write(&mut raw);
    TRACKER.write(&mut raw);
    lumo_line::radio::end::write_strays(&mut raw, STRAYS[0].load(Relaxed), STRAYS[1].load(Relaxed));
    // Never wait, including for a panic inside the event observer itself.
    if let Ok(history) = HISTORY.try_lock() {
        history.write(&mut raw, Instant::now());
    }
    // SAFETY: the record lives for the duration of write. No retry or
    // secondary output if the parent has already closed its read end.
    unsafe {
        libc::write(2, raw.as_ptr().cast(), raw.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bt_hci::FromHciBytes;
    use lumo_line::radio::end::{LENGTHS, Report};

    #[test]
    fn totals_do_not_mix_endpoints_or_wrap() {
        let retry = AtomicU32::new(255);
        count(&retry);
        let endpoints = [Endpoint::new(), Endpoint::new()];
        for (i, n) in endpoints.iter().flat_map(Endpoint::counts).enumerate() {
            n.store(65536 + i as u32, Relaxed);
        }
        endpoints[1].skipped.store(u32::MAX, Relaxed);
        count(&endpoints[1].skipped);
        let mut raw = [0; SIZE];
        totals(
            &mut raw,
            &retry,
            &endpoints,
            &AtomicU32::new(0),
            &Default::default(),
        );
        assert_eq!(
            Report(raw).to_string(),
            concat!(
                "done retries 256 events received 65536 empty 65537 partial 65538 skipped 65539",
                " ACL received 65540 empty 65541 partial 65542 skipped 4294967295",
                " events interleaved 0 wrong length 0 idle 0 ACL wrong length 0 idle 0"
            )
        );
        assert!(std::ptr::eq(endpoint(true), &ENDPOINTS[0]));
        assert!(std::ptr::eq(endpoint(false), &ENDPOINTS[1]));
    }

    #[test]
    fn queued_reader_counts_are_independent_and_saturate() {
        let endpoints = [Endpoint::new(), Endpoint::new()];
        let interleaved = AtomicU32::new(0);
        let counters = [
            &interleaved,
            &endpoints[0].wrong_length,
            &endpoints[0].idle,
            &endpoints[1].wrong_length,
            &endpoints[1].idle,
        ];
        for (i, counter) in counters.iter().enumerate() {
            counter.store(70000 + i as u32, Relaxed);
            count(counter);
        }
        let mut raw = [0; SIZE];
        let retry = AtomicU32::new(0);
        let shapes = Default::default();
        totals(&mut raw, &retry, &endpoints, &interleaved, &shapes);
        assert_eq!(raw[..48], [0; 48]);
        assert!(Report(raw).to_string().ends_with(
            " events interleaved 70001 wrong length 70002 idle 70003 ACL wrong length 70004 idle 70005"
        ));
        for counter in counters {
            counter.store(u32::MAX, Relaxed);
            count(counter);
        }
        totals(&mut raw, &retry, &endpoints, &interleaved, &shapes);
        assert_eq!(raw[48..LENGTHS], [255; 20]);
        assert_eq!(raw[LENGTHS..HEADER], [0; 24]);
        assert_eq!(raw[HEADER..PREFIX], [0; LINKS * 12]);
    }

    #[test]
    fn event_length_pairs_split_at_two_milliseconds_of_reader_time() {
        let counters: [AtomicU32; 6] = Default::default();
        for (pair, (expected, got)) in [(16, 15), (1, 16), (7, 5)].into_iter().enumerate() {
            for (slow, us) in [1999, 2000].into_iter().enumerate() {
                let index = shape(expected, got, Duration::from_micros(us));
                assert_eq!(index, pair * 2 + slow);
                for _ in 0..=index {
                    count(&counters[index]);
                }
            }
        }
        assert_eq!(shape(13, 14, Duration::ZERO), 4);
        let mut raw = [0; SIZE];
        let endpoints = [Endpoint::new(), Endpoint::new()];
        let zero = AtomicU32::new(0);
        totals(&mut raw, &zero, &endpoints, &zero, &counters);
        assert_eq!(raw[..LENGTHS], [0; 68]);
        assert_eq!(raw[HEADER..PREFIX], [0; LINKS * 12]);
        assert!(
            Report(raw)
                .to_string()
                .ends_with(" reader <2/2+ms got:need short:16 1/2 16:short 3/4 other 5/6")
        );
    }

    #[test]
    fn last_successful_timing_and_reused_handles_are_separate() {
        let mut history = History::default();
        let start = Instant::now();
        let mut record = |t, bytes: &[u8]| {
            let event = Event::from_hci_bytes_complete(bytes).unwrap();
            history.record(&event, start + Duration::from_secs(t));
        };
        record(
            0,
            &[
                62, 19, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 12, 0, 0, 0, 144, 1, 0,
            ],
        );
        record(
            1,
            &[
                62, 19, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 12, 0, 0, 0, 144, 1, 0,
            ],
        );
        record(2, &[62, 10, 3, 0, 1, 0, 9, 0, 44, 0, 244, 1]);
        record(3, &[62, 10, 3, 1, 1, 0, 20, 0, 10, 0, 244, 1]);
        record(4, &[5, 4, 1, 2, 0, 8]);
        record(7, &[5, 4, 0, 1, 0, 19]);
        let mut enhanced = [0; 33];
        enhanced[..5].copy_from_slice(&[62, 31, 10, 0, 1]);
        enhanced[26..32].copy_from_slice(&[24, 0, 1, 0, 144, 1]);
        record(8, &enhanced);
        let mut raw = [0; SIZE];
        history.write(&mut raw, start + Duration::from_secs(10));
        assert!(Report(raw).to_string().ends_with(concat!(
            "link 1 reason 13 interval 11.25ms latency 44 timeout 5000ms connected 7s",
            " link 2 active interval 15.00ms latency 0 timeout 4000ms connected 9s",
            " link 3 active interval 30.00ms latency 1 timeout 4000ms connected 2s"
        )));
    }

    #[test]
    fn turnover_retains_active_links_and_never_serializes_handles() {
        let now = Instant::now();
        let render = |id| {
            let mut history = History::default();
            history.start(ConnHandle::new(id), [9, 44, 500], now);
            for i in 0..LINKS + 1 {
                let other = ConnHandle::new(id + 1);
                history.start(other, [12, 0, 400], now);
                history.active(other).unwrap().ended = Some((i as u8, now));
            }
            let mut raw = [0; SIZE];
            history.write(&mut raw, now);
            raw
        };
        let raw = render(3);
        assert_eq!(raw, render(400));
        let text = Report(raw).to_string();
        assert_eq!(text.matches(" link ").count(), LINKS);
        assert!(text.contains("link 1 active") && text.contains("link 2 reason 02"));
    }
}
