// SPDX-License-Identifier: GPL-2.0-or-later
//! The door for the films in one visit to an app. Lumo Player also brings its posters through one.
//!
//! The browser decodes no film itself. Its page process has two sinks (`web/movie`) that send the
//! compressed film through a socket, in the form of `lumo_line::cast::media`. A `Door` is the
//! base's end of it: a socket in a folder of the base, which the launcher puts into the sandbox of
//! that process alone. A thread takes the connections and hands them on. The main thread decides
//! about each (`Tv::web_may_play`), and the player on the chips' thread reads the film.
//!
//! Only the user of the page process can come in. The socket is gone with the `Door`, and so is the
//! thread. Films that are already on their way end with the browser.
use lumo_base::note;
use lumo_line::server::user_of;
use std::fs::{Permissions, remove_file, set_permissions};
use std::io::{ErrorKind, Result};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{PermissionsExt, chown};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;

/// The user of the page process, see `web/runtime/launch.c`.
pub(super) const PAGE: u32 = 26184;

pub(crate) struct Door {
    path: PathBuf,
    listener: UnixListener,
}

impl Door {
    /// `take` gets every film, and is false once nobody wants one any more.
    pub fn open(
        path: &Path,
        user: u32,
        take: impl Fn(UnixStream) -> bool + Send + 'static,
    ) -> Result<Self> {
        // One of a base that has ended in the middle of a visit.
        match remove_file(path) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let door = Self {
            path: path.into(),
            listener: UnixListener::bind(path)?,
        };
        set_permissions(path, Permissions::from_mode(0o600))?;
        chown(path, Some(user), None)?;
        let listener = door.listener.try_clone()?;
        let wait = move || {
            // It fails when the door is closed.
            while let Ok((film, _)) = listener.accept() {
                match user_of(&film) {
                    Ok(from) if from == user => {
                        if !take(film) {
                            return;
                        }
                    }
                    from => note!("a film from a stranger: {from:?}"),
                }
            }
        };
        thread::Builder::new()
            .name("app films".into())
            .spawn(wait)?;
        Ok(door)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = remove_file(&self.path);
        // SAFETY: The file is open, and the call has no memory. It wakes the thread.
        unsafe { libc::shutdown(self.listener.as_raw_fd(), libc::SHUT_RDWR) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::time::Duration;

    const SOON: Duration = Duration::from_secs(5);

    #[test]
    fn films_come_in_until_the_door_is_closed() {
        let path = std::env::temp_dir().join(format!("lumo-film-{}", std::process::id()));
        // SAFETY: This only reads a number.
        let own = unsafe { libc::geteuid() };
        for _ in 0..2 {
            // What is left of an earlier one is in the way.
            drop(UnixListener::bind(&path));
            let (sender, films) = channel();
            let door = Door::open(&path, own, move |film| sender.send(film).is_ok()).unwrap();
            let rights = path.metadata().unwrap().permissions().mode();
            assert_eq!(rights & 0o777, 0o600);
            for _ in 0..2 {
                let _film = UnixStream::connect(door.path()).unwrap();
                films.recv_timeout(SOON).unwrap();
            }
            drop(door);
            assert!(UnixStream::connect(&path).is_err() && !path.exists());
            let end = films.recv_timeout(SOON).map(drop);
            assert_eq!(end, Err(RecvTimeoutError::Disconnected));
        }
    }

    #[test]
    fn nobody_else_brings_a_film() {
        // SAFETY: This only reads a number.
        let own = unsafe { libc::geteuid() };
        let path = std::env::temp_dir().join(format!("lumo-stranger-{}", std::process::id()));
        let (sender, films) = channel();
        let listener = UnixListener::bind(&path).unwrap();
        drop(listener);
        // Only root can give the socket to somebody else, so the test says who may come.
        let opened = Door::open(&path, own + 1, move |film| sender.send(film).is_ok());
        assert!(opened.is_err());
        assert_eq!(
            films.try_recv().err(),
            Some(std::sync::mpsc::TryRecvError::Disconnected)
        );
    }
}
