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

fn overlap(params: &RequestedConnParams) -> Option<RequestedConnParams> {
    // Reject malformed interval fields before narrowing. The remaining
    // Core checks, especially timeout > 2 * (latency + 1) * maximum,
    // must use the range the controller will actually receive.
    if params.min_connection_interval < Duration::from_micros(7_500)
        || params.max_connection_interval > Duration::from_secs(4)
        || params.max_latency > 44
    {
        return None;
    }
    let mut selected = params.clone();
    selected.min_connection_interval = selected.min_connection_interval.max(FAST);
    selected.max_connection_interval = selected
        .max_connection_interval
        .min(Duration::from_millis(50));
    selected.is_valid().then_some(selected)
}

pub async fn answer(stack: &Host<'_>, request: ConnectionParamsRequest) -> bool {
    if let Some(selected) = overlap(request.params()) {
        request.accept(Some(&selected), stack).await.is_ok()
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
            assert_eq!(overlap(&params).as_ref(), Some(&params));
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
        assert_eq!(overlap(&params).as_ref(), Some(&params));
        params.supervision_timeout = Duration::from_millis(4_500);
        assert!(overlap(&params).is_none());
        params.supervision_timeout = Duration::from_secs(5);
        params.max_latency = 45;
        assert!(overlap(&params).is_none());

        // A wider range leaves the same strict limit after intersection.
        params.max_latency = 44;
        params.max_connection_interval = Duration::from_millis(100);
        params.supervision_timeout = Duration::from_millis(4_500);
        assert!(overlap(&params).is_none());
        params.supervision_timeout = Duration::from_millis(4_510);
        assert_eq!(
            overlap(&params).unwrap().max_connection_interval,
            Duration::from_millis(50)
        );
    }

    #[test]
    fn reject_bad_fields_and_disjoint_ranges_before_answering() {
        for (low, high) in [(5, 24), (6, 6), (40, 9), (41, 80), (12, 3201)] {
            let params = RequestedConnParams {
                min_connection_interval: Duration::from_micros(low * 1_250),
                max_connection_interval: Duration::from_micros(high * 1_250),
                ..initial()
            };
            assert!(overlap(&params).is_none());
        }
        for millis in [90, 32_010] {
            let params = RequestedConnParams {
                supervision_timeout: Duration::from_millis(millis),
                ..initial()
            };
            assert!(overlap(&params).is_none());
        }
    }
}
