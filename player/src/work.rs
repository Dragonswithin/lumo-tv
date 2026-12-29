// SPDX-License-Identifier: GPL-2.0-or-later
//! A single worker and its pending work. Producers can replace obsolete
//! jobs before waking the worker. Only moving jobs happens under the lock.
use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex, mpsc};

type Pending<T> = Arc<Mutex<VecDeque<T>>>;

pub(crate) struct Sender<T> {
    pending: Pending<T>,
    wake: mpsc::SyncSender<()>,
}

pub(crate) struct Receiver<T> {
    pending: Pending<T>,
    wake: mpsc::Receiver<()>,
}

pub(crate) fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let pending = Pending::default();
    let (bell, wake) = mpsc::sync_channel(1);
    (
        Sender {
            pending: Arc::clone(&pending),
            wake: bell,
        },
        Receiver { pending, wake },
    )
}

impl<T> Sender<T> {
    /// Each caller bounds the pending list according to its work.
    pub(crate) fn change<R>(
        &self,
        edit: impl FnOnce(&mut VecDeque<T>) -> io::Result<R>,
    ) -> io::Result<R> {
        let result = {
            let mut items = self.pending.lock().map_err(|_| io::ErrorKind::BrokenPipe)?;
            edit(&mut items)?
        };
        match self.wake.try_send(()) {
            // One wake covers all the work that has arrived so far.
            Ok(()) | Err(mpsc::TrySendError::Full(())) => Ok(result),
            Err(mpsc::TrySendError::Disconnected(())) => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }
}

impl<T> Receiver<T> {
    pub(crate) fn recv(&self) -> Option<T> {
        loop {
            if let Some(job) = self.pending.lock().ok()?.pop_front() {
                return Some(job);
            }
            self.wake.recv().ok()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_waiting_work_needs_only_one_wake() {
        let (worker, inbox) = channel();
        for n in 0..1000 {
            worker
                .change(|jobs| {
                    jobs.clear();
                    jobs.extend([n, n + 1]);
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(inbox.recv(), Some(999));
        assert_eq!(inbox.recv(), Some(1000));
        drop(worker);
        assert_eq!(inbox.recv(), None);
    }

    #[test]
    fn a_dead_worker_is_not_merely_busy() {
        let (worker, inbox) = channel::<()>();
        drop(inbox);
        assert_eq!(
            worker.change(|_| Ok(())).unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
    }
}
