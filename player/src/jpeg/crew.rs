// SPDX-License-Identifier: GPL-2.0-or-later
//! Threads that share the work on one photo.
//!
//! Many steps of a photo do not depend on each other, such as the rows of its blocks once their
//! numbers are known. `share` lets the caller prepare such pieces in order and gives them to
//! helpers. If those are busy, or the system has no room for them, the caller does the piece itself.
//! So a helper that is missing costs time and nothing else. All of them end before `share` does.
use std::sync::mpsc::{TrySendError, sync_channel};
use std::sync::{Mutex, PoisonError};
use std::thread;

/// Threads beside the one of the caller. The TV has four cores, and the base needs one to draw.
const HELPERS: usize = 2;
/// Pieces that may wait. Each takes memory, and a few are enough to keep the helpers at work.
const WAITING: usize = 4;
/// The base lets Player have 64 MB of addresses in all, and the usual stack would take two of them.
const STACK: usize = 128 << 10;

/// Run `work`, which gives away pieces, and `draw` for each of them, in any order.
pub(super) fn share<T: Send, R>(
    draw: impl Fn(T) + Sync,
    work: impl FnOnce(&mut dyn FnMut(T)) -> R,
) -> R {
    let (queue, pieces) = sync_channel(WAITING);
    let pieces = Mutex::new(pieces);
    // Whoever waits for a piece keeps the others out until there is one or `queue` is gone.
    let wait = || {
        let pieces = pieces.lock().unwrap_or_else(PoisonError::into_inner);
        pieces.recv().ok()
    };
    let (draw, wait) = (&draw, &wait);
    thread::scope(move |scope| {
        for _ in 0..HELPERS {
            let help = move || {
                while let Some(piece) = wait() {
                    draw(piece);
                }
            };
            let helper = thread::Builder::new().stack_size(STACK);
            let _ = helper.spawn_scoped(scope, help);
        }
        let result = work(&mut |piece| match queue.try_send(piece) {
            Ok(()) => {}
            Err(TrySendError::Full(piece) | TrySendError::Disconnected(piece)) => draw(piece),
        });
        drop(queue);
        while let Some(piece) = wait() {
            draw(piece);
        }
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn every_piece_is_drawn_once_before_the_end() {
        let mut picture = vec![0_u8; 1000];
        let count = AtomicUsize::new(0);
        let draw = |(number, piece): (usize, &mut [u8])| {
            piece.iter_mut().for_each(|point| *point += number as u8);
            count.fetch_add(1, Ordering::Relaxed);
        };
        let result = share(draw, |give| {
            picture.chunks_mut(10).enumerate().for_each(give);
            "over"
        });
        assert_eq!((result, count.into_inner()), ("over", 100));
        let is_right = |(at, point): (usize, &u8)| usize::from(*point) == at / 10;
        assert!(picture.iter().enumerate().all(is_right));
    }

    #[test]
    fn work_that_gives_up_leaves_nobody_waiting() {
        let count = AtomicUsize::new(0);
        let draw = |more: usize| {
            count.fetch_add(more, Ordering::Relaxed);
        };
        let result = share(draw, |give| {
            give(1);
            None::<()>
        });
        assert_eq!((result, count.into_inner()), (None, 1));
    }
}
