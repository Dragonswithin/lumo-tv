// SPDX-License-Identifier: GPL-2.0-or-later
//! Connect only to a chosen advertiser or a saved identity. Every new
//! connection negotiates encryption and discovers its own report handles.
//! A report that can't be used is left out. Why a device is unsupported
//! goes to `attempt::Trial` as `Update::Why`.
use super::{Controller, Host, clean::Shared, descriptor::Descriptor, parameters};
use crate::diagnostics::TRACKER;
use embassy_futures::select::{Either, select};
use embassy_time::{Duration, Instant, Timer, with_deadline, with_timeout};
use lumo_line::{
    hid::Input,
    radio::{Kind, Step},
};
use std::cell::RefCell;
use std::future::poll_fn;
use std::task::Poll;
use trouble_host::__export::embassy_sync::blocking_mutex::raw::NoopRawMutex;
use trouble_host::prelude::*;

type Client<'a> = GattClient<'a, Controller, DefaultPacketPool, 12>;
type ConnectionRef<'a> = Connection<'a, DefaultPacketPool>;
type Peer<'a, 's> = GattConnection<'a, 's, DefaultPacketPool>;
type Event<'a, 's> = GattConnectionEvent<'a, 's, DefaultPacketPool>;
type Result<T> = std::result::Result<T, End>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum End {
    Gone,
    LostKey,
    Legacy,
    Unsupported,
}
pub enum Update {
    Display(u32),
    Ready(Option<BondInformation>, Kind, Option<u8>),
    Battery(u8),
    Event(Input),
    MouseReport(Instant),
    /// For `attempt::Trial`: where a visit is, the controller's code for its
    /// end and a pairing that was turned down.
    Step(Step),
    Hci(u8),
    Refused(u8),
    /// What made the device unsupported.
    Why(String),
}
pub type Mail = RefCell<Vec<(usize, Update)>>;

/// An interrupted pairing, a busy device or a missing advertisement
/// says nothing about whether the other side kept this bond.
fn lost_key(event: &Event<'_, '_>) -> bool {
    match event {
        Event::BondLost => true,
        Event::Disconnected { reason } => matches!(reason.into_inner(), 5 | 6),
        Event::PairingFailed(Error::Hci(reason)) => matches!(
            *reason,
            bt_hci::param::Error::AUTHENTICATION_FAILURE | bt_hci::param::Error::PIN_OR_KEY_MISSING
        ),
        _ => false,
    }
}

fn unsupported(tell: &impl Fn(Update), why: impl Into<String>) -> End {
    tell(Update::Why(why.into()));
    End::Unsupported
}

fn unreadable(
    tell: &impl Fn(Update),
    error: BleHostError<<Controller as embedded_io::ErrorType>::Error>,
) -> End {
    let code = match error {
        BleHostError::BleHost(Error::Att(code)) => code.to_u8(),
        _ => 0,
    };
    unsupported(tell, format!("description unreadable, ATT 0x{code:02x}"))
}

// A keyboard or mouse can discover our services at the same time as
// we discover its reports. Drive this side of ATT from the first link
// event through the last notification. Yield between replies so a busy
// peer cannot keep the notification listener from running.
async fn next<'a, 's>(peer: &Peer<'a, 's>) -> Event<'a, 's> {
    loop {
        let event = peer.next().await;
        let Event::Gatt { event } = event else {
            return event;
        };
        if let Ok(reply) = event.accept() {
            reply.send().await;
        }
        embassy_futures::yield_now().await;
    }
}

