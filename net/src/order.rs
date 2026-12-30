// SPDX-License-Identifier: GPL-2.0-or-later
//! The language of the socket: what other programs can ask for and what they hear.
//!
//! Each line is one JSON object. These are the orders:
//!
//! - `{"order":"state"}` asks for the state, with a new value for the signal.
//! - `{"order":"scan"}` looks for radio networks.
//! - `{"order":"join","name":"Home","passphrase":"...","hidden":true}` joins a network and
//!   remembers it if that works. Without `passphrase` the TV uses what it knows, or takes
//!   the network for an open one. 64 hexadecimal digits are the key itself. `hidden` is
//!   for a network that does not tell its name.
//! - `{"order":"forget","name":"Home"}` forgets a network and leaves it.
//! - `{"order":"on"}` and `{"order":"off"}` switch the radio.
//! - `{"order":"test"}` finds out how far the TV gets: to the router, to a name server, to
//!   the internet. The state has the result, see `way`.
//! - `{"order":"fix","medium":"cable","address":"192.0.2.50/24","router":"192.0.2.1",
//!   "names":"192.0.2.1 198.51.100.9"}` gives the TV a fixed address in the network at the
//!   cable, or in that of the `radio`. `names` can be left out, see `fixed`. The TV first
//!   finds out whether it can have the address, which takes two seconds.
//! - `{"order":"automatic","medium":"cable"}` leaves the address to that network again.
//! - `{"order":"users"}` asks whether the rules for the users of Lumo Desktop are in force, see
//!   `going`. Its relays and its search for names may start only after a yes. No answer is a no.
//!   Only root may ask, because the kernel gets all rules once more for it.
//!
//! A new address can cut off whoever has ordered it. So the answers to the last two come a
//! second before the TV begins to change it.
//!
//! Each order ends with `{"done":"join"}` or `{"failed":"join","why":"wrong passphrase"}`
//! for the client that gave it. If a client has left before its `join` fails, the screen of
//! the TV says why, because a person has ordered it on a phone. All clients hear the
//! following:
//!
//! - `{"state":{...}}` at the beginning and after each change. `State` and `program`
//!   describe the parts.
//! - `{"networks":[...]}` after each search, and at the beginning if there was one. Each
//!   network has `name`, `signal` in dBm, `frequency` in MHz, `security` (`open`,
//!   `passphrase` or `other`) and `known`.
//!
//! A name that is no clean text has the form of `json::show_name`.
//!
//! The base has two more orders for the menu of the TV, see `lumo_line::page` and `menu`.
use crate::fixed::Fixed;
use crate::link::Hardware;
use crate::network::{Network, Security};
use crate::ports::Medium;
use lumo_line::json::{self, Value, read_name, show_name};
use std::cmp::Reverse;
use std::fmt;

/// It has no `Debug`, because a passphrase must never be printed.
#[derive(PartialEq, Eq)]
pub enum Order {
    State,
    Scan,
    Join {
        name: Vec<u8>,
        passphrase: Option<String>,
        hidden: bool,
    },
    Forget(Vec<u8>),
    Switch(bool),
    Test,
    Fix(Medium, Fixed),
    Automatic(Medium),
    Users,
}

impl Order {
    /// Read a line of a client. `None` if it is no order.
    pub fn read(line: &str) -> Option<Self> {
        let mut fields = json::read(line)?;
        let mut field = |name: &str| {
            let place = fields.iter().position(|(n, _)| n == name)?;
            Some(fields.swap_remove(place).1)
        };
        let Some(Value::Text(order)) = field("order") else {
            return None;
        };
        if let word @ ("fix" | "automatic") = order.as_str() {
            let Some(Value::Text(medium)) = field("medium") else {
                return None;
            };
            let medium = Medium::read(&medium)?;
            return Some(match word {
                "fix" => Self::Fix(medium, Fixed::read(field)?),
                _ => Self::Automatic(medium),
            });
        }
        let mut name = || match field("name") {
            Some(Value::Text(name)) => read_name(&name),
            _ => None,
        };
        Some(match order.as_str() {
            "state" => Self::State,
            "scan" => Self::Scan,
            "join" => Self::Join {
                name: name()?,
                passphrase: match field("passphrase") {
                    Some(Value::Text(passphrase)) => Some(passphrase),
                    None | Some(Value::Nothing) => None,
                    Some(_) => return None,
                },
                hidden: field("hidden") == Some(true.into()),
            },
            "forget" => Self::Forget(name()?),
            "on" => Self::Switch(true),
            "off" => Self::Switch(false),
            "test" => Self::Test,
            "users" => Self::Users,
            _ => return None,
        })
    }

