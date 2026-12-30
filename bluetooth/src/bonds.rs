// SPDX-License-Identifier: GPL-2.0-or-later
//! The service's private, atomic bond records. The library owns all
//! security decisions. Presence, expiry and removal are different things.
use bt_hci::param::{AddrKind, BdAddr};
use lumo_line::radio::{Kind, SAVED};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use trouble_host::prelude::*;

pub struct Saved {
    pub info: BondInformation,
    pub kind: Kind,
    pub name: String,
    pub alias: String,
    losses: u8,
    attempts: [u64; 3],
}
impl Saved {
    pub fn new(info: BondInformation, kind: Kind, name: String) -> Self {
        Self {
            info,
            kind,
            name,
            alias: String::new(),
            losses: 0,
            attempts: [0; 3],
        }
    }
    pub fn label(&self) -> &str {
        if self.alias.is_empty() {
            &self.name
        } else {
            &self.alias
        }
    }
    pub fn rejected(&self) -> bool {
        self.losses == 2
    }
    /// A single failed connection is not enough evidence to strand a
    /// device. Count only explicit losses on consecutive connections.
    pub fn lost_key(&mut self, lost: bool) -> bool {
        let previous = self.losses;
        self.losses = if lost { (previous + 1).min(2) } else { 0 };
        self.losses != previous
    }
    pub fn available(&self, now: u64) -> bool {
        // Sliding one-minute limit, also after a service restart. An
        // earlier uptime means another boot, never a lost pairing.
        let oldest = self.attempts[0];
        let last = self.attempts[2];
        !self.rejected()
            && (last == 0
                || last > now
                || now - last >= 1_000 && (oldest == 0 || now.saturating_sub(oldest) >= 60_000))
    }
    pub fn attempted(&mut self, now: u64) {
        if self.attempts[2] > now {
            self.attempts = [0; 3];
        }
        self.attempts.rotate_left(1);
        self.attempts[2] = now;
    }
    fn bytes(&self) -> Vec<u8> {
        let mut out = b"LE02".to_vec();
        let bond = &self.info;
        let id = bond.identity;
        out.extend([self.kind as u8, self.losses, id.addr.kind.as_raw() & 1]);
        out.extend(id.addr.addr.raw());
        out.extend(id.irk.map_or([0; 16], |irk| irk.to_le_bytes()));
        out.extend(bond.ltk.to_le_bytes());
        out.push(bond.security_level.authenticated() as u8);
        out.extend(bond.ediv.to_le_bytes());
        out.extend(bond.rand);
        out.push(bond.encryption_key_len);
        for when in self.attempts {
            out.extend(when.to_le_bytes());
        }
        out.extend([self.name.len() as u8, self.alias.len() as u8]);
        out.extend(self.name.as_bytes());
        out.extend(self.alias.as_bytes());
        out
    }

    fn read(mut data: &[u8]) -> Option<Self> {
        fn part<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
            let (field, rest) = bytes.split_first_chunk()?;
            *bytes = rest;
            Some(*field)
        }
        let first = data.starts_with(b"LE01");
        data = data.strip_prefix(if first { b"LE01" } else { b"LE02" })?;
        let [kind, losses, address] = part(&mut data)?;
        let kind = match kind {
            0 => Kind::Keyboard,
            1 => Kind::Mouse,
            2 => Kind::Controller,
            3 => Kind::Remote,
            _ => return None,
        };
        let address = match address {
            0 => AddrKind::PUBLIC,
            1 => AddrKind::RANDOM,
            _ => return None,
        };
        let identity = Identity {
            addr: Address::new(address, BdAddr::new(part(&mut data)?)),
            irk: IdentityResolvingKey::from_le_bytes(part(&mut data)?),
        };
        let ltk = LongTermKey::from_le_bytes(part(&mut data)?);
        let level = match part(&mut data)? {
            [0] => SecurityLevel::Encrypted,
            [1] => SecurityLevel::EncryptedAuthenticated,
            _ => return None,
        };
        let mut info = BondInformation::new(identity, ltk, level, true);
        info.ediv = u16::from_le_bytes(part(&mut data)?);
        info.rand = part(&mut data)?;
        [info.encryption_key_len] = part(&mut data)?;
        let mut attempts = [0; 3];
        for when in &mut attempts {
            *when = u64::from_le_bytes(part(&mut data)?);
        }
        let (name, alias) = if first {
            (data, &[][..])
        } else {
            let [n, m] = part(&mut data)?;
            let (name, rest) = data.split_at_checked(n.into())?;
            if rest.len() != m as usize {
                return None;
            }
            (name, rest)
        };
        let name = std::str::from_utf8(name).ok()?;
        let alias = std::str::from_utf8(alias).ok()?;
        if name.chars().count() > 48
            || name.chars().any(char::is_control)
            || !attempts.is_sorted()
            || lumo_line::radio::label(alias) != alias
            || losses > 2
            || info.encryption_key_len != 16
        {
            return None;
        }
        Some(Self {
            kind,
            name: name.into(),
            info,
            alias: alias.into(),
            losses: if first { 0 } else { losses },
            attempts,
        })
    }
}
pub fn uptime() -> io::Result<u64> {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the kernel fills just this timespec.
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut now) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((now.tv_sec as u64) * 1000 + now.tv_nsec as u64 / 1_000_000 + 1)
}

