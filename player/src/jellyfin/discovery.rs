// SPDX-License-Identifier: GPL-2.0-or-later
//! The viewer starts a short search. No DNS, sign-in or HTTP request
//! is made on the strength of an advertisement.
use super::*;
use crate::wire::Origin;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};

const QUESTION: &[u8] = b"Who is JellyfinServer?";
const NETWORK: &str = "Could not search this network. Check the TV connection or enter an address.";
const DIFFERENT: &str = "A server replied with a different address. Enter its usual Jellyfin URL.";

fn suggestion(packet: &[u8], from: IpAddr) -> Result<Option<Server>> {
    let IpAddr::V4(ip) = from else {
        return Ok(None);
    };
    if !(ip.is_private() || ip.is_loopback()) {
        return Ok(None);
    }
    let Ok(data) = serde_json::from_slice::<Value>(packet) else {
        return Ok(None);
    };
    let (Some(name), Some(address)) = (text(&data["Name"], 64), data["Address"].as_str()) else {
        return Ok(None);
    };
    // Parse without building a client. In particular, a discovery socket
    // has no certificate store. The real client checks TLS on selection.
    let origin = Origin::read(address).map_err(|_| DIFFERENT)?;
    if origin.host.parse::<IpAddr>().ok() != Some(from) {
        return Err(DIFFERENT);
    }
    Ok(Some(Server {
        name,
        address: origin.address(),
    }))
}

fn broadcast(ip: Ipv4Addr, mask: Ipv4Addr) -> Option<Ipv4Addr> {
    let bits = mask.to_bits();
    let prefix = bits.leading_ones();
    // Never expand a bad netmask or a point-to-point /31 into a destination.
    let last = Ipv4Addr::from(ip.to_bits() | !bits);
    (ip.is_private()
        && last.is_private()
        && (8..=30).contains(&prefix)
        && bits.count_ones() == prefix
        && last != ip)
        .then_some(last)
}

// The limited broadcast alone can miss a second link, or fail entirely
// without a default route. Use the prefixes of the TV's own active links.
fn destinations() -> Vec<Ipv4Addr> {
    let mut addresses = Vec::new();
    let mut list = std::ptr::null_mut();
    // SAFETY: getifaddrs keeps the list and socket addresses alive until
    // freeifaddrs. Only read non-null IPv4 addresses and copy out the bytes.
    unsafe {
        if libc::getifaddrs(&mut list) == 0 {
            let mut next = list;
            while let Some(link) = next.as_ref() {
                next = link.ifa_next;
                let flags = link.ifa_flags as i32;
                let ipv4 = |addr: *const libc::sockaddr| {
                    (i32::from(addr.as_ref()?.sa_family) == libc::AF_INET).then(|| {
                        Ipv4Addr::from(
                            (*addr.cast::<libc::sockaddr_in>())
                                .sin_addr
                                .s_addr
                                .to_ne_bytes(),
                        )
                    })
                };
                if flags & libc::IFF_UP != 0
                    && flags & libc::IFF_BROADCAST != 0
                    && flags & (libc::IFF_LOOPBACK | libc::IFF_POINTOPOINT) == 0
                    && let Some(ip) = ipv4(link.ifa_addr)
                    && let Some(mask) = ipv4(link.ifa_netmask)
                    && let Some(last) = broadcast(ip, mask)
                    && !addresses.contains(&last)
                {
                    addresses.push(last);
                    if addresses.len() == 8 {
                        break;
                    }
                }
            }
            libc::freeifaddrs(list);
        }
    }
    addresses
}

