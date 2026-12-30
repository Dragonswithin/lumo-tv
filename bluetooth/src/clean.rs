// SPDX-License-Identifier: GPL-2.0-or-later
//! A killed central may leave a scan, an initiation or live links in the
//! controller. Keep only numeric HCI handles on private volatile storage.
//! Never restore a handle as a trusted link after the process ends.
use super::{Controller, Host};
use bt_hci::{
    cmd::{
        self, SyncCmd,
        le::{LeCreateConnCancel, LeSetScanEnable},
        link_control::Disconnect,
    },
    controller::Controller as _,
    param::{ConnHandle, DisconnectReason, Error as Hci},
    transport::PacketKind,
};
use embassy_futures::select::{Either, select};
use embassy_time::{Duration, with_timeout};
use std::{
    cell::RefCell,
    fs::{self, OpenOptions},
    future::poll_fn,
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    rc::Rc,
    task::Poll,
};
use trouble_host::prelude::{BleHostError, Error};

const MAX: usize = 6;
const LAST: u16 = 0xeff;
const WAIT: Duration = Duration::from_secs(2);
pub type Shared = Rc<RefCell<Links>>;
#[derive(Default)]
pub struct Links {
    active: Vec<u16>,
    stale: Vec<u16>,
    expecting: bool,
    volatile: Option<&'static Path>,
}
impl Links {
    pub fn open(&mut self, folder: &'static Path) -> io::Result<()> {
        let info = folder.metadata()?;
        // SAFETY: process identity only.
        let user = unsafe { libc::geteuid() };
        if user == 0 || info.uid() != user || info.mode() & 0o777 != 0o700 {
            return Err(ErrorKind::PermissionDenied.into());
        }
        self.volatile = Some(folder);
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(folder.join("links"))
        {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let info = file.metadata()?;
        if !info.is_file() || info.uid() != user || info.mode() & 0o777 != 0o600 {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let mut data = Vec::new();
        file.take((MAX * 2 + 1) as u64).read_to_end(&mut data)?;
        self.restore(&data)
    }
    /// Marker lifetime includes even the very first command. A stopped
    /// parent cannot run its Drop handler, but the next Base can see this
    /// file without holding the interface or reading any device data.
    pub fn mark(&self) -> io::Result<()> {
        let path = self.volatile.ok_or(ErrorKind::InvalidInput)?.join("active");
        let marker = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => fs::symlink_metadata(path)?,
            Err(e) => return Err(e),
        };
        if !marker.is_file() || marker.len() != 0 || marker.mode() & 0o777 != 0o600 {
            return Err(ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
    pub fn finish(&self) -> io::Result<()> {
        if !self.idle() || self.expecting {
            return Err(ErrorKind::ConnectionAborted.into());
        }
        fs::remove_file(self.volatile.ok_or(ErrorKind::InvalidInput)?.join("active"))
    }
    fn restore(&mut self, bytes: &[u8]) -> io::Result<()> {
        if bytes.len() > MAX * 2 || !bytes.len().is_multiple_of(2) {
            return Err(ErrorKind::InvalidData.into());
        }
        for &pair in bytes.as_chunks::<2>().0 {
            let id = u16::from_le_bytes(pair);
            if id > LAST || self.stale.contains(&id) {
                return Err(ErrorKind::InvalidData.into());
            }
            self.stale.push(id);
        }
        Ok(())
    }
    fn save(&self) -> io::Result<()> {
        let Some(dir) = self.volatile else {
            return Ok(());
        };
        let remove = |path: &Path| match fs::remove_file(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            reply => reply,
        };
        let final_path = dir.join("links");
        let temp = dir.join("changing");
        remove(&temp)?;
        if self.idle() {
            return remove(&final_path);
        }
        let mut file = OpenOptions::new()
            .write(true)
            .mode(0o600)
            .create_new(true)
            .open(&temp)?;
        for id in self.active.iter().chain(self.stale.iter()) {
            file.write_all(&id.to_le_bytes())?;
        }
        fs::rename(temp, final_path)
    }
    pub fn idle(&self) -> bool {
        self.active.is_empty() && self.stale.is_empty()
    }
    fn forget(&mut self, id: u16) -> io::Result<()> {
        if self.active.contains(&id) || self.stale.contains(&id) {
            self.active.retain(|v| *v != id);
            self.stale.retain(|v| *v != id);
            self.save()?;
        }
        Ok(())
    }
    fn unknown(&mut self, id: u16) -> io::Result<()> {
        if id > LAST {
            return Err(ErrorKind::InvalidData.into());
        }
        if !self.stale.contains(&id) {
            if self.stale.len() + self.active.len() >= MAX {
                return Err(ErrorKind::InvalidData.into());
            }
            self.stale.push(id);
            self.save()?;
        }
        Ok(())
    }
    pub fn command(&mut self, op: u16) {
        if op == 0x200d {
            self.expecting = true;
        }
    }
    /// Inspect only type, length, status, role and handle. Discard unknown
    /// data without handing a payload to the host parser.
    pub fn accept(&mut self, kind: PacketKind, bytes: &[u8]) -> io::Result<bool> {
        match (kind, bytes) {
            // Connection creation failed, or the controller acknowledged
            // cancellation. A queued cancel alone does not mean it stopped.
            (PacketKind::Event, [0x0f, 4, 1..=255, _, 0x0d, 0x20])
            | (PacketKind::Event, [0x0e, 4, _, 0x0e, 0x20, 0 | 0x0c]) => self.expecting = false,
            (PacketKind::Event, [0x3e, n, 1 | 10, 0, lo, hi, role, ..])
                if *n as usize + 2 == bytes.len() =>
            {
                let id = u16::from_le_bytes([*lo, *hi]);
                if id > LAST || self.active.contains(&id) {
                    return Err(ErrorKind::InvalidData.into());
                }
                if *role != 0 || !std::mem::take(&mut self.expecting) || self.stale.contains(&id) {
                    self.unknown(id)?;
                    return Ok(false);
                }
                if self.active.len() >= 3 {
                    return Err(ErrorKind::InvalidData.into());
                }
                self.active.push(id);
                self.save()?;
            }
            (PacketKind::Event, [0x3e, _, 1 | 10, ..]) => self.expecting = false,
            (PacketKind::Event, [5, 4, 0, lo, hi, _]) => {
                self.forget(u16::from_le_bytes([*lo, *hi]))?
            }
            (PacketKind::AclData, [lo, hi, ..]) => {
                let id = u16::from_le_bytes([*lo, *hi]) & 0xfff;
                if !self.active.contains(&id) {
                    self.unknown(id)?;
                    return Ok(false);
                }
            }
            _ => {}
        }
        Ok(true)
    }
}

fn detach(id: u16) -> Disconnect {
    Disconnect::new(
        ConnHandle::new(id),
        DisconnectReason::RemoteUserTerminatedConn,
    )
}
fn ready<T, E>(answer: Result<T, cmd::Error<E>>) -> io::Result<()> {
    match answer {
        Ok(_) | Err(cmd::Error::Hci(Hci::CMD_DISALLOWED)) => Ok(()),
        _ => Err(ErrorKind::ConnectionAborted.into()),
    }
}
async fn drained(links: &Shared, id: u16) {
    poll_fn(|_| {
        if links.borrow().stale.contains(&id) {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
}
async fn next(links: &Shared) -> u16 {
    poll_fn(|_| match links.borrow().stale.first().copied() {
        Some(id) => Poll::Ready(id),
        None => Poll::Pending,
    })
    .await
}
pub async fn before(controller: &Controller, links: &Shared) -> io::Result<()> {
    let read = async {
        let mut bytes = [0; 259];
        loop {
            controller
                .read(&mut bytes)
                .await
                .map_err(|_| ErrorKind::ConnectionAborted)?;
        }
    };
    let clean = async {
        ready(LeSetScanEnable::new(false, false).exec(controller).await)?;
        ready(LeCreateConnCancel::new().exec(controller).await)?;
        // Allow outstanding connection completions to arrive before
        // handing the controller over or releasing it altogether.
        while let Ok(id) = with_timeout(Duration::from_millis(100), next(links)).await {
            remove(controller, links, id).await?;
        }
        Ok(())
    };
    match with_timeout(WAIT, select(read, clean)).await {
        Ok(Either::First(r) | Either::Second(r)) => r,
        Err(_) => Err(ErrorKind::TimedOut.into()),
    }
}

async fn remove(controller: &Controller, links: &Shared, id: u16) -> io::Result<()> {
    match detach(id).exec(controller).await {
        Ok(()) => drained(links, id).await,
        Err(cmd::Error::Hci(Hci::UNKNOWN_CONN_IDENTIFIER)) => links.borrow_mut().forget(id)?,
        _ => return Err(ErrorKind::ConnectionAborted.into()),
    }
    Ok(())
}

pub async fn listen(controller: &Controller, links: &Shared) -> io::Result<()> {
    loop {
        let id = next(links).await;
        with_timeout(WAIT, remove(controller, links, id))
            .await
            .map_err(|_| ErrorKind::TimedOut)??;
    }
}

pub async fn during(stack: &Host<'_>, links: &Shared) -> io::Result<()> {
    loop {
        let id = next(links).await;
        let response = async {
            match stack.command(detach(id)).await {
                Ok(()) => drained(links, id).await,
                Err(BleHostError::BleHost(Error::Hci(Hci::UNKNOWN_CONN_IDENTIFIER))) => {
                    links.borrow_mut().forget(id)?
                }
                _ => return Err(io::Error::from(ErrorKind::ConnectionAborted)),
            }
            Ok(())
        };
        with_timeout(WAIT, response)
            .await
            .map_err(|_| ErrorKind::TimedOut)??;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restarting_only_restores_untrusted_numeric_handles() {
        let mut links = Links::default();
        assert!(links.restore(&[0]).is_err());
        assert!(links.restore(&[0, 15]).is_err());
        links.restore(&[1, 0]).unwrap();
        assert!(!links.accept(PacketKind::AclData, &[1, 0, 0, 0]).unwrap());
        assert!(!links.accept(PacketKind::AclData, &[2, 32, 0, 0]).unwrap());
        assert_eq!(links.stale.len(), 2);
        for n in [1, 2] {
            assert!(
                links
                    .accept(PacketKind::Event, &[5, 4, 0, n, 0, 19])
                    .unwrap()
            );
        }
        assert!(links.idle());
        links.command(0x200d);
        assert!(
            links
                .accept(PacketKind::Event, &[62, 5, 1, 0, 7, 0, 0])
                .unwrap()
        );
        assert!(links.accept(PacketKind::AclData, &[7, 32, 0, 0]).unwrap());
        assert!(
            links
                .accept(PacketKind::Event, &[5, 4, 0, 7, 0, 19])
                .unwrap()
        );
        assert!(links.idle());
    }
    #[test]
    fn cancel_requires_the_controller_to_acknowledge_it() {
        let mut links = Links::default();
        links.command(0x200d);
        links.command(0x200e);
        assert!(links.expecting);
        links
            .accept(PacketKind::Event, &[0x0e, 4, 1, 0x0e, 0x20, 0])
            .unwrap();
        assert!(!links.expecting);
        links.command(0x200d);
        links
            .accept(PacketKind::Event, &[0x0f, 4, 0x0c, 1, 0x0d, 0x20])
            .unwrap();
        assert!(!links.expecting);
    }
    #[test]
    fn disallowed_is_a_valid_reply_only_for_an_idle_setup_command() {
        assert!(ready::<(), ()>(Err(cmd::Error::Hci(Hci::CMD_DISALLOWED))).is_ok());
        assert!(ready::<(), ()>(Err(cmd::Error::Hci(Hci::HARDWARE_FAILURE))).is_err());
    }
}