async fn secure(
    stack: &Host<'_>,
    timing: &parameters::InputLink,
    peer: &Peer<'_, '_>,
    fresh: bool,
    tell: &impl Fn(Update),
) -> Result<Option<BondInformation>> {
    let link = peer.raw();
    if link.is_bonded_peer() == fresh {
        return Err(End::Gone);
    }
    link.set_bondable(fresh).map_err(|_| End::Gone)?;
    link.request_security().map_err(|_| End::Gone)?;
    loop {
        match next(peer).await {
            Event::RequestConnectionParams(req) => timing.requested(stack, req).await,
            Event::PassKeyDisplay(n) if fresh => tell(Update::Display(n.value())),
            Event::PairingComplete {
                security_level,
                bond: Some(bond),
            } if fresh
                && security_level.encrypted()
                && bond.is_bonded
                && bond.encryption_key_len == 16 =>
            {
                return Ok(Some(bond));
            }
            Event::PairingComplete {
                security_level,
                bond: None,
            }
            | Event::Encrypted { security_level, .. }
                if !fresh && security_level.encrypted() =>
            {
                return Ok(None);
            }
            event if lost_key(&event) => return Err(End::LostKey),
            Event::PairingFailed(Error::Security(reason)) => {
                tell(Update::Refused(reason as u8));
                return Err(End::Gone);
            }
            // The dependency reports missing Secure Connections support
            // separately from an ordinary refusal or a short key.
            Event::PairingFailed(Error::NotSupported) if fresh => {
                return Err(End::Legacy);
            }
            Event::PairingFailed(Error::Hci(code)) => {
                tell(Update::Hci(code.to_status().into_inner()));
                return Err(End::Gone);
            }
            Event::PairingComplete { .. } => {
                tell(Update::Refused(0));
                return Err(End::Gone);
            }
            Event::PairingFailed(_) => return Err(End::Gone),
            Event::Disconnected { reason } => {
                tell(Update::Hci(reason.into_inner()));
                return Err(End::Gone);
            }
            Event::PassKeyConfirm(_) | Event::PassKeyInput | Event::OobRequest => {
                return Err(unsupported(tell, "pairing method"));
            }
            _ => {}
        }
    }
}

struct Layout {
    map: Descriptor,
    reports: Vec<(u16, u8)>,
    battery: Option<u16>,
    initial: Option<u8>,
}

async fn discover(
    client: &Client<'_>,
    link: &ConnectionRef<'_>,
    tell: &impl Fn(Update),
) -> Result<Layout> {
    let services = client
        .services()
        .await
        .map_err(|_| unsupported(tell, "services unreadable"))?;
    let hid = services
        .iter()
        .find(|s| s.uuid() == Uuid::new_short(0x1812))
        .ok_or_else(|| unsupported(tell, "no HID service"))?;
    let fields = client
        .characteristics::<48>(hid)
        .await
        .map_err(|_| unsupported(tell, "services unreadable"))?;
    let handle = fields
        .iter()
        .find(|c| c.uuid == Uuid::new_short(0x2a4b))
        .ok_or_else(|| unsupported(tell, "description unreadable"))?
        .handle;
    let mut bytes = [0u8; 4097];
    let size = client
        .read_handle(handle, &mut bytes)
        .await
        .map_err(|e| unreadable(tell, e))?;
    let map = Descriptor::for_link(
        &bytes[..size],
        link.security_level().is_ok_and(|s| s.authenticated()),
    )
    .map_err(|refusal| unsupported(tell, refusal.to_string()))?;
    let mut layout = Layout {
        map,
        reports: Vec::new(),
        battery: None,
        initial: None,
    };
    let mut subscribe = Vec::new();
    for field in fields.iter().filter(|c| c.uuid == Uuid::new_short(0x2a4d)) {
        let Some(cccd) = field.cccd_handle else {
            continue;
        };
        // One report that can't be read is left out, the others still work.
        let Ok(reference) = client
            .descriptor_by_uuid::<[u8], [u8]>(field, &Uuid::new_short(0x2908))
            .await
        else {
            continue;
        };
        let mut value = [0u8; 3];
        if !matches!(
            client.read_handle(reference.handle(), &mut value).await,
            Ok(2)
        ) {
            continue;
        }
        let [id, kind, _] = value;
        if kind != 1 || !layout.map.accepts(id) || subscribe.iter().any(|&(_, _, o)| o == id) {
            continue;
        }
        subscribe.push((cccd, field.handle, id));
    }
    if let Some(service) = services
        .iter()
        .find(|s| s.uuid() == Uuid::new_short(0x180f))
        && let Ok(field) = client
            .characteristic_by_uuid::<[u8]>(service, &Uuid::new_short(0x2a19))
            .await
    {
        let mut value = [0u8; 2];
        if let Ok(1) = client.read_handle(field.handle, &mut value).await
            && value[0] <= 100
        {
            layout.initial = Some(value[0]);
        }
        if let Some(cccd) = field.cccd_handle
            && client.write_handle(cccd, &[1, 0]).await.is_ok()
        {
            layout.battery = Some(field.handle);
        }
    }
    tell(Update::Step(Step::Subscribing));
    for (cccd, handle, id) in subscribe {
        if client.write_handle(cccd, &[1, 0]).await.is_ok() {
            layout.reports.push((handle, id));
        }
    }
    if layout.reports.is_empty() {
        return Err(unsupported(tell, "no report left"));
    }
    Ok(layout)
}