    /// Whether a program of this user may give the order. The socket lets in only root and the
    /// programs of Lumo.
    pub fn is_for(&self, user: Option<u32>) -> bool {
        const ROOT: u32 = 0;
        *self != Self::Users || user == Some(ROOT)
    }

    pub fn word(&self) -> &'static str {
        match self {
            Self::State => "state",
            Self::Scan => "scan",
            Self::Join { .. } => "join",
            Self::Forget(_) => "forget",
            Self::Switch(true) => "on",
            Self::Switch(false) => "off",
            Self::Test => "test",
            Self::Fix(..) => "fix",
            Self::Automatic(_) => "automatic",
            Self::Users => "users",
        }
    }
}

/// Why an order has failed or the TV is not in a network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// There is no radio, or it is switched off.
    NoRadio,
    /// The TV has no address in any network, or there is no network where it is to have one.
    NoNetwork,
    /// Another device has the address.
    Taken,
    /// Nobody has the address of the router.
    NoRouter,
    NotFound,
    /// The network is there, but protected in another way than expected.
    Protection,
    /// Most likely.
    WrongPassphrase,
    /// The access point has refused the TV or sent it away, with a number of the standard.
    Refused(u16),
    NoAnswer,
    /// The access point says two different things about its protection.
    Contradiction,
    /// Something else has come in between: another order, or another network.
    Replaced,
    /// Something else, in words.
    Other(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::NoRadio => f.write_str("no radio"),
            Self::NoNetwork => f.write_str("no network"),
            Self::Taken => f.write_str("in use"),
            Self::NoRouter => f.write_str("no router"),
            Self::NotFound => f.write_str("not found"),
            Self::Protection => f.write_str("other protection"),
            Self::WrongPassphrase => f.write_str("wrong passphrase"),
            Self::Refused(number) => write!(f, "refused ({number})"),
            Self::NoAnswer => f.write_str("no answer"),
            Self::Contradiction => f.write_str("contradiction"),
            Self::Replaced => f.write_str("replaced"),
            Self::Other(text) => f.write_str(text),
        }
    }
}

/// How an order has ended.
pub type Outcome = Result<(), Failure>;

pub fn outcome(word: &str, outcome: &Outcome) -> Value {
    Value::Object(match outcome {
        Ok(()) => vec![("done", word.into())],
        Err(why) => vec![("failed", word.into()), ("why", why.to_string().into())],
    })
}

/// What the radio is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// There is no radio, or it is not ready yet.
    Missing,
    Off,
    /// In no network. The last attempt, if there was one, has failed like this.
    Alone(Option<(Vec<u8>, Failure)>),
    Joining(Vec<u8>),
    Joined {
        name: Vec<u8>,
        point: Hardware,
        /// In MHz.
        frequency: u32,
        /// In dBm.
        signal: i32,
        security: Security,
    },
}

impl State {
    /// The fields for the state line: `link` is `missing`, `off`, `alone`, `joining` or
    /// `joined`. The others are there only if they mean something.
    pub fn fields(&self) -> Vec<(&'static str, Value)> {
        let link = |word: &str| ("link", word.into());
        let name = |name: &[u8]| ("name", show_name(name).into());
        match self {
            Self::Missing => vec![link("missing")],
            Self::Off => vec![link("off")],
            Self::Alone(None) => vec![link("alone")],
            Self::Alone(Some((failed, why))) => {
                vec![link("alone"), name(failed), ("why", why.to_string().into())]
            }
            Self::Joining(network) => vec![link("joining"), name(network)],
            Self::Joined {
                name: network,
                frequency,
                signal,
                security,
                ..
            } => vec![
                link("joined"),
                name(network),
                ("frequency", i64::from(*frequency).into()),
                ("signal", i64::from(*signal).into()),
                ("security", security.word().into()),
            ],
        }
    }
}

