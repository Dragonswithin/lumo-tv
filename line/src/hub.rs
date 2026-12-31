// SPDX-License-Identifier: GPL-2.0-or-later
//! The optional full-screen input uses the same bounded pages as System settings.
//! Only a page with a ticket belongs to a full-screen visit. System uses the empty
//! page name. No personal device names, credentials or addresses leave the base.

pub const ID: &str = "lumohub";
pub const NAME: &str = "Lumo Hub";
/// Sent once down the existing supervision pipe, only after the socket
/// and library are both ready. No background polling is needed.
pub const READY: &str = "Lumo Hub ready";
/// Only on the run page of an enabled local app.
pub const KEEP_AWAKE: &str = r#"{"keep_awake":true}"#;
pub const ROOT: &str = "watch";
pub const PREFIX: &str = "hub/";
/// The most streaming apps on the first page. All of them have a page of their own.
pub const STREAMING: usize = 12;
/// Twelve locally installed apps, Web apps, streaming apps, Player, Desktop, App Store and Inputs.
pub const PINS: usize = 12 + crate::web::LIMIT + STREAMING + 4;

/// Stable card IDs only. Settings always has its own button.
pub fn card(id: &str) -> bool {
    matches!(id, "tv.player" | crate::desktop::CARD | "store" | "inputs")
        || id.strip_prefix("app.").is_some_and(valid_package)
        || id.strip_prefix("web.").is_some_and(crate::web::valid_id)
}

/// The sockets offered by this TV. Zero marks a list with no visible socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sockets {
    pub retained: u8,
    pub visible: u8,
}

impl Sockets {
    pub fn includes(self, number: u8) -> bool {
        (1..=5).contains(&number) && self.visible & (1 << (number - 1)) != 0
    }

    pub fn id(self, ticket: u64, name: &str) -> String {
        format!("{PREFIX}{ticket}/{}/{}/{name}", self.retained, self.visible)
    }

    pub fn read(id: &str) -> Option<(Self, &str)> {
        let mut parts = id.strip_prefix(PREFIX)?.split('/');
        parts.next()?.parse::<u64>().ok()?;
        let sockets = Self {
            retained: parts.next()?.parse().ok()?,
            visible: parts.next()?.parse().ok()?,
        };
        let name = parts.next()?;
        ((sockets.includes(sockets.retained) || (sockets.visible == 0 && sockets.retained == 0))
            && sockets.visible < 32
            && valid(name)
            && parts.next().is_none())
        .then_some((sockets, name))
    }
}

/// The package name is the only public part of its running page address.
/// Prefix it with "app." to distinguish it from a source or browser app.
pub fn valid_package(id: &str) -> bool {
    (1..=22).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// Public IDs never include page names, positions, titles or addresses.
pub fn program(id: &str) -> bool {
    matches!(id, ID | crate::player::ID)
        || id.strip_prefix("app.").is_some_and(valid_package)
        || id.strip_prefix("web.").is_some_and(crate::web::valid_id)
}

/// Only names from the small page vocabulary may be followed.
pub fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreground_programs_have_public_ids_only() {
        for name in [ID, "lumoplayer", "app.1", "app.hdmi1", "web.photos-2"] {
            assert!(program(name), "{name}");
        }
        for name in [
            "hdmi1",
            "chromecast",
            "app.",
            "app.scores.0.1.2",
            "app.a-b",
            "app.abcdefghijklmnopqrstuvw",
            "web.A",
            "web.http://a",
            // Phones hear that the desktop is open, but can't open it.
            crate::desktop::CARD,
            "run.scores.0.1.2",
            "player.signin",
            "app.K",
        ] {
            assert!(!program(name), "{name}");
        }
    }

    #[test]
    fn only_visits_with_their_retained_socket() {
        let sockets = Sockets {
            retained: 5,
            visible: 17,
        };
        assert_eq!(Sockets::read(&sockets.id(27, ROOT)), Some((sockets, ROOT)));
        let empty = Sockets {
            retained: 0,
            visible: 0,
        };
        assert_eq!(Sockets::read(&empty.id(28, ROOT)), Some((empty, ROOT)));
        for bad in [
            "",
            "x",
            "hub/1/5/3/a",
            "hub/2/0/7/a",
            "hub/2/6/63/a",
            "hub/0/5/17/a/b",
            "hub/0/1/1/",
            "hub/1/1/1/#",
        ] {
            assert_eq!(Sockets::read(bad), None);
        }
    }
}
