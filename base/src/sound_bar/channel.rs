// SPDX-License-Identifier: GPL-2.0-or-later
//! The end of the return channel that belongs to the TV.
//!
//! The thread that talks to the chips opens and closes it, and says so when it is done,
//! which can take half a second. Until then it gets no other order. So what it says always
//! belongs to the last order, and an old "open" is never taken for a new one.
//!
//! The chips can refuse. A channel that they do not open is closed, and one that they do not
//! close counts as closed too: nobody listens to it any more.
use super::Order;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Channel {
    open: bool,
    /// The order that is out: to open it or to close it.
    ordered: Option<bool>,
}

impl Channel {
    /// What has to be done so that it is `open` or closed. `None` if it is, or if the last
    /// order is not done yet. Ask again after that.
    pub fn order(&mut self, open: bool) -> Option<Order> {
        if !self.is(!open) {
            return None;
        }
        self.ordered = Some(open);
        Some(Order::Channel(open))
    }

    /// The last order is done, and the channel is `open` now or not. Returns whether the
    /// chips have refused to open it.
    pub fn done(&mut self, open: bool) -> bool {
        self.open = open;
        self.ordered.take() == Some(true) && !open
    }

    /// Whether it is open or closed for sure.
    pub fn is(self, open: bool) -> bool {
        self.ordered.is_none() && self.open == open
    }
}