/// The networks of a search, the strongest first. Each name is there once for each kind of
/// protection. Networks without a name are left out.
pub fn networks(found: &[Network], known: &[Vec<u8>]) -> Value {
    let mut found: Vec<_> = found.iter().filter(|n| !n.name.is_empty()).collect();
    found.sort_by_key(|network| Reverse(network.signal));
    let mut seen = Vec::new();
    let mut list = Vec::new();
    for network in found {
        let security = network.security.word();
        if seen.contains(&(&network.name, security)) {
            continue;
        }
        seen.push((&network.name, security));
        list.push(Value::Object(vec![
            ("name", show_name(&network.name).into()),
            ("signal", i64::from(network.signal).into()),
            ("frequency", i64::from(network.frequency).into()),
            ("security", security.into()),
            ("known", known.contains(&network.name).into()),
        ]));
    }
    Value::Object(vec![("networks", Value::List(list))])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed::example;

    #[test]
    fn orders_are_read() {
        let read = |line: &str| Order::read(line);
        assert!(read(r#"{"order":"scan"}"#) == Some(Order::Scan));
        assert!(read(r#"{"order":"state"}"#) == Some(Order::State));
        assert!(read(r#"{"order":"off"}"#) == Some(Order::Switch(false)));
        assert!(read(r#"{"order":"test"}"#) == Some(Order::Test));
        assert!(read(r#"{"order":"users"}"#) == Some(Order::Users));
        assert!(read(r#"{"name":"hex:ff","order":"forget"}"#) == Some(Order::Forget(vec![255])));
        let automatic = read(r#"{"order":"automatic","medium":"radio"}"#);
        assert!(automatic == Some(Order::Automatic(Medium::Radio)));
        let line = r#"{"order":"fix","medium":"cable","address":"192.0.2.50/24","router":"192.0.2.1","names":"198.51.100.9"}"#;
        assert!(read(line) == Some(Order::Fix(Medium::Cable, example())));
        let join = |passphrase: Option<&str>, hidden| {
            let (name, passphrase) = (b"Home".to_vec(), passphrase.map(String::from));
            Some(Order::Join {
                name,
                passphrase,
                hidden,
            })
        };
        let line = r#"{"order":"join","name":"Home","passphrase":"a phrase","hidden":true}"#;
        assert!(read(line) == join(Some("a phrase"), true));
        assert!(read(r#"{"order":"join","name":"Home"}"#) == join(None, false));
    }

    #[test]
    fn only_root_asks_about_the_users() {
        for user in [Some(7345), Some(7349), Some(26200), Some(u32::MAX), None] {
            assert!(!Order::Users.is_for(user), "{user:?}");
            assert!(Order::State.is_for(user) && Order::Switch(true).is_for(user));
        }
        assert!(Order::Users.is_for(Some(0)));
    }

    #[test]
    fn other_lines_are_no_orders() {
        for line in [
            "scan",
            "{}",
            r#"{"order":1}"#,
            r#"{"order":"reboot"}"#,
            r#"{"order":"join"}"#,
            r#"{"order":"join","name":5}"#,
            r#"{"order":"join","name":"Home","passphrase":12345678}"#,
            r#"{"order":"forget"}"#,
            r#"{"order":"automatic"}"#,
            r#"{"order":"automatic","medium":"air"}"#,
            r#"{"order":"fix","medium":"cable"}"#,
            r#"{"order":"fix","address":"192.0.2.50/24","router":"192.0.2.1"}"#,
            r#"{"order":"fix","medium":"cable","address":"192.0.2.50/24","router":"10.0.0.1"}"#,
        ] {
            assert!(Order::read(line).is_none(), "{line}");
        }
    }

    #[test]
    fn everybody_hears_how_it_went() {
        assert_eq!(outcome("join", &Ok(())).to_string(), r#"{"done":"join"}"#);
        let failed = outcome("join", &Err(Failure::Refused(17))).to_string();
        assert_eq!(failed, r#"{"failed":"join","why":"refused (17)"}"#);
        let state = State::Alone(Some((b"Home".to_vec(), Failure::WrongPassphrase)));
        let state = Value::Object(state.fields()).to_string();
        let expected = r#"{"link":"alone","name":"Home","why":"wrong passphrase"}"#;
        assert_eq!(state, expected);
        let state = State::Joined {
            name: b"Home".to_vec(),
            point: [2; 6],
            frequency: 5180,
            signal: -52,
            security: Security::Passphrase { group: 4 },
        };
        let state = Value::Object(state.fields()).to_string();
        let expected = r#"{"link":"joined","name":"Home","frequency":5180,"signal":-52,"security":"passphrase"}"#;
        assert_eq!(state, expected);
    }

    #[test]
    fn each_name_is_listed_once() {
        let network = |name: &str, signal, security| Network {
            name: name.into(),
            point: [2; 6],
            frequency: 2412,
            signal,
            security,
            protection: None,
        };
        let found = [
            network("Home", -70, Security::Passphrase { group: 4 }),
            network("", -20, Security::Open),
            network("Home", -40, Security::Passphrase { group: 2 }),
            network("Home", -50, Security::Open),
        ];
        let line = networks(&found, &[b"Home".to_vec()]).to_string();
        let one =
            r#"{"name":"Home","signal":-40,"frequency":2412,"security":"passphrase","known":true}"#;
        let other =
            r#"{"name":"Home","signal":-50,"frequency":2412,"security":"open","known":true}"#;
        assert_eq!(line, format!(r#"{{"networks":[{one},{other}]}}"#));
    }
}