fn search(local: &[Ipv4Addr], fallback: Ipv4Addr, port: u16) -> Result<Vec<Server>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|_| NETWORK)?;
    socket.set_broadcast(true).map_err(|_| NETWORK)?;
    socket
        .set_write_timeout(Some(Duration::from_millis(100)))
        .map_err(|_| NETWORK)?;
    let mut found = Vec::new();
    let mut different = false;
    let mut sent = false;
    let mut data = [0; 2048];
    // Allow fast servers to answer together. If there is silence, try
    // once more on the same socket so a late reply is still useful.
    let start = Instant::now();
    for (round, millis) in [600, 2100].into_iter().enumerate() {
        let until = start + Duration::from_millis(millis);
        for &ip in local {
            sent |= socket.send_to(QUESTION, (ip, port)).is_ok();
        }
        if round != 0 || !sent {
            sent |= socket.send_to(QUESTION, (fallback, port)).is_ok();
        }
        if !sent {
            return Err(NETWORK);
        }
        while found.len() < 24 && Instant::now() < until {
            socket
                .set_read_timeout(Some(
                    until
                        .saturating_duration_since(Instant::now())
                        .max(Duration::from_millis(1)),
                ))
                .map_err(|_| NETWORK)?;
            match socket.recv_from(&mut data) {
                Ok((n, peer)) if n < data.len() => match suggestion(&data[..n], peer.ip()) {
                    Ok(Some(item))
                        if !found.iter().any(|old: &Server| old.address == item.address) =>
                    {
                        found.push(item);
                    }
                    Err(_) => different = true,
                    _ => {}
                },
                Ok(_) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) if !found.is_empty() => break,
                Err(_) => return Err(NETWORK),
            }
        }
        if !found.is_empty() {
            found.sort_by(|a, b| a.name.cmp(&b.name).then(a.address.cmp(&b.address)));
            return Ok(found);
        }
    }
    if different { Err(DIFFERENT) } else { Ok(found) }
}

pub(super) fn servers() -> Result<Vec<Server>> {
    search(&destinations(), Ipv4Addr::BROADCAST, 7359)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_can_only_suggest_its_sender() {
        let peer = "192.168.8.2".parse().unwrap();
        for url in ["http://192.168.8.2:8096", "https://192.168.8.2:8920/films"] {
            let info = json!({"Name":"Local", "Address":url}).to_string();
            let server = suggestion(info.as_bytes(), peer).unwrap().unwrap();
            assert_eq!(server.name, "Local");
            assert_eq!(server.address, url);
            assert_eq!(
                suggestion(info.as_bytes(), "192.168.8.3".parse().unwrap()),
                Err(DIFFERENT)
            );
        }
        for url in [
            "https://other.example",
            "http://127.0.0.1:8096",
            "http://name@192.168.8.2",
            "http://192.168.8.2/a?x=1",
        ] {
            let info = json!({"Name":"Local", "Address":url}).to_string();
            assert_eq!(suggestion(info.as_bytes(), peer), Err(DIFFERENT));
        }
        assert_eq!(suggestion(b"?", peer), Ok(None));
        assert_eq!(suggestion(b"{}", peer), Ok(None));
    }

    #[test]
    fn use_the_actual_home_prefix() {
        let ip = Ipv4Addr::new(192, 168, 9, 6);
        assert_eq!(
            broadcast(ip, Ipv4Addr::new(255, 255, 252, 0)),
            Some(Ipv4Addr::new(192, 168, 11, 255))
        );
        for mask in [
            [0, 0, 0, 0],
            [255, 0, 255, 0],
            [255, 255, 255, 254],
            [255; 4],
            [255, 0, 0, 0],
        ] {
            assert_eq!(broadcast(ip, Ipv4Addr::from(mask)), None);
        }
    }

    #[test]
    fn a_dropped_packet_gets_a_retry_and_duplicate_replies_share_one_row() {
        let local = Ipv4Addr::LOCALHOST;
        let responder = UdpSocket::bind((local, 0)).unwrap();
        let port = responder.local_addr().unwrap().port();
        responder
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let worker = std::thread::spawn(move || {
            let mut data = [0; 128];
            let (n, from) = responder.recv_from(&mut data).unwrap();
            assert_eq!(&data[..n], QUESTION);
            assert_eq!(responder.recv_from(&mut data).unwrap(), (n, from));
            for _ in 0..2 {
                responder
                    .send_to(
                        br#"{"Name":"Library","Address":"http://127.0.0.1:8096"}"#,
                        from,
                    )
                    .unwrap();
            }
        });
        let results = search(&[], local, port).unwrap();
        worker.join().unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "Library");
    }
}
