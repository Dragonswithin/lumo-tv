// SPDX-License-Identifier: GPL-2.0-or-later
// Included only in the host's regular-file driver test. All the upper
// painting and its measurements run on the screen thread.
pub(crate) mod notice_meter {
    use std::cell::Cell;

    thread_local! {
        static WORK: Cell<[usize; 5]> = const { Cell::new([0; 5]) };
    }

    // Composed rows, compared pixels, literal pixels, writes, bytes.
    pub fn add(delta: [usize; 5]) {
        let mut total = WORK.get();
        for (n, step) in total.iter_mut().zip(delta) {
            *n += step;
        }
        WORK.set(total);
    }

    pub fn take() -> [usize; 5] {
        WORK.replace([0; 5])
    }
}
