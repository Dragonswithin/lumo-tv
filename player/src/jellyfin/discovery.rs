// SPDX-License-Identifier: GPL-2.0-or-later
//! Discovery is a separate, explicit action on the server picker.
//! Advertisements are suggestions. Nothing signs in automatically.
use super::*;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};

fn suggestion(packet: &[u8], from: IpAddr) -> Option<Server> {
    let data: Value = serde_json::from_slice(packet).ok()?;
    let name = text(&data["Name"], 64)?;
    let address = data["Address"].as_str()?;
    let client = Client::new(address, "discovery", Arc::new(RootCertStore::empty())).ok()?;
    let address = client.address();
    // The discovery reply may identify only the local peer that
    // answered it. A public HTTPS name can be entered manually.
    let host = address
        .strip_prefix("http://")?
        .split('/')
        .next()?
        .rsplit_once(':')?
        .0;
    if host.parse::<IpAddr>().ok()? != from {
        return None;
    }
    Some(Server { name, address })
}

pub(super) fn servers() -> Result<Vec<Server>> {
    let until = Instant::now() + Duration::from_secs(1);
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(error)?;
    socket.set_broadcast(true).map_err(error)?;
    socket
        .send_to(b"Who is JellyfinServer?", (Ipv4Addr::BROADCAST, 7359))
        .map_err(error)?;
    let mut found = Vec::new();
    let mut data = [0; 2048];
    while found.len() < 24 && Instant::now() < until {
        socket
            .set_read_timeout(Some(
                until
                    .saturating_duration_since(Instant::now())
                    .max(Duration::from_millis(1)),
            ))
            .map_err(error)?;
        match socket.recv_from(&mut data) {
            Ok((n, from)) => {
                if n < data.len()
                    && let Some(item) = suggestion(&data[..n], from.ip())
                    && !found.iter().any(|old: &Server| old.address == item.address)
                {
                    found.push(item);
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            Err(e) => return Err(error(e)),
        }
    }
    Ok(found)
}

#[test]
fn a_reply_can_only_suggest_its_sender() {
    let info = br#"{"Name":"Local","Address":"http://192.168.8.2:8096"}"#;
    assert_eq!(
        suggestion(info, "192.168.8.2".parse().unwrap())
            .unwrap()
            .name,
        "Local"
    );
    assert_eq!(suggestion(info, "192.168.8.3".parse().unwrap()), None);
}
