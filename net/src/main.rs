// SPDX-License-Identifier: GPL-2.0-or-later
//! Starts the network of the TV with the options of the command line, or takes over the radio
//! networks that the TV knew before (`former`).
use lumo_net::former::carry;
use lumo_net::program::{Options, Program};
use lumo_net::wireless;
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "usage: lumo-net [NAME=VALUE]...
    run=FOLDER       for things that end with the TV: resolv.conf, socket (/tmp/lumo-net)
    base=FOLDER      with the socket of the program for the picture (/tmp/lumo-base)
    settings=FOLDER  for the known radio networks and the fixed addresses (/data/lumo-net)
    firmware=FOLDER  with the firmware of the radio chip (/system/bin/wifi)
    host=NAME        what a router calls the TV, or nothing for no name (lumo-tv)
    cable=NAME       the interface with the cable (eth0)
    record=FILE      the maker's record with the cable's address (/tmp/platform_config)
    radio=NAME       the interface of the radio (mlan0)
    time=NAME        a public time server, for networks that name none (pool.ntp.org)
    carry=FILE       only take over the radio networks in a wpa_supplicant.conf and end. This
                     is for the installation. Lumo's own list stays, if it has one already";

/// The options, and the file for `carry`.
fn options() -> Option<(Options, Option<PathBuf>)> {
    let mut former = None;
    let mut options = Options {
        run: "/tmp/lumo-net".into(),
        base: "/tmp/lumo-base".into(),
        // The same for every TV. The name that the owner has given it would go to each network
        // that the TV ever joins.
        host: Some("lumo-tv".into()),
        cable: "eth0".into(),
        record: "/tmp/platform_config".into(),
        radio: wireless::Options {
            interface: "mlan0".into(),
            firmware: "/system/bin/wifi".into(),
            settings: "/data/lumo-net".into(),
        },
        time: "pool.ntp.org".into(),
    };
    for argument in std::env::args().skip(1) {
        match argument.split_once('=')? {
            ("run", folder) => options.run = folder.into(),
            ("base", folder) => options.base = folder.into(),
            ("settings", folder) => options.radio.settings = folder.into(),
            ("firmware", folder) => options.radio.firmware = folder.into(),
            ("host", name) => options.host = (!name.is_empty()).then(|| name.into()),
            ("cable", name) => options.cable = name.into(),
            ("record", file) => options.record = file.into(),
            ("radio", name) => options.radio.interface = name.into(),
            ("time", name) => options.time = name.into(),
            ("carry", file) => former = Some(file.into()),
            _ => return None,
        }
    }
    Some((options, former))
}

fn main() -> ExitCode {
    let Some((options, former)) = options() else {
        eprintln!("{HELP}");
        return ExitCode::from(2);
    };
    let done = match former {
        Some(file) => carry(&file, &options.radio.settings).map(|answer| println!("{answer}")),
        None => Program::new(options).and_then(|mut program| program.run()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
