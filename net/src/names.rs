// SPDX-License-Identifier: GPL-2.0-or-later
//! The file that tells every program which servers know names: `resolv.conf`.
//!
//! `/etc/resolv.conf` is a link to this file in the folder for things that end with the
//! TV. The file always exists. Without a network it names no server.
use crate::lease::Lease;
use std::fmt::Write as _;
use std::fs::{Permissions, rename, set_permissions, write};
use std::io::Result;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const FILE: &str = "resolv.conf";
/// Programs that are not root ask for names, too.
const FOR_ALL: u32 = 0o644;
/// Programs read no more servers than this.
pub const MOST: usize = 3;

fn text(lease: Option<&Lease>) -> String {
    let mut text = "# Written by lumo-net.\n".to_owned();
    if let Some(domain) = lease.and_then(|lease| lease.domain.as_ref()) {
        let _ = writeln!(text, "search {domain}");
    }
    for server in lease.iter().flat_map(|lease| &lease.names).take(MOST) {
        let _ = writeln!(text, "nameserver {server}");
    }
    // Repeat a question each second, because radio networks lose some.
    text + "options attempts:5\n"
}

/// Write the servers of the network that is used at the moment. A reader sees either the
/// old file or the new one.
pub fn publish(folder: &Path, lease: Option<&Lease>) -> Result<()> {
    let new = folder.join("resolv.conf.new");
    write(&new, text(lease))?;
    set_permissions(&new, Permissions::from_mode(FOR_ALL))?;
    rename(new, folder.join(FILE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::Address;
    use std::time::Duration;

    #[test]
    fn the_file_holds_the_servers_of_the_network() {
        let lease = Lease {
            address: Address {
                address: [10, 0, 0, 9].into(),
                prefix: 24,
            },
            router: None,
            names: [1, 2, 3, 4].map(|n| [10, 0, 0, n].into()).to_vec(),
            domain: Some("lan".into()),
            clocks: Vec::new(),
            renew: Duration::ZERO,
            rebind: Duration::ZERO,
            end: None,
        };
        let expected = "# Written by lumo-net.\nsearch lan\nnameserver 10.0.0.1\n\
            nameserver 10.0.0.2\nnameserver 10.0.0.3\noptions attempts:5\n";
        assert_eq!(text(Some(&lease)), expected);
        assert_eq!(text(None), "# Written by lumo-net.\noptions attempts:5\n");
    }
}