// Keep responding through MTU exchange and discovery, and do not
// cancel a pending reply when a notification or repeat arrives.
async fn events(
    stack: &Host<'_>,
    timing: &parameters::InputLink,
    peer: &Peer<'_, '_>,
    tell: &impl Fn(Update),
) -> Result<()> {
    loop {
        match next(peer).await {
            Event::RequestConnectionParams(req) => timing.requested(stack, req).await,
            event if lost_key(&event) => return Err(End::LostKey),
            Event::Disconnected { reason } => {
                tell(Update::Hci(reason.into_inner()));
                return Err(End::Gone);
            }
            Event::PairingFailed(_) => return Err(End::Gone),
            _ => {}
        }
    }
}

async fn reports(
    stack: &Host<'_>,
    timing: &parameters::InputLink,
    client: &Client<'_>,
    link: &ConnectionRef<'_>,
    bond: Option<BondInformation>,
    tell: &impl Fn(Update),
) -> Result<()> {
    // Subscribe locally before the first remote write, so the very first
    // press after wake isn't lost between setup and the receive loop.
    let mut notify = client.listen_all().map_err(|_| End::Gone)?;
    let layout = with_timeout(Duration::from_secs(12), discover(client, link, tell))
        .await
        .map_err(|_| End::Gone)?;
    // A lost link makes every read fail, which says nothing about the device.
    if layout.is_err() && !link.is_connected() {
        return Err(End::Gone);
    }
    let mut layout = layout?;
    timing.adapt(stack, link, layout.map.kind()).await;
    tell(Update::Ready(bond, layout.map.kind(), layout.initial));
    let mut out = Vec::new();
    let mut repeat = None;
    loop {
        let wait = async {
            if let Some((_, due)) = repeat {
                Timer::at(due).await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        match select(notify.next(), wait).await {
            Either::Second(()) => {
                if let Some((code, due)) = &mut repeat {
                    tell(Update::Event(Input::Key {
                        code: *code,
                        value: 2,
                    }));
                    *due = Instant::now() + Duration::from_millis(90);
                }
            }
            Either::First(packet) => {
                if !link.security_level().is_ok_and(|s| s.encrypted()) {
                    return Err(End::Gone);
                }
                if Some(packet.handle()) == layout.battery {
                    if let &[v @ 0..=100] = packet.as_ref() {
                        tell(Update::Battery(v));
                    }
                    continue;
                }
                let Some(&(_, id)) = layout.reports.iter().find(|&&(h, _)| h == packet.handle())
                else {
                    continue;
                };
                if !layout.map.report(id, packet.as_ref(), &mut out) {
                    return Err(End::Unsupported);
                }
                if layout.map.mouse_report(id) {
                    tell(Update::MouseReport(Instant::now()));
                }
                for event in out.drain(..) {
                    if event == Input::Cancel {
                        repeat = None;
                    }
                    if let Input::Key { code, value } = event {
                        if value == 1
                            && matches!(code,2..=14|16..=27|30..=41|43..=53|57|71..=83|103|105|106|108|111)
                        {
                            repeat = Some((code, Instant::now() + Duration::from_millis(480)));
                        } else if value == 0 && repeat.is_some_and(|(old, _)| old == code) {
                            repeat = None;
                        }
                    }
                    tell(Update::Event(event));
                }
            }
        }
    }
}

// Covers both the timer and a manual Back, which drops the whole visit.
// Dropping TrouBLE's pending connect asks its runner to send 0x200e.
struct Attempt<'a>(&'a Shared);

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        self.0.borrow_mut().abandon();
    }
}

