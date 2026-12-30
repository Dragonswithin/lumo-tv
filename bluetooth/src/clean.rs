// SPDX-License-Identifier: GPL-2.0-or-later
//! A killed central may leave a scan, an initiation or live links in the
//! controller. Keep only numeric HCI handles on private volatile storage.
//! Never restore a handle as a trusted link after the process ends.
use super::{Controller, Host};
use bt_hci::{
    cmd::{
        self, SyncCmd,
        le::{LeCreateConnCancel, LeSetAdvEnable, LeSetScanEnable},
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
    // Interrupts can overtake the last bulk transfer. Remember only
    // completed disconnects of this run, never across a reconnection.
    ended: Vec<u16>,
    expecting: bool,
    cancelling: bool,
    unclaimed: Option<u16>,
    // This role has no access to the central's SMP or ATT channels.
    phone: Option<u16>,
    remaining: usize,
    permit: bool,
    advertising: bool,
    disabling: bool,
    scan: bool,
    starting_scan: bool,
    conflict: Option<u8>,
    serialized: bool,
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
        match fs::symlink_metadata(folder.join("advertising")) {
            Ok(info)
                if info.is_file()
                    && info.uid() == user
                    && info.len() == 0
                    && info.mode() & 0o777 == 0o600 =>
            {
                self.advertising = true
            }
            Ok(_) => return Err(ErrorKind::PermissionDenied.into()),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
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
        self.marker("active")
    }
    fn marker(&self, name: &str) -> io::Result<()> {
        let path = self.volatile.ok_or(ErrorKind::InvalidInput)?.join(name);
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
    pub fn quiet(&self) -> bool {
        self.idle() && !self.expecting && !self.cancelling && !self.advertising
    }
    pub fn finish(&self) -> io::Result<()> {
        if !self.quiet() {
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
            if self.unclaimed == Some(id) {
                self.unclaimed = None;
            }
            if self.phone == Some(id) {
                self.phone = None;
                self.remaining = 0;
            }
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
    pub fn permit_remote(&mut self, on: bool) {
        self.permit = on;
    }
    pub fn can_repeat_beacon(&self) -> bool {
        self.permit && self.advertising && !self.disabling && self.phone.is_none()
    }
    fn stopped(&mut self) -> io::Result<()> {
        if self.advertising
            && let Some(folder) = self.volatile
        {
            fs::remove_file(folder.join("advertising"))?;
        }
        self.advertising = false;
        self.disabling = false;
        Ok(())
    }
    // Record the intention before writing to USB. With the phone off the
    // only allowed advertising command is to stop. The host also sends it
    // when Off comes between its setup commands, before anything has been
    // advertised. Refusing it would end the whole service.
    pub fn advertise(&mut self, bytes: &[u8]) -> io::Result<()> {
        match bytes {
            [6 | 8 | 9, 0x20, ..] if self.permit => Ok(()),
            [10, 0x20, 1, 1] if self.permit => {
                self.marker("advertising")?;
                self.advertising = true;
                self.disabling = false;
                Ok(())
            }
            [10, 0x20, 1, 0] => {
                self.disabling = true;
                Ok(())
            }
            _ => Err(ErrorKind::PermissionDenied.into()),
        }
    }
    fn phone_data(&mut self, flags: u8, bytes: &[u8]) -> bool {
        let Some([lo, hi, data @ ..]) = bytes.get(2..) else {
            return false;
        };
        if u16::from_le_bytes([*lo, *hi]) as usize != data.len() {
            self.remaining = 0;
            return false;
        }
        if flags & 0x30 == 0x10 {
            let left = std::mem::take(&mut self.remaining);
            if data.is_empty() || data.len() > left {
                return false;
            }
            self.remaining = left - data.len();
            return true;
        }
        self.remaining = 0;
        let [lo, hi, cid, 0, body @ ..] = data else {
            return false;
        };
        // ATT has an empty table, SMP always gets Pairing Not Supported.
        // The only other channels are LE signalling and dynamic data. All
        // continuation fragments inherit that decision, including drops.
        let len = u16::from_le_bytes([*lo, *hi]) as usize;
        if !matches!(cid, 4..=6 | 0x40..=0x7f) || len > 247 || body.len() > len {
            return false;
        }
        self.remaining = len - body.len();
        true
    }
    pub fn requested_scan(&mut self, enabled: bool) {
        self.starting_scan = enabled;
    }
    pub fn serialized(&self) -> bool {
        self.serialized
    }
    pub fn active_beacon(&self) -> bool {
        self.advertising
    }
    pub fn active_scan(&self) -> bool {
        self.scan
    }
    pub fn awaiting_phone(&self, handle: u16) -> bool {
        self.permit
            && self.advertising
            && self.phone.is_none()
            && handle <= LAST
            && !self.active.contains(&handle)
            && !self.stale.contains(&handle)
    }
    pub fn belongs_to_input(&self, handle: u16) -> bool {
        self.active.contains(&handle) && self.phone != Some(handle)
    }
    pub fn phone_link(&self) -> bool {
        self.phone.is_some()
    }
    pub fn refused(&mut self, op: u8) -> bool {
        if self.conflict != Some(op) {
            return false;
        }
        self.conflict = None;
        true
    }
    pub fn command(&mut self, op: u16) {
        match op {
            0x200d => self.expecting = true,
            0x200e => self.cancelling = true,
            _ => {}
        }
    }
    pub fn can_connect(&self) -> bool {
        !self.expecting && !self.cancelling && self.unclaimed.is_none() && self.stale.is_empty()
    }
    pub fn claim(&mut self, handle: ConnHandle) -> bool {
        self.unclaimed.take_if(|id| *id == handle.raw()).is_some()
    }
    pub fn abandon(&mut self) {
        // The runner processes radio events before the menu can abort
        // the task. A completed but unclaimed handle is still journaled.
        if let Some(id) = self.unclaimed.take() {
            self.active.retain(|v| *v != id);
            self.stale.push(id);
        }
        // A completed connect can fail our handle check after TrouBLE
        // has already disarmed Cancel. Detach it without waiting for
        // a command that may never be sent.
        self.cancelling |= self.expecting;
    }
    /// Inspect only type, length, status, role and handle. Discard unknown
    /// data without handing a payload to the host parser.
    pub fn accept(&mut self, kind: PacketKind, bytes: &[u8]) -> io::Result<bool> {
        match (kind, bytes) {
            // Connection creation failed, or the controller acknowledged
            // cancellation. A queued cancel alone does not mean it stopped.
            (PacketKind::Event, [0x0f, 4, 1..=255, _, 0x0d, 0x20]) => self.expecting = false,
            (PacketKind::Event, [0x0e, 4, _, 0x0e, 0x20, 0 | 0x0c]) => {
                self.expecting = false;
                self.cancelling = false;
            }
            // Learn only from Command Disallowed on an enable while the
            // other operation is active. All unrelated errors still fail.
            (PacketKind::Event, [0x0e, 4, _, 0x0c, 0x20, 0]) => self.scan = self.starting_scan,
            (PacketKind::Event, [0x0e, 4, _, op @ (0x0a | 0x0c), 0x20, 0x0c])
                if !self.serialized
                    && match op {
                        0x0a => !self.disabling && self.scan,
                        _ => self.starting_scan && self.advertising,
                    } =>
            {
                self.serialized = true;
                self.conflict = Some(*op);
            }
            (PacketKind::Event, [0x0e, 4, _, 10, 0x20, 0 | 0x0c]) if self.disabling => {
                self.stopped()?;
            }
            // The unpaired peripheral never negotiates link encryption
            // and never looks up a central bond on a key request.
            (PacketKind::Event, [0x3e, _, 5, lo, hi, ..])
                if self.phone == Some(u16::from_le_bytes([*lo, *hi])) =>
            {
                let id = u16::from_le_bytes([*lo, *hi]);
                // Move the handle into the detach queue, never duplicate
                // it in the restart journal if the worker dies here.
                self.active.retain(|active| *active != id);
                self.unknown(id)?;
                return Ok(false);
            }
            (PacketKind::Event, [0x3e, n, 1 | 10, 0, lo, hi, role, ..])
                if *n as usize + 2 == bytes.len() =>
            {
                let id = u16::from_le_bytes([*lo, *hi]);
                if id > LAST || self.active.contains(&id) {
                    return Err(ErrorKind::InvalidData.into());
                }
                self.ended.retain(|old| *old != id);
                let wanted = match role {
                    0 => std::mem::take(&mut self.expecting) && !self.cancelling,
                    1 => self.permit && self.advertising && self.phone.is_none(),
                    _ => false,
                };
                if !wanted || self.stale.contains(&id) {
                    self.unknown(id)?;
                    return Ok(false);
                }
                if *role == 0 && self.active.len() >= 3 + usize::from(self.phone.is_some()) {
                    return Err(ErrorKind::InvalidData.into());
                }
                self.active.push(id);
                self.save()?;
                if *role == 1 {
                    // A successful peripheral connection stops legacy advertising.
                    self.phone = Some(id);
                    self.stopped()?;
                } else {
                    self.unclaimed = Some(id);
                }
            }
            // A successful Cancel can also deliver a later LE Connection
            // Complete (Unknown Connection Identifier). TrouBLE finishes
            // Cancel on Command Complete. Don't cancel the next attempt.
            (PacketKind::Event, [0x3e, _, 1 | 10, status, ..])
                if *status == 2 || self.cancelling =>
            {
                return Ok(false);
            }
            (PacketKind::Event, [0x3e, _, 1 | 10, ..]) => self.expecting = false,
            (PacketKind::Event, [5, 4, 0, lo, hi, _]) => {
                let id = u16::from_le_bytes([*lo, *hi]);
                if self.active.contains(&id) || self.stale.contains(&id) {
                    if self.ended.len() == MAX {
                        self.ended.remove(0);
                    }
                    self.ended.push(id);
                }
                self.forget(id)?
            }
            (PacketKind::AclData, [lo, hi, ..]) => {
                let id = u16::from_le_bytes([*lo, *hi]) & 0xfff;
                if !self.active.contains(&id) {
                    // Detaching an already released handle can hit the
                    // next connection to which the controller assigns it.
                    if !self.ended.contains(&id) {
                        self.unknown(id)?;
                    }
                    return Ok(false);
                }
                if self.phone == Some(id) {
                    return Ok(self.phone_data(*hi, bytes));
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
        if links.borrow().advertising {
            ready(LeSetAdvEnable::new(false).exec(controller).await)?;
        }
        // Allow outstanding connection completions to arrive before
        // handing the controller over or releasing it altogether.
        while let Ok(id) = with_timeout(Duration::from_millis(100), next(links)).await {
            remove(controller, links, id).await?;
        }
        Ok(())
    };
    // A radio left scanning when the previous process died can take a
    // second disable before answering. Do not cut that retry short.
    match with_timeout(Duration::from_secs(5), select(read, clean)).await {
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
    fn late_channel_close_after_disconnect_cannot_detach_the_next_phone() {
        let mut links = Links::default();
        links.permit_remote(true);
        let connected = &[62, 5, 1, 0, 4, 0, 1];
        let late = &[4, 32, 8, 0, 4, 0, 5, 0, 7, 1, 0, 0];
        links.advertising = true;
        assert!(links.accept(PacketKind::Event, connected).unwrap());
        links
            .accept(PacketKind::Event, &[5, 4, 0, 4, 0, 19])
            .unwrap();
        assert!(!links.accept(PacketKind::AclData, late).unwrap());
        assert!(links.quiet());
        links.advertising = true;
        assert!(links.accept(PacketKind::Event, connected).unwrap());
        assert!(links.phone_link() && links.ended.is_empty());
        assert!(!links.accept(PacketKind::AclData, &[6, 32, 0, 0]).unwrap());
        assert_eq!(links.stale, [6]);
    }
    #[test]
    fn one_peripheral_never_uses_the_input_devices_security_or_reports() {
        let mut links = Links::default();
        for op in [6, 8, 9] {
            assert!(links.advertise(&[op, 0x20, 1, 0]).is_err());
        }
        assert!(links.advertise(&[10, 0x20, 1, 1]).is_err());
        // Stopping is always allowed, also when nothing has been advertised.
        assert!(links.advertise(&[10, 0x20, 1, 0]).is_ok());
        assert!(!links.advertising);
        let stopped = [14, 4, 1, 10, 32, 0x0c];
        assert!(links.accept(PacketKind::Event, &stopped).unwrap());
        assert!(!links.disabling && links.quiet());
        // Emulate a marked legacy advertisement and a parallel HID initiation.
        links.advertising = true;
        assert!(!links.can_repeat_beacon());
        links.permit_remote(true);
        assert!(links.can_repeat_beacon());
        links.command(0x200d);
        assert!(
            links
                .accept(PacketKind::Event, &[62, 5, 1, 0, 4, 0, 1])
                .unwrap()
        );
        assert!(!links.advertising && links.expecting);
        assert!(!links.can_repeat_beacon());
        for id in 1..=3 {
            links.command(0x200d);
            assert!(
                links
                    .accept(PacketKind::Event, &[62, 5, 1, 0, id, 0, 0])
                    .unwrap()
            );
        }
        for cid in [1, 4, 6, 5, 7, 64] {
            let allowed = matches!(cid, 4..=6 | 64);
            assert!(
                links
                    .accept(PacketKind::AclData, &[4, 32, 4, 0, 1, 0, cid, 0])
                    .unwrap()
                    == allowed
            );
            assert!(
                links
                    .accept(PacketKind::AclData, &[4, 16, 1, 0, 0])
                    .unwrap()
                    == allowed
            );
            assert!(
                !links
                    .accept(PacketKind::AclData, &[4, 16, 1, 0, 0])
                    .unwrap()
            );
            assert!(
                links
                    .accept(PacketKind::AclData, &[1, 32, 4, 0, 1, 0, cid, 0])
                    .unwrap()
            );
        }
        assert!(
            !links
                .accept(PacketKind::Event, &[62, 5, 1, 0, 5, 0, 1])
                .unwrap()
        );
        assert!(!links.accept(PacketKind::Event, &[62, 3, 5, 4, 0]).unwrap());
        assert!(links.stale == [5, 4]);
        assert!(links.active == [1, 2, 3]);
        assert!(
            !links
                .accept(PacketKind::AclData, &[4, 32, 4, 0, 1, 0, 64, 0])
                .unwrap()
        );
    }
    #[test]
    fn alternate_only_after_a_conflicting_enable_was_refused() {
        let mut links = Links::default();
        links.requested_scan(true);
        let scan = [0x0e, 4, 1, 0x0c, 0x20, 0x0c];
        links.accept(PacketKind::Event, &scan).unwrap();
        assert!(!links.serialized());
        links.advertising = true;
        links.accept(PacketKind::Event, &scan).unwrap();
        assert!(links.serialized() && links.refused(0x0c) && !links.refused(0x0c));
        let mut other = Links::default();
        other.requested_scan(true);
        other
            .accept(PacketKind::Event, &[0x0e, 4, 1, 0x0c, 0x20, 0])
            .unwrap();
        assert!(other.active_scan());
        other
            .accept(PacketKind::Event, &[0x0e, 4, 1, 0x0a, 0x20, 0x0c])
            .unwrap();
        assert!(other.serialized() && other.refused(0x0a));
    }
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
    fn a_connection_claim_mismatch_does_not_require_an_unsent_cancel_to_stop() {
        let mut links = Links::default();
        links.command(0x200d);
        assert!(
            links
                .accept(PacketKind::Event, &[62, 5, 1, 0, 7, 0, 0])
                .unwrap()
        );
        assert!(!links.claim(ConnHandle::new(8)));
        links.abandon();
        assert_eq!(links.stale, [7]);
        assert!(!links.quiet() && !links.can_connect());
        links
            .accept(PacketKind::Event, &[5, 4, 0, 7, 0, 19])
            .unwrap();
        assert!(links.quiet() && links.can_connect());
    }
    #[test]
    fn stopping_a_connection_detaches_racing_successes_in_either_order() {
        let event = PacketKind::Event;
        let connected = &[62, 5, 1, 0, 7, 0, 0];
        for before in [false, true] {
            let mut links = Links::default();
            links.command(0x200d);
            if before {
                assert!(links.accept(event, connected).unwrap());
            }
            links.abandon();
            if !before {
                assert!(!links.accept(event, connected).unwrap());
            }
            assert_eq!(links.stale, [7]);
            assert!(!links.belongs_to_input(7));
            links.command(0x200e);
            links.accept(event, &[5, 4, 0, 7, 0, 19]).unwrap();
            assert!(!links.can_connect());
            links.accept(event, &[14, 4, 1, 14, 32, 0]).unwrap();
            assert!(links.can_connect());
            links.command(0x200d);
            assert!(!links.accept(event, &[62, 5, 1, 2, 0, 0, 0]).unwrap());
            assert!(links.accept(event, connected).unwrap());
            assert!(links.claim(ConnHandle::new(7)));
            links.abandon();
            assert!(links.stale.is_empty() && links.belongs_to_input(7));
        }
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
