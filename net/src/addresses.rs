// SPDX-License-Identifier: GPL-2.0-or-later
//! Remembers the fixed addresses that people have chosen, each for one network.
//!
//! An address only makes sense in the network that somebody has chosen it for. A radio
//! network is known again by its name. All cables count as one network, because nothing
//! tells them apart, and `wish` finds out whether the address fits.
//!
//! The file has one JSON object in each line: `network` with the name of a radio network or
//! null for the cable, and the fields of `Fixed`.
use crate::file::{self, replace};
use crate::fixed::Fixed;
use lumo_line::json::{self, Value, read_name, show_name};
use std::io::{Error, Result};
use std::path::{Path, PathBuf};

const FILE: &str = "address.json";
/// The cable, and as many radio networks as `store` remembers.
const MOST: usize = 33;

/// Where the TV has an address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Cable,
    /// In the radio network with this name.
    Radio(Vec<u8>),
}

pub struct Addresses {
    path: PathBuf,
    /// Whether the file could be read. If not, it can still have all addresses.
    is_read: bool,
    /// The one that somebody has chosen last comes last.
    list: Vec<(Place, Fixed)>,
}

fn read(line: &str) -> Option<(Place, Fixed)> {
    let fields = json::read(line)?;
    let field = |name: &str| {
        let mut fields = fields.iter();
        fields.find(|(n, _)| n == name).map(|(_, v)| v.clone())
    };
    let place = match field("network")? {
        Value::Nothing => Place::Cable,
        Value::Text(name) => Place::Radio(read_name(&name)?),
        _ => return None,
    };
    Some((place, Fixed::read(field)?))
}

fn write((place, fixed): &(Place, Fixed)) -> String {
    let network = match place {
        Place::Cable => Value::Nothing,
        Place::Radio(name) => show_name(name).into(),
    };
    let mut fields = vec![("network", network)];
    fields.extend(fixed.fields());
    format!("{}\n", Value::Object(fields))
}

impl Addresses {
    /// Read the file in `folder`. Lines that make no sense are left out. A file that cannot be
    /// read stays as it is.
    pub fn open(folder: &Path) -> Self {
        let path = folder.join(FILE);
        let text = file::read(&path);
        if let Err(e) = &text {
            eprintln!("cannot read the fixed addresses: {e}");
        }
        let is_read = text.is_ok();
        let list = text.unwrap_or_default();
        let list = list.lines().filter_map(read).collect();
        Self {
            path,
            is_read,
            list,
        }
    }

    pub fn get(&self, place: &Place) -> Option<&Fixed> {
        let mut list = self.list.iter();
        list.find(|(known, _)| known == place)
            .map(|(_, fixed)| fixed)
    }

    /// Remember another address for a network, or none. After a fault nothing is different.
    pub fn set(&mut self, place: Place, fixed: Option<Fixed>) -> Result<()> {
        if self.get(&place) == fixed.as_ref() {
            return Ok(());
        }
        if !self.is_read {
            return Err(Error::other(
                "not saved, because the file could not be read",
            ));
        }
        let others = self.list.iter().filter(|(known, _)| *known != place);
        let mut list: Vec<_> = others.cloned().collect();
        list.extend(fixed.map(|fixed| (place, fixed)));
        list.drain(..list.len().saturating_sub(MOST));
        replace(&self.path, &list.iter().map(write).collect::<String>())?;
        self.list = list;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::OWNER_ONLY;
    use crate::file::tests::{Folder, allow};
    use crate::fixed::example;
    use crate::link::Address;

    fn other() -> Fixed {
        let address = Address {
            address: [10, 0, 0, 7].into(),
            prefix: 8,
        };
        Fixed::new(address, [10, 0, 0, 1].into(), Vec::new()).unwrap()
    }

    #[test]
    fn each_network_has_its_own_address_after_a_restart() {
        let folder = Folder::new("addresses");
        let [home, odd] = [&b"Home"[..], b"\xff\n"].map(|name| Place::Radio(name.into()));
        let mut addresses = Addresses::open(&folder.0);
        assert_eq!(addresses.get(&Place::Cable), None);
        addresses.set(Place::Cable, Some(example())).unwrap();
        addresses.set(home.clone(), Some(example())).unwrap();
        addresses.set(odd.clone(), Some(example())).unwrap();
        addresses.set(home.clone(), Some(other())).unwrap();
        addresses.set(odd.clone(), None).unwrap();
        let addresses = Addresses::open(&folder.0);
        assert_eq!(addresses.get(&Place::Cable), Some(&example()));
        assert_eq!(addresses.get(&home), Some(&other()));
        assert_eq!(addresses.get(&odd), None);
    }

    #[test]
    fn damaged_lines_are_left_out() {
        let folder = Folder::new("addresses-damaged");
        std::fs::create_dir_all(&folder.0).unwrap();
        let good = write(&(Place::Cable, example()));
        let no_network = good.replace("\"network\":null,", "");
        let text = format!(
            "x\n{no_network}{}\n{good}{}",
            good.replace("/24", "/99"),
            &good[..30]
        );
        std::fs::write(folder.0.join(FILE), text).unwrap();
        assert_eq!(Addresses::open(&folder.0).list, [(Place::Cable, example())]);
    }

    #[test]
    fn a_fault_changes_nothing() {
        let folder = Folder::new("addresses-fault");
        let mut addresses = Addresses::open(&folder.0);
        addresses.set(Place::Cable, Some(example())).unwrap();
        // Here a file cannot be.
        std::fs::create_dir(folder.0.join("address.new")).unwrap();
        assert!(addresses.set(Place::Cable, None).is_err());
        assert_eq!(addresses.get(&Place::Cable), Some(&example()));
        addresses.set(Place::Cable, Some(example())).unwrap();
    }

    #[test]
    fn addresses_that_cannot_be_read_stay() {
        let folder = Folder::new("addresses-unread");
        let mut addresses = Addresses::open(&folder.0);
        addresses.set(Place::Cable, Some(example())).unwrap();
        let path = folder.0.join(FILE);
        allow(&path, 0);
        let mut unread = Addresses::open(&folder.0);
        allow(&path, OWNER_ONLY);
        let home = Place::Radio(b"Home".into());
        assert!(unread.set(home.clone(), Some(other())).is_err());
        assert_eq!(unread.get(&home), None);
        let addresses = Addresses::open(&folder.0);
        assert_eq!(addresses.get(&Place::Cable), Some(&example()));
    }

    #[test]
    fn the_oldest_make_room() {
        let folder = Folder::new("addresses-many");
        let mut addresses = Addresses::open(&folder.0);
        addresses.set(Place::Cable, Some(example())).unwrap();
        for number in 0..MOST as u8 {
            let place = Place::Radio(vec![number]);
            addresses.set(place, Some(example())).unwrap();
        }
        assert_eq!(addresses.list.len(), MOST);
        assert_eq!(addresses.get(&Place::Cable), None);
    }
}