async fn connect<'a>(
    stack: &'a Host<'_>,
    links: &Shared,
    address: Address,
    fresh: bool,
    limit: Duration,
) -> Result<ConnectionRef<'a>> {
    let mut central = stack.central();
    let config = ConnectConfig {
        scan_config: ScanConfig {
            active: false,
            filter_accept_list: &[address],
            interval: Duration::from_millis(60),
            window: Duration::from_millis(40),
            ..Default::default()
        },
        connect_params: parameters::initial(),
    };
    // Saved peers can rotate their address. Another attempt requires a
    // new advertisement and the saved three-per-minute budget in heard().
    let attempts = if fresh { 3 } else { 1 };
    // Cancel replies and any racing detach share the same 15 seconds.
    let deadline = Instant::now() + limit * attempts;
    for attempt in 0..attempts {
        if attempt != 0 {
            // An immediate refusal can precede the next advertisements.
            // Give the peer 250 ms, still within the overall deadline.
            let retry = Instant::now() + Duration::from_millis(250);
            if retry >= deadline {
                break;
            }
            Timer::at(retry).await;
        }
        // The runner reads replies before polling us. Bound the wait
        // even when the controller has stopped granting command credits.
        let ready = poll_fn(|_| {
            if links.borrow().can_connect() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        });
        with_deadline(deadline.min(Instant::now() + limit), ready)
            .await
            .map_err(|_| End::Gone)?;
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let _attempt = Attempt(links);
        match with_deadline(deadline.min(now + limit), central.connect(&config)).await {
            Ok(Ok(link)) if links.borrow_mut().claim(link.handle()) => return Ok(link),
            // TrouBLE maps failed completions to Timeout. Also allow the
            // controller time to leave scanning if Create was disallowed.
            Ok(Err(BleHostError::BleHost(
                Error::Timeout | Error::Hci(bt_hci::param::Error::CMD_DISALLOWED),
            )))
            | Err(_) => continue,
            Ok(_) => return Err(End::Gone),
        }
    }
    Err(End::Gone)
}

pub async fn visit(
    stack: &Host<'_>,
    links: &Shared,
    slot: usize,
    address: Address,
    fresh: bool,
    legacy: bool,
    mail: &Mail,
) -> Result<()> {
    let tell = |update| mail.borrow_mut().push((slot, update));
    let link = connect(stack, links, address, fresh, Duration::from_secs(5))
        .await
        .inspect_err(|_| tell(Update::Hci(TRACKER.status())))?;
    tell(Update::Step(Step::Securing));
    // GAP Device Name is a constant, with no writable attributes,
    // custom services or access to the TV's own settings.
    let mut table = AttributeTable::<NoopRawMutex, 3>::new();
    let mut gap = table.add_service(Service::new(0x1800u16));
    gap.add_characteristic_ro(0x2a00u16, "Lumo TV");
    gap.build();
    let server = AttributeServer::<_, DefaultPacketPool, 3, 1>::new(table);
    let peer = link.with_attribute_server(&server).map_err(|_| End::Gone)?;
    let link = peer.raw();
    let timing = parameters::InputLink::default();
    stack.set_secure_connections_only(!legacy);
    let result = with_timeout(
        Duration::from_secs(if fresh { 45 } else { 8 }),
        secure(stack, &timing, &peer, fresh, &tell),
    )
    .await;
    stack.set_secure_connections_only(true);
    let bond = result.map_err(|_| End::Gone)??;
    if !link.security_level().is_ok_and(|s| s.encrypted()) || link.encryption_key_len() != Ok(16) {
        return Err(End::Gone);
    }
    tell(Update::Step(Step::Reading));
    let active = async {
        let client = with_timeout(Duration::from_secs(5), Client::new(stack, link))
            .await
            .map_err(|_| End::Gone)?
            .map_err(|_| End::Gone)?;
        match select(
            reports(stack, &timing, &client, link, bond, &tell),
            client.task(),
        )
        .await
        {
            Either::First(end) => end,
            Either::Second(_) => Err(End::Gone),
        }
    };
    match select(events(stack, &timing, &peer, &tell), active).await {
        Either::First(end) | Either::Second(end) => end,
    }
}

#[cfg(test)]
mod connection_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_authentication_or_missing_key_errors_count() {
        use bt_hci::param::Error as Hci;
        assert!(lost_key(&Event::BondLost));
        assert!(lost_key(&Event::PairingFailed(Error::Hci(
            Hci::PIN_OR_KEY_MISSING
        ))));
        assert!(lost_key(&Event::PairingFailed(Error::Hci(
            Hci::AUTHENTICATION_FAILURE
        ))));
        assert!(!lost_key(&Event::PairingFailed(Error::Hci(
            Hci::HARDWARE_FAILURE
        ))));
        for reason in [
            Error::Disconnected,
            Error::Timeout,
            Error::Busy,
            Error::InvalidState,
            Error::NotSupported,
        ] {
            assert!(!lost_key(&Event::PairingFailed(reason)));
        }
    }
}
