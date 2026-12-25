// SPDX-License-Identifier: GPL-2.0-or-later
//! One line at a time into the kernel's log, where the locked system also writes.
//!
//! Nothing else would keep a message of a program that `init` starts. The log is in
//! memory and has a fixed size, so it can never fill up the TV.
use std::fmt::Arguments;
use std::fs::OpenOptions;
use std::io::Write;

/// Write a line. Use it through `note!`.
pub fn write(text: Arguments) {
    // One write makes one entry. Its level keeps it away from the serial line, which is so
    // slow that it would hold this program up.
    let line = format!("<6>lumo: {text}\n");
    let log = OpenOptions::new().write(true).open("/dev/kmsg");
    if log
        .and_then(|mut log| log.write_all(line.as_bytes()))
        .is_err()
    {
        eprint!("{line}");
    }
}

/// If a mistake in the program ends it from now on, write down what and where it was.
pub fn write_mistakes() {
    std::panic::set_hook(Box::new(|mistake| {
        write(format_args!("{}", mistake.to_string().replace('\n', " ")));
    }));
}

/// Write a line into the log, with the form of `println!`.
#[macro_export]
macro_rules! note {
    ($($text:tt)*) => { $crate::log::write(format_args!($($text)*)) };
}
