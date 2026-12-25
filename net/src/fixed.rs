// SPDX-License-Identifier: GPL-2.0-or-later
//! An address that a person has chosen for the TV, instead of one that the network lends.
//!
//! A network names its router and its name servers only together with an address that it
//! lends. So they belong to a fixed address, too. A `Fixed` can work in some network.
//! Whether that is the network of the TV is for `trial` to find out.
use crate::lease::{Lease, usable};
use crate::link::Address;
use crate::names;
use lumo_line::json::Value;
use std::net::Ipv4Addr;
use std::ops::RangeInclusive;
use std::time::Duration;

/// The sizes of a network, as the bits that all its addresses have in common. The largest
/// one for private use has 8, and the smallest one with a place for the TV and another for
/// the router has 30.
const SIZES: RangeInclusive<u8> = 8..=30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fixed {
    address: Address,
    router: Ipv4Addr,
    /// The servers that know names, if the person has chosen any.
    names: Vec<Ipv4Addr>,
}

impl Fixed {
    /// `None` if this cannot work anywhere.
    pub fn new(address: Address, router: Ipv4Addr, names: Vec<Ipv4Addr>) -> Option<Self> {
        if !SIZES.contains(&address.prefix) {
            return None;
        }
        let ends = (address.network(), address.broadcast());
        let is_place = |place| usable(place) && ends.0 < place && place < ends.1;
        let is_good = is_place(address.address)
            && is_place(router)
            && router != address.address
            && names.len() <= names::MOST
            && names.iter().all(|server| usable(*server));
        is_good.then_some(Self {
            address,
            router,
            names,
        })
    }

    /// Read what `fields` has written, or what somebody orders in the same form.
    pub fn read(mut field: impl FnMut(&str) -> Option<Value>) -> Option<Self> {
        let mut text = |name| match field(name) {
            None | Some(Value::Nothing) => Some(String::new()),
            Some(Value::Text(text)) => Some(text),
            Some(_) => None,
        };
        let (address, router, names) = (text("address")?, text("router")?, text("names")?);
        let (own, size) = address.split_once('/')?;
        let address = Address {
            address: own.parse().ok()?,
            prefix: size.parse().ok()?,
        };
        let names: Result<_, _> = names.split_whitespace().map(str::parse).collect();
        Self::new(address, router.parse().ok()?, names.ok()?)
    }

    /// The address with the size of its network, the router, and the name servers with
    /// spaces between them.
    pub fn fields(&self) -> Vec<(&'static str, Value)> {
        let names: Vec<_> = self.names.iter().map(Ipv4Addr::to_string).collect();
        vec![
            ("address", self.address.to_string().into()),
            ("router", self.router.to_string().into()),
            ("names", names.join(" ").into()),
        ]
    }

    pub fn address(&self) -> Address {
        self.address
    }

    pub fn router(&self) -> Ipv4Addr {
        self.router
    }

    /// The same as a network would lend it, but without an end. Nearly every router at home
    /// answers for names, too, so it is asked if the person has chosen no server.
    pub fn lease(&self) -> Lease {
        let mut names = self.names.clone();
        if names.is_empty() {
            names.push(self.router);
        }
        Lease {
            address: self.address,
            router: Some(self.router),
            names,
            domain: None,
            clocks: Vec::new(),
            renew: Duration::MAX,
            rebind: Duration::MAX,
            end: None,
        }
    }
}

/// A fixed address for tests, with a router and one name server.
#[cfg(test)]
pub fn example() -> Fixed {
    let address = Address {
        address: [192, 0, 2, 50].into(),
        prefix: 24,
    };
    let names = vec![[198, 51, 100, 9].into()];
    Fixed::new(address, [192, 0, 2, 1].into(), names).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumo_line::json;

    fn read(line: &str) -> Option<Fixed> {
        let fields = json::read(line).unwrap();
        Fixed::read(|name| {
            let mut fields = fields.iter();
            fields.find(|(n, _)| n == name).map(|(_, v)| v.clone())
        })
    }

    #[test]
    fn what_is_written_can_be_read() {
        let written = Value::Object(example().fields()).to_string();
        let expected = r#"{"address":"192.0.2.50/24","router":"192.0.2.1","names":"198.51.100.9"}"#;
        assert_eq!(written, expected);
        assert_eq!(read(&written), Some(example()));
    }

    #[test]
    fn without_a_name_server_the_router_is_asked() {
        let fixed = read(r#"{"address":"10.1.2.3/8","router":"10.0.0.1"}"#).unwrap();
        let lease = fixed.lease();
        assert_eq!(lease.names, [Ipv4Addr::new(10, 0, 0, 1)]);
        assert_eq!((lease.router, lease.end), (Some(lease.names[0]), None));
        assert_eq!(fixed.fields()[2].1, "".into());
        let both = r#"{"address":"10.1.2.3/8","router":"10.0.0.1","names":"9.9.9.9  1.1.1.1"}"#;
        let servers = [[9, 9, 9, 9], [1, 1, 1, 1]].map(Ipv4Addr::from);
        assert_eq!(read(both).unwrap().lease().names, servers);
    }

    #[test]
    fn what_cannot_work_is_refused() {
        for (address, router, names) in [
            ("192.0.2.50", "192.0.2.1", ""),
            ("192.0.2.50/24", "", ""),
            ("192.0.2.50/24", "192.0.2.50", ""),
            ("192.0.2.50/24", "192.0.3.1", ""),
            // The two addresses that stand for the network and for everybody in it.
            ("192.0.2.0/24", "192.0.2.1", ""),
            ("192.0.2.255/24", "192.0.2.1", ""),
            ("192.0.2.50/24", "192.0.2.255", ""),
            ("192.0.2.50/7", "192.0.2.1", ""),
            ("192.0.2.1/31", "192.0.2.0", ""),
            ("192.0.2.50/33", "192.0.2.1", ""),
            ("127.0.0.5/8", "127.0.0.1", ""),
            ("224.0.0.5/8", "224.0.0.1", ""),
            ("192.0.2.50/24", "192.0.2.1", "name.example"),
            ("192.0.2.50/24", "192.0.2.1", "0.0.0.0"),
            (
                "192.0.2.50/24",
                "192.0.2.1",
                "9.9.9.9 9.9.9.9 9.9.9.9 9.9.9.9",
            ),
        ] {
            let line =
                format!(r#"{{"address":"{address}","router":"{router}","names":"{names}"}}"#);
            assert_eq!(read(&line), None, "{line}");
        }
        assert_eq!(read(r#"{"address":5,"router":"192.0.2.1"}"#), None);
        assert!(read(r#"{"address":"192.0.2.1/30","router":"192.0.2.2"}"#).is_some());
    }
}
