// SPDX-License-Identifier: GPL-2.0-or-later
//! Starts the network of the TV with the options of the command line, or takes over the radio
//! networks that the TV knew before (`former`).
//!
//! As root it first starts a second process of itself for the radio (`helper`), and then gives up
//! all rights that the network does not need (`rights`).
use lumo_line::process::is_root;
use lumo_net::former::carry;
use lumo_net::hardware::recorded;
use lumo_net::helper::{self, Starter};
use lumo_net::program::{Options, Program};
use lumo_net::rights;
use lumo_net::wireless;
use std::io::Result;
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
    alone=FILE       is there only if Lumo is the only system. Then there is a firewall
                     (/system/original/lumo/current)
    carry=FILE       only take over the radio networks in a wpa_supplicant.conf and end. This
                     is for the installation. Lumo's own list stays, if it has one already";

/// The options, and the file for `carry`.
fn options() -> Option<(Options, Option<PathBuf>)> {
    let mut former = None;
    let mut record = PathBuf::from("/tmp/platform_config");
    let mut options = Options {
        run: "/tmp/lumo-net".into(),
        base: "/tmp/lumo-base".into(),
        // The same for every TV. The name that the owner has given it would go to each network
        // that the TV ever joins.
        host: Some("lumo-tv".into()),
        cable: "eth0".into(),
        recorded: Ok(None),
        radio: wireless::Options {
            interface: "mlan0".into(),
            starter: Starter::Itself("/system/bin/wifi".into()),
            settings: "/data/lumo-net".into(),
        },
        time: "pool.ntp.org".into(),
        alone: "/system/original/lumo/current".into(),
    };
    for argument in std::env::args().skip(1) {
        match argument.split_once('=')? {
            ("run", folder) => options.run = folder.into(),
            ("base", folder) => options.base = folder.into(),
            ("settings", folder) => options.radio.settings = folder.into(),
            ("firmware", folder) => {
                options.radio.starter = Starter::Itself(folder.into());
            }
            ("host", name) => options.host = (!name.is_empty()).then(|| name.into()),
            ("cable", name) => options.cable = name.into(),
            ("record", file) => record = file.into(),
            ("radio", name) => options.radio.interface = name.into(),
            ("time", name) => options.time = name.into(),
            ("alone", file) => options.alone = file.into(),
            ("carry", file) => former = Some(file.into()),
            _ => return None,
        }
    }
    // Only root can read it, so this is before `prepare`.
    options.recorded = recorded(&record);
    Some((options, former))
}

/// Keep only the rights for networks. This has to happen before any thread starts.
///
/// The owner's login needs the network. So a fault before the rights are gone costs only this
/// protection, and the program goes on as root.
fn prepare(options: &mut Options) -> Result<()> {
    if let (true, Starter::Itself(firmware)) = (is_root(), &options.radio.starter) {
        let folders = [options.run.as_path(), &options.radio.settings];
        match rights::hand_over(&folders).and_then(|()| Starter::new(firmware)) {
            Ok(helper) => options.radio.starter = helper,
            Err(error) => {
                eprintln!("rights: the network keeps all of them: {error}");
                return Ok(());
            }
        }
        rights::give_up()?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut words = std::env::args_os().skip(1);
    if words.next().is_some_and(|word| word == helper::WORD) {
        let firmware = PathBuf::from(words.next().unwrap_or_default());
        return end(helper::serve(&firmware));
    }
    let Some((mut options, former)) = options() else {
        eprintln!("{HELP}");
        return ExitCode::from(2);
    };
    let done = match former {
        Some(file) => carry(&file, &options.radio.settings).map(|answer| println!("{answer}")),
        None => prepare(&mut options)
            .and_then(|()| Program::new(options))
            .and_then(|mut program| program.run()),
    };
    end(done)
}

fn end(done: Result<()>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
