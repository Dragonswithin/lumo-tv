// SPDX-License-Identifier: GPL-2.0-or-later
//! Lets phones control the TV, with the options of the command line.
use lumo_phone::device::RECORD;
use lumo_phone::service::{Options, run};
use std::net::Ipv4Addr;
use std::process::ExitCode;

const HELP: &str = "usage: lumo-phone [NAME=VALUE]..., with whole paths
    settings=FOLDER  for the certificate and the paired phones (/data/lumo-phone)
    run=FOLDER       for its own socket (/tmp/lumo-phone)
    base=FOLDER      with the socket of the program for the picture (/tmp/lumo-base)
    net=FOLDER       with the socket of the program for the network (/tmp/lumo-net)
    network=off      serve Base and an already paired Bluetooth phone, with no IP sockets
    port=NUMBER      a port for the phones, once for each of them (7345 and 9000)
    address=ADDRESS  answer phones only there, beside another program or in a test (everywhere)
    record=FILE      with the serial number of the TV (/tmp/platform_config)";
/// The one that the TV announces, and an older one that some programs still try.
const PORTS: [u16; 2] = [7345, 9000];

fn options() -> Option<Options> {
    let mut options = Options {
        settings: "/data/lumo-phone".into(),
        run: "/tmp/lumo-phone".into(),
        base: "/tmp/lumo-base".into(),
        net: "/tmp/lumo-net".into(),
        ports: Vec::new(),
        address: Ipv4Addr::UNSPECIFIED,
        record: RECORD.into(),
    };
    let mut network = true;
    for argument in std::env::args().skip(1) {
        match argument.split_once('=')? {
            ("settings", folder) => options.settings = folder.into(),
            ("run", folder) => options.run = folder.into(),
            ("base", folder) => options.base = folder.into(),
            ("net", folder) => options.net = folder.into(),
            ("network", "off") => network = false,
            ("port", number) => options.ports.push(number.parse().ok()?),
            ("address", address) => options.address = address.parse().ok()?,
            ("record", file) => options.record = file.into(),
            _ => return None,
        }
    }
    if !network {
        if !options.ports.is_empty() || !options.address.is_unspecified() {
            return None;
        }
    } else if options.ports.is_empty() {
        options.ports = PORTS.into();
    }
    Some(options)
}

fn main() -> ExitCode {
    let Some(options) = options() else {
        eprintln!("{HELP}");
        return ExitCode::from(2);
    };
    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
