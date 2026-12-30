// SPDX-License-Identifier: GPL-2.0-or-later
//! The browser's window as the helper in the desktop knows it. `visit` outside decides when
//! there is one and holds the other end of its line, see `browser::broker`. The helper only
//! starts the program and brings its window to the front.
//!
//! The program gets the helper's environment, which `lumo-desktop` has set for it. If it
//! doesn't start or ends, its end of the socket closes, and that is how `visit` learns it.
use crate::windows;
use std::fs::File;
use std::io::Result;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const PROGRAM: &str = "/usr/local/bin/browser-ui";
/// Its name for the window manager. Qt takes that of the program.
const NAME: &str = "browser-ui";

#[derive(Default)]
pub(crate) struct Window(Option<Child>);

impl Window {
    /// It reads from its standard input and writes to its standard output, and both are
    /// `line`. A window that is still there has lost its other end.
    pub fn open(&mut self, line: File) -> Result<()> {
        self.end();
        let mut command = Command::new(PROGRAM);
        command
            .stdin(Stdio::from(line.try_clone()?))
            .stdout(Stdio::from(line))
            .stderr(Stdio::null());
        self.0 = Some(command.spawn()?);
        Ok(())
    }

    /// Also from the taskbar. False if there is no window, perhaps not yet.
    pub fn show(&self) -> Result<bool> {
        windows::raise(NAME, Duration::from_secs(1))
    }

    fn end(&mut self) {
        if let Some(mut child) = self.0.take() {
            // It may have ended long ago.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.end();
    }
}
