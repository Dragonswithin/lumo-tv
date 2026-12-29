// SPDX-License-Identifier: GPL-2.0-or-later
//! Starts the radio: gives its chip the firmware (`chip`) and loads the kernel's drivers.
//!
//! Whoever may load a driver may do everything. The rest of the program reads what strangers
//! send, so it gives that right up (`rights`), and a second process keeps it. That one runs
//! `serve`. It opens no socket and gets no data, only a sign on its standard input that it is
//! time. It answers with one line, which is empty if all went well, and ends with its input.
//!
//! `Starter` is the other side, in the thread of the radio. Without rights to give up, for
//! example on a PC, there is no second process and it does the work itself.
use crate::chip;
use crate::system::load_module;
use std::ffi::CStr;
use std::fs::File;
use std::io::{BufRead, BufReader, Error, ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};

/// The word with which the program starts as the helper.
pub const WORD: &str = "start-radio";

/// The kernel's drivers for the chip, in this order, with their parameters.
const DRIVERS: [(&str, &CStr); 2] = [
    ("/drivers/cfg80211.ko", c""),
    ("/drivers/brcm/bcmdhd.ko", c"iface_name=mlan"),
];

/// The way to a started radio.
pub enum Starter {
    /// With the folder of the firmware.
    Itself(PathBuf),
    Helper(ChildStdin, BufReader<ChildStdout>),
}

impl Starter {
    /// Start the helper. It has the rights of this moment.
    pub fn new(firmware: &Path) -> Result<Self> {
        // By its own path, so that it has the same name in a list of the programs.
        let mut helper = Command::new(std::env::current_exe()?)
            .arg(WORD)
            .arg(firmware)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let ways = helper.stdin.take().zip(helper.stdout.take());
        let (input, output) = ways.ok_or(ErrorKind::BrokenPipe)?;
        Ok(Self::Helper(input, BufReader::new(output)))
    }

    /// Make sure that the chip has its firmware and the kernel its drivers. `BrokenPipe` means that
    /// there is no helper any more.
    pub fn start(&mut self) -> Result<()> {
        match self {
            Self::Itself(firmware) => work(firmware),
            Self::Helper(input, output) => ask(input, output),
        }
    }
}

fn ask(input: &mut impl Write, output: &mut impl BufRead) -> Result<()> {
    input.write_all(b"\n")?;
    let mut line = String::new();
    match output.read_line(&mut line)? {
        0 => Err(ErrorKind::BrokenPipe.into()),
        _ if line.trim().is_empty() => Ok(()),
        _ => Err(Error::other(line.trim().to_owned())),
    }
}

fn work(firmware: &Path) -> Result<()> {
    chip::prepare(firmware)?;
    for (path, parameters) in DRIVERS {
        File::open(path)
            .and_then(|file| load_module(&file, parameters))
            .map_err(|e| Error::new(e.kind(), format!("{path}: {e}")))?;
    }
    Ok(())
}

/// Be the helper, until nobody can ask any more.
pub fn serve(firmware: &Path) -> Result<()> {
    let (input, output) = (std::io::stdin().lock(), std::io::stdout().lock());
    answer(input, output, || work(firmware))
}

fn answer(
    input: impl BufRead,
    mut output: impl Write,
    work: impl Fn() -> Result<()>,
) -> Result<()> {
    for sign in input.bytes() {
        sign?;
        let fault = work().err().map(|e| e.to_string().replace('\n', " "));
        writeln!(output, "{}", fault.unwrap_or_default())?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn each_sign_gets_one_line() {
        let count = Cell::new(0);
        let work = || {
            count.set(count.get() + 1);
            match count.get() {
                2 => Err(Error::other("no chip\nat all")),
                _ => Ok(()),
            }
        };
        let mut output = Vec::new();
        answer(&b"\n\n\n"[..], &mut output, work).unwrap();
        assert_eq!(output, b"\nno chip at all\n\n");

        let mut output = &output[..];
        let mut input = Vec::new();
        assert!(ask(&mut input, &mut output).is_ok());
        let error = ask(&mut input, &mut output).unwrap_err();
        assert_eq!(error.to_string(), "no chip at all");
        assert!(ask(&mut input, &mut output).is_ok());
        // The helper has ended.
        let error = ask(&mut input, &mut output).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BrokenPipe);
        assert_eq!(input, b"\n\n\n\n");
    }
}