fn private(name: &str, owner: u32) -> io::Result<Option<Vec<u8>>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(name)
    {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        got => got?,
    };
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != owner || meta.mode() & 0o077 != 0 || meta.len() > 512 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let mut data = Vec::new();
    file.take(513).read_to_end(&mut data)?;
    Ok(Some(data))
}
fn store(name: &str, data: &[u8]) -> io::Result<()> {
    let temp = "incoming";
    match fs::remove_file(temp) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(temp)?;
    file.write_all(data)?;
    file.sync_all()?;
    fs::rename(temp, name)?;
    Ok(())
}
// Keep a private static random LE address so bonded devices recognise this
// central after a restart. Its low 46 bits must contain both zero and one.
pub fn address() -> io::Result<Address> {
    fn valid(bytes: &[u8; 6]) -> bool {
        bytes[5] & 0xc0 == 0xc0 && *bytes != [0xff; 6] && *bytes != [0, 0, 0, 0, 0, 0xc0]
    }
    // SAFETY: identity query only.
    if let Some(data) = private("identity", unsafe { libc::geteuid() })? {
        let bytes = data.try_into().map_err(|_| ErrorKind::InvalidData)?;
        if !valid(&bytes) {
            return Err(ErrorKind::InvalidData.into());
        }
        return Ok(Address::random(bytes));
    }
    let mut source = File::open("/dev/urandom")?;
    let mut bytes = [0; 6];
    loop {
        source.read_exact(&mut bytes)?;
        bytes[5] |= 0xc0;
        if valid(&bytes) {
            break;
        }
    }
    store("identity", &bytes)?;
    File::open(".")?.sync_all()?;
    Ok(Address::random(bytes))
}
pub fn load() -> io::Result<[Option<Saved>; SAVED]> {
    // SAFETY: a read of the calling process identity only.
    let owner = unsafe { libc::geteuid() };
    let home = fs::metadata(".")?;
    if owner == 0 || home.uid() != owner || home.mode() & 0o077 != 0 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let mut saved = [const { None }; SAVED];
    for (i, slot) in saved.iter_mut().enumerate() {
        let Some(data) = private(&format!("bond-{i}"), owner)? else {
            continue;
        };
        *slot = Some(Saved::read(&data).ok_or(ErrorKind::InvalidData)?);
    }
    Ok(saved)
}

pub fn save(i: usize, bond: Option<&Saved>) -> io::Result<()> {
    let name = format!("bond-{i}");
    if let Some(bond) = bond {
        store(&name, &bond.bytes())?;
    } else {
        fs::remove_file(name)?;
    }
    File::open(".")?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn absence_does_not_forget_a_bond_or_reset_a_recent_limit() {
        let mut bytes = [0u8; 16];
        File::open("/dev/urandom")
            .unwrap()
            .read_exact(&mut bytes)
            .unwrap();
        let info = BondInformation::new(
            Address::random([0, 0, 0, 0, 0, 0xc0]).into(),
            LongTermKey::from_le_bytes(bytes),
            SecurityLevel::Encrypted,
            true,
        );
        let mut entry = Saved::new(info, Kind::Controller, "Lab".into());
        for when in [1, 5000, 9000] {
            assert!(entry.available(when));
            entry.attempted(when);
        }
        let data = entry.bytes();
        for n in 0..data.len() - 3 {
            assert!(Saved::read(&data[..n]).is_none());
        }
        let mut entry = Saved::read(&data).unwrap();
        assert!(!entry.available(60000));
        assert!(entry.available(60001));
        entry.attempted(60001);
        assert!(!entry.available(62000));
        assert!(entry.available(7 * 86400 * 1000));
        assert!(entry.lost_key(true));
        assert!(!entry.rejected());
        assert!(entry.lost_key(false));
        entry.alias = "Second controller".into();
        assert!(entry.lost_key(true));
        let mut entry = Saved::read(&entry.bytes()).unwrap();
        assert!(!entry.rejected() && entry.label() == "Second controller");
        entry.alias.clear();
        assert!(entry.label() == "Lab");
        assert!(entry.lost_key(true) && entry.rejected());
        assert!(
            !Saved::read(&entry.bytes())
                .unwrap()
                .available(7 * 86400 * 1000)
        );
    }
}
