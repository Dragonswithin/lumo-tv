// SPDX-License-Identifier: GPL-2.0-or-later
//! The network of Lumo TV, from the ground up: cable and radio, an address, names and the
//! time.
//!
//! The kernel and its drivers move the packets. Everything that a TV needs around that is
//! here, without any other program. `program` is the whole. Other programs speak with it
//! over a socket (`lumo_line`) in the language of `order`.
//!
//! `hardware` knows which hardware address belongs to the cable of this TV, and `cable`
//! keeps the driver of its chip in step. `ports` has the cable and the radio, and `port`
//! takes care of the address behind one of them. `dhcp` and `lease` hold the conversation
//! about it, `names` passes the name servers on, and `clock` finds out the time for the base.
//!
//! A person can also choose the address (`fixed`), and `addresses` remembers it for each
//! network. `trial` finds out whether the TV can have it, and `wish` decides what to do then.
//!
//! `wireless` is the radio's part. `chip` gives the radio chip its firmware. `station`
//! brings the TV into a network, with the help of `choice` and of `store`, the memory.
//! `network` reads what a network says about itself, `handshake` and `secret` get its
//! keys, and `radio` passes all of that to the kernel. `former` takes over the networks that
//! the TV knew before Lumo was installed.
//!
//! `check` tests the connection when somebody asks for it. `way` goes along the way to the
//! internet. `neighbor` finds out who in the network has an address.
//!
//! `menu` has the pages of all this in the menu of the TV.
//!
//! `firewall` keeps everybody out who is not at home, with the kernel's `filter`. In the same step it
//! keeps the users of Lumo Desktop in, by the rules of `going`.
//!
//! The program gives up all rights that it does not need (`rights`). A second process, the
//! `helper`, keeps the one for starting the radio.
//!
//! `link`, `netlink` and `packet` speak with the kernel through the calls in `system`.
//!
//! The network is a program of its own, so that a fault in it cannot take away the
//! picture, the sound or the keys.
pub mod addresses;
pub mod cable;
pub mod check;
pub mod chip;
pub mod choice;
pub mod clock;
pub mod dhcp;
pub mod file;
pub mod filter;
pub mod firewall;
pub mod fixed;
pub mod former;
pub mod going;
pub mod handshake;
pub mod hardware;
pub mod helper;
#[cfg(test)]
mod hostile;
pub mod lease;
pub mod link;
pub mod menu;
pub mod names;
pub mod nearby;
pub mod neighbor;
pub mod netlink;
pub mod network;
pub mod order;
pub mod packet;
pub mod port;
pub mod ports;
pub mod program;
pub mod radio;
pub mod rights;
pub mod secret;
pub mod station;
pub mod store;
pub mod system;
pub mod trial;
pub mod way;
pub mod wireless;
pub mod wish;

/// Note a fault in one part, so that everything else can go on.
fn complain(error: std::io::Error) {
    eprintln!("{error}");
}
