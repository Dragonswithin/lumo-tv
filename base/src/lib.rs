// SPDX-License-Identifier: GPL-2.0-or-later
//! The ground that Lumo TV stands on.
//!
//! The M60-D1 always starts its signed part: the loader, Linux, `init`, the drivers
//! and the firmware of the picture and sound processors. Everything after that is
//! Lumo's. This crate talks to the drivers directly and loads no library of the TV's
//! maker. It has one module per chip or driver:
//!
//! - `amplifier`: the amplifier of the TV's own speakers. It is on the `bus`.
//! - `arrival`: when the picture processor needs a new start for a signal.
//! - `controller`: the power controller, which switches the TV off without a sign of
//!   life, and which reports the keys of the remote control.
//! - `cable`: whether the cable of the chosen socket carries full color.
//! - `cec`: the words that the TV and the devices at its sockets say to each other.
//! - `chip`: calls to the picture processor and to the sound and video processor.
//! - `chips`: both chips of the picture's way together.
//! - `clients`: the socket over which the other programs of Lumo ask and give orders.
//! - `clock`: the clock of the system, and what the clocks of a place show at any moment.
//! - `parts`: starts these programs and keeps them running.
//! - `guest`: asks them for the pages that they have for the menu.
//! - `converter`: the chip in front of the panel. It chooses between the picture of
//!   the main chip and HDMI-5, and it can cover the screen. It is on the `bus`.
//! - `devices`: who may open the files of the drivers and read the TV's private keys.
//! - `edid`: what the HDMI sockets tell a connected device.
//! - `factory`: what the factory left on this one TV, such as its measured white.
//! - `fit`: how large a picture is on the screen, and where.
//! - `format`: the formats in which sound comes through a cable.
//! - `hid`: local USB keyboards and pointing devices.
//! - `input`: the sockets and the way of their picture to the panel.
//! - `keyboard`: a keyboard on the screen, and what the keys do with it.
//! - `keys`: the names of the keys that the controller reports.
//! - `layer`: the screen layer that Lumo draws on.
//! - `light`: the sensor for the light in the room.
//! - `link`: the line from the picture processor to the converter.
//! - `lock`: the PIN before a locked input.
//! - `look`: the picture settings.
//! - `memory`: the memory that the main processor shares with the other two.
//! - `menu`: the pages of the menu and what the keys do on them.
//! - `panel`: what covers the picture, and the light and the power of the panel.
//! - `picture`: the way of the picture from a socket to the panel.
//! - `player`: which of these devices gets a key, and what they hear about the TV.
//! - `pulse`: whether the converter is still the one that Lumo has set up.
//! - `qr`: the squares of the code for a first pairing over Bluetooth. No release has it.
//! - `registers`: the few registers of the main chip that no driver covers.
//! - `reset`: makes the TV as new for the next person.
//! - `retimer`: the chip behind HDMI-1, and what helps when it hangs.
//! - `silent`: what a plugged device gets that sends nothing.
//! - `screen`: what a person can see of the state.
//! - `settings`: what a person can set, by the names of the TV's network interface.
//! - `setup`: the start of the two picture chips.
//! - `signal`: the size and the rate of the picture that a device sends.
//! - `socket_colors`: what the device on HDMI-5 says about its colors.
//! - `sound`: the way of the sound from a socket to the speakers and the other outputs.
//! - `sound_bar`: when a sound bar on HDMI-1 takes the place of the speakers.
//! - `store`: what Lumo remembers over standby and a power cut.
//! - `tone`: how the sound has to be, and what each setting means for the chips.
//! - `tv`: what the TV is doing and what each key changes about it.
//! - `wiring`: the plan by which the audio processor is wired.
//!
//! `view` is everything that Lumo shows before there is any app. It draws on a `canvas` in
//! ordinary memory, with the letters of `text`, the drawings of `shape` and the movements
//! of `motion`. A canvas keeps its pixels in a `raster`, and `color` mixes them. `layer`
//! brings the changed parts, see `area`, to the screen, and `frames` writes them into its
//! memory. When they are large, `crew` puts all processors to work. A page that takes the place
//! of another one comes in with `slide`, which moves the screen and writes nothing again. `pace`
//! keeps the pictures of a movement in step with the panel, whose clock `refresh` knows.
//!
//! `driver` holds the only system calls that these modules share. Above them stand
//! `worker`, the thread that talks to the chips, `guard`, which restarts the program
//! after a fault, and `log`.
pub mod amplifier;
pub mod area;
pub mod arrival;
pub mod bus;
pub mod cable;
pub mod canvas;
pub mod cec;
pub mod chip;
pub mod chips;
pub mod clients;
pub mod clock;
pub mod color;
pub mod controller;
pub mod converter;
pub mod crew;
pub mod devices;
pub mod dolby;
pub mod driver;
pub mod edid;
pub mod factory;
pub mod fit;
pub mod format;
pub mod frames;
mod graphics;
pub mod guard;
pub mod guest;
pub mod hid;
pub mod input;
pub mod keyboard;
pub mod keys;
pub mod language;
pub mod layer;
pub mod light;
pub mod link;
pub mod lock;
pub mod log;
pub mod look;
mod media;
pub mod memory;
pub mod menu;
pub mod motion;
pub mod pace;
pub mod panel;
pub mod parts;
pub mod picture;
pub mod player;
pub mod pulse;
#[cfg(feature = "bluetooth-setup")]
mod qr;
#[cfg(test)]
mod random_use;
pub mod raster;
mod refresh;
pub mod registers;
pub mod reset;
pub mod restart;
pub mod retimer;
pub mod screen;
pub mod settings;
pub mod setup;
pub mod shape;
pub mod shield;
pub mod signal;
pub mod silent;
pub mod slide;
pub mod socket_colors;
pub mod sound;
pub mod sound_bar;
pub mod store;
pub mod text;
pub mod tone;
pub mod tv;
pub mod view;
pub mod wiring;
pub mod worker;

/// The size of the screen that Lumo draws, in pixels. The converter scales it to the
/// panel.
pub const WIDTH: usize = 1920;
pub const HEIGHT: usize = 1080;
