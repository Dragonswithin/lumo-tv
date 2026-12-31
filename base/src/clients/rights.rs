// SPDX-License-Identifier: GPL-2.0-or-later
//! Which orders each program of Lumo can give to this one.
//!
//! This program is root, because it maps the chip's registers and memory, and a driver that does so
//! opens the whole TV. The programs that hear strangers are not root. That would be worth little if
//! they could have everything done here. So each one gets the orders that its own work needs, and a
//! fault in `lumo-net` cannot press a key or make the TV as new.
//!
//! The kernel says who is at the other end, see `lumo_line::server::News::user`. A program that
//! is not in `PROGRAMS` gets nothing, even if it is in the group that can open the socket.
use crate::tv::order_of;

/// `lumo-phone` does for a person whatever they could do in front of the TV. The clock comes from
/// `lumo-net`, and the rest is for the owner's tools and `lumo-cast`, which are root here.
pub const PHONE: u32 = 7345;
const FOR_PHONES: &[&str] = &[
    "state",
    "settings",
    "screen",
    "apps",
    "app",
    "set",
    "do",
    "press",
    "hold",
    "release",
    "type",
    "pin",
    "say",
    "transport",
    "library",
    "library-job",
    "bluetooth-remote",
    "volume-target",
    "pointer",
    "keyboard",
    #[cfg(feature = "bluetooth-setup")]
    "phone-setup",
];
/// `lumo-net` brings the time, and says why the TV is not in a network.
pub const NET: u32 = 7347;
const FOR_NET: &[&str] = &["time", "say"];

/// The number of each program as a user, and its orders.
const PROGRAMS: [(u32, &[&str]); 2] = [(PHONE, FOR_PHONES), (NET, FOR_NET)];

/// Whether the program with this user can give the order in this line. `own` is the user of this
/// program, who can do everything.
pub fn may(user: Option<u32>, own: u32, line: &str) -> bool {
    let Some(user) = user else {
        return false;
    };
    let mut programs = PROGRAMS.iter();
    user == own
        || programs
            .find(|(known, _)| *known == user)
            .zip(order_of(line))
            .is_some_and(|((_, orders), order)| orders.contains(&order.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: u32 = 0;

    fn orders(user: u32) -> Vec<&'static str> {
        let all = [
            "state",
            "settings",
            "screen",
            "apps",
            "transport",
            "library",
            "library-job",
            "bluetooth-remote",
            "volume-target",
            "pointer",
            "keyboard",
            "web",
            "graphics",
            "focus",
            "quick-connect",
            "input",
            "app",
            "set",
            "do",
            "time",
            "press",
            "hold",
            "release",
            "pin",
            "type",
            "say",
            lumo_start::restart::UPDATE,
            "receiver",
            "casting",
        ];
        let line = |order: &&str| format!("{{\"order\":\"{order}\"}}");
        let may = |order: &&str| may(Some(user), ROOT, &line(order));
        all.into_iter().filter(may).collect()
    }

    #[test]
    fn each_program_has_only_its_own_orders() {
        for counts in [
            r#"{"order":"input-counts"}"#,
            r#"{"order":"pointer-counts"}"#,
            r#"{"order":"owner-trial-v1"}"#,
        ] {
            assert!(may(Some(ROOT), ROOT, counts));
            assert!(!may(Some(PHONE), ROOT, counts));
            assert!(!may(Some(NET), ROOT, counts));
        }
        assert_eq!(orders(ROOT).len(), 29);
        assert!(!orders(PHONE).contains(&lumo_start::restart::UPDATE));
        assert_eq!(orders(NET), ["time", "say"]);
        let phone = orders(PHONE);
        assert!(phone.contains(&"transport"));
        assert!(phone.contains(&"library"));
        assert!(phone.contains(&"library-job"));
        assert!(phone.contains(&"pointer"));
        assert!(phone.contains(&"keyboard"));
        assert!(phone.contains(&"volume-target"));
        let setup = usize::from(cfg!(feature = "bluetooth-setup"));
        assert_eq!(phone.len() + setup, FOR_PHONES.len());
        for other in ["time", "receiver", "casting", "quick-connect"] {
            assert!(!phone.contains(&other), "{other}");
        }
        // Hub, the receiver of Google and everybody else.
        for user in [1000, 7346, 7300, u32::MAX] {
            assert!(orders(user).is_empty(), "{user}");
        }
        assert!(!may(None, ROOT, r#"{"order":"say"}"#));
    }

    /// The first pairing over Bluetooth belongs to Phone Control, and a release does not know it.
    #[test]
    fn only_phone_control_reports_a_setup_and_only_where_it_is_built_in() {
        let order = r#"{"order":"phone-setup","ticket":"1"}"#;
        assert_eq!(
            may(Some(PHONE), ROOT, order),
            cfg!(feature = "bluetooth-setup")
        );
        assert!(!may(Some(NET), ROOT, order) && !may(Some(7300), ROOT, order));
    }

    #[test]
    fn nobody_hides_an_order_behind_another_one() {
        let may = |line| may(Some(NET), ROOT, line);
        assert!(may(r#"{"text":"a","order":"say"}"#));
        for line in [
            r#"{"order":"press","key":"menu","order":"say"}"#,
            r#"{"order":7,"order":"say"}"#,
            r#"{"order":"Say"}"#,
            r#"{"order":"say""#,
            "",
        ] {
            assert!(!may(line), "{line}");
        }
        // The first one counts here, as it does for `Tv::answer`.
        assert!(may(r#"{"order":"say","order":"press","key":"menu"}"#));
    }
}
