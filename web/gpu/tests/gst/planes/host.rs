// SPDX-License-Identifier: GPL-2.0-or-later
// Included only in graphics/tests.rs of the host copy. Use its real
// presenter channels, a regular file for scanout and typed driver requests.
use super::*;
use crate::area::Area;
use crate::canvas::Canvas;
use crate::layer::{DEVICE, Layer, dual};
use crate::mock::calls;
use lumo_line::graphics::{FRAME, MEMORY};
use std::fs::{self, File};
use std::os::unix::fs::FileExt;

const DIR: &str = concat!(env!("TMPDIR"), "/audioguest/control");
const INK: u32 = 0xff335577;

fn card(n: u8) {
    fs::write(format!("{DIR}/card"), format!("{n}\n")).unwrap();
}

fn state() -> String {
    fs::read_to_string(format!("{DIR}/state"))
        .unwrap()
        .trim()
        .into()
}

fn pixel(file: &File, address: u32, x: u32, y: u32) -> u32 {
    let mut bytes = [0; 4];
    file.read_exact_at(&mut bytes, u64::from(address - MEMORY + 4 * (y * 1920 + x)))
        .unwrap();
    u32::from_le_bytes(bytes)
}

fn exchange(layer: u32) -> u32 {
    let events = calls();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, 0x4633);
    assert_eq!(events[0].1[0], layer);
    events[0].1[1]
}
