// SPDX-License-Identifier: GPL-2.0-or-later
//! HID starts just below one display frame. Fast pointers can ask for a
//! shorter interval, keyboards can leave two frames between radio events.
// Only a device request can increase latency or change the timeout.
use super::Host;
use embassy_time::Duration;
use lumo_line::radio::Kind;
use std::cell::Cell;
use trouble_host::prelude::*;

const FAST: Duration = Duration::from_micros(11_250);
const START: Duration = Duration::from_millis(15);

pub fn initial() -> RequestedConnParams {
    RequestedConnParams {
        min_connection_interval: START,
        max_connection_interval: START,
        max_latency: 0,
        supervision_timeout: Duration::from_secs(4),
        ..Default::default()
    }
}

fn preference(kind: Kind) -> RequestedConnParams {
    let mut params = initial();
    match kind {
        Kind::Mouse | Kind::Controller => params.min_connection_interval = FAST,
        Kind::Keyboard => params.max_connection_interval = Duration::from_millis(30),
        _ => {}
    }
    params
}

fn allowed(params: &RequestedConnParams) -> bool {
    // The pinned host checks the Core limits, including the strict
    // timeout > 2 * maximum interval * (latency + 1) condition.
    params.is_valid()
        && params.min_connection_interval >= FAST
        && params.max_connection_interval <= Duration::from_millis(50)
        && params.max_latency <= 44
}

pub async fn answer(stack: &Host<'_>, request: ConnectionParamsRequest) -> bool {
    if allowed(request.params()) {
        request.accept(None, stack).await.is_ok()
    } else {
        let _ = request.reject(stack).await;
        false
    }
}

#[derive(Default)]
pub struct InputLink {
    peer_chose: Cell<bool>,
}

impl InputLink {
    pub async fn requested(&self, stack: &Host<'_>, request: ConnectionParamsRequest) {
        if answer(stack, request).await {
            self.peer_chose.set(true);
        }
    }

    // Once, after identification. Do not overwrite a peripheral's
    // choice made during pairing or discovery, or retry while idle.
    pub async fn adapt(
        &self,
        stack: &Host<'_>,
        link: &Connection<'_, DefaultPacketPool>,
        kind: Kind,
    ) {
        if !self.peer_chose.get() {
            let _ = link
                .update_connection_params(stack, &preference(kind))
                .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_frame_at_connect_then_adjust_to_the_input() {
        for (params, lo, hi) in [
            (initial(), 12, 12),
            (preference(Kind::Controller), 9, 12),
            (preference(Kind::Mouse), 9, 12),
            (preference(Kind::Keyboard), 12, 24),
        ] {
            assert!(allowed(&params));
            assert_eq!(params.min_connection_interval.as_micros(), lo * 1_250);
            assert_eq!(params.max_connection_interval.as_micros(), hi * 1_250);
            assert_eq!(params.max_latency, 0);
            assert_eq!(params.supervision_timeout.as_millis(), 4_000);
        }
    }

    #[test]
    fn allow_sleep_but_only_inside_the_timeout() {
        let mut params = RequestedConnParams {
            min_connection_interval: FAST,
            max_connection_interval: Duration::from_millis(50),
            max_latency: 44,
            supervision_timeout: Duration::from_millis(4_510),
            ..Default::default()
        };
        assert!(allowed(&params));
        params.supervision_timeout = Duration::from_millis(4_500);
        assert!(!allowed(&params));
        params.supervision_timeout = Duration::from_secs(5);
        params.max_latency = 45;
        assert!(!allowed(&params));
        params.max_latency = 0;
        params.max_connection_interval = Duration::from_micros(51_250);
        assert!(!allowed(&params));
        params.max_connection_interval = START;
        params.min_connection_interval = Duration::from_micros(7_500);
        assert!(params.is_valid());
        assert!(!allowed(&params));
    }
}
