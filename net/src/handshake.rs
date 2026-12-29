// SPDX-License-Identifier: GPL-2.0-or-later
//! The exchange of keys with an access point (WPA2, IEEE 802.11, 12.7).
//!
//! Both sides know the key of the network. In four messages each one proves that to the
//! other without saying it, and they agree on a key for the packets between the two.
//! With the third message the TV also gets the key for packets to everybody. The access
//! point changes that one from time to time with two more messages. If the TV has asked for
//! protected management packets, another key comes along with it, which only checks them.
//!
//! What the TV has asked for also decides how messages are signed (`network::Proof`).
//!
//! `Handshake` only reads and writes messages. It says what to send and which keys to
//! give to the radio, in this order: the last answer must still leave unencrypted. It
//! never gives the same key to the radio twice, because that would start the packet
//! numbers again and break the encryption.
use crate::link::Hardware;
use crate::network::{Proof, asked, protection};
use crate::secret::{Master, expand, hmac, later, same, unwrap};
use std::fmt;

/// The bits that say what a message is.
const PAIR: u16 = 0x0008;
const ANSWER_ME: u16 = 0x0080;
const SIGNED: u16 = 0x0100;
const SECURE: u16 = 0x0200;
const SEALED: u16 = 0x1000;
/// The lower three bits: how it is signed. All of them are sealed with AES.
const METHODS: u16 = 0x0007;
const SHA1_AND_AES: u16 = 2;
const AES_AND_AES: u16 = 3;

/// The places of the parts of a message.
const KIND: usize = 1;
const LENGTH: usize = 2;
const FORM: usize = 4;
const BITS: usize = 5;
const COUNTER: usize = 9;
const NONCE: usize = 17;
const PACKET_NUMBER: usize = 65;
const SIGNATURE: usize = 81;
const DATA_LENGTH: usize = 97;
const DATA: usize = 99;

/// A message about keys, in the form of WPA2.
const KEYS: u8 = 3;
const WPA2: u8 = 2;
/// In the sealed data, a key for packets to everybody starts with these bytes.
const GROUP_KEY: [u8; 4] = [0, 0x0f, 0xac, 1];
/// The same for the key that checks management packets to everybody.
const MANAGEMENT_KEY: [u8; 4] = [0, 0x0f, 0xac, 9];

pub type Nonce = [u8; 32];

/// A key for packets to everybody.
#[derive(Clone, PartialEq, Eq)]
pub struct GroupKey {
    /// 1 to 3. The old key stays valid under its own number for a while.
    pub number: u8,
    pub key: Vec<u8>,
    /// The number of the last packet, so that older ones are refused.
    pub packet: [u8; 6],
}

/// A key that checks management packets to everybody, so that nobody else can send the TV
/// away with one of them.
#[derive(Clone, PartialEq, Eq)]
pub struct ManagementKey {
    /// 4 or 5. They are counted together with the group keys.
    pub number: u8,
    pub key: [u8; 16],
    /// The number of the last packet, as with a group key.
    pub packet: [u8; 6],
}

/// What to do after a message, one after the other.
#[derive(Clone, PartialEq, Eq)]
pub enum Action {
    Send(Vec<u8>),
    /// Encrypt packets between the TV and the access point with this key.
    UsePairKey([u8; 16]),
    UseGroupKey(GroupKey),
    UseManagementKey(ManagementKey),
    /// The keys are in place.
    Joined,
    /// The access point announces something else than it says now. Somebody could be
    /// trying to weaken the protection, so the TV must leave.
    Leave,
}

impl fmt::Debug for Action {
    /// Keys are never printed.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Send(_) => "Send",
            Self::UsePairKey(_) => "UsePairKey",
            Self::UseGroupKey(_) => "UseGroupKey",
            Self::UseManagementKey(_) => "UseManagementKey",
            Self::Joined => "Joined",
            Self::Leave => "Leave",
        })
    }
}

/// The keys that both sides have worked out.
struct Session {
    /// The number of the access point that they belong to.
    theirs: Nonce,
    sign: [u8; 16],
    open: [u8; 16],
    packets: [u8; 16],
}

pub struct Handshake {
    master: Master,
    own: Hardware,
    point: Hardware,
    /// What the TV has asked for when it joined, and what that means for the messages.
    wish: Vec<u8>,
    proof: Proof,
    guarded: bool,
    /// What the access point announces to everybody.
    announced: Vec<u8>,
    nonce: Nonce,
    /// The number of the last message that was signed. Older ones are repeated by
    /// somebody else.
    counter: Option<u64>,
    session: Option<Session>,
    group: Option<GroupKey>,
    management: Option<ManagementKey>,
    answered: bool,
}

/// A message that has the right form.
struct Message<'a> {
    whole: &'a [u8],
    bits: u16,
    counter: u64,
    nonce: Nonce,
    data: &'a [u8],
}

impl<'a> Message<'a> {
    fn read(bytes: &'a [u8]) -> Option<Self> {
        let short = |at: usize| Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
        let whole = bytes.get(..FORM + usize::from(short(LENGTH)?))?;
        let data = whole.get(DATA..)?;
        let data = data.get(..usize::from(short(DATA_LENGTH)?))?;
        let right = whole[KIND] == KEYS && whole[FORM] == WPA2;
        right.then_some(Self {
            whole,
            bits: short(BITS)?,
            counter: u64::from_be_bytes(whole[COUNTER..NONCE].try_into().ok()?),
            nonce: whole[NONCE..NONCE + 32].try_into().ok()?,
            data,
        })
    }

    fn is_signed_with(&self, proof: Proof, key: &[u8; 16]) -> bool {
        let (before, rest) = self.whole.split_at(SIGNATURE);
        let sum = signature(proof, key, &[before, &[0; 16], &rest[16..]]);
        same(&sum, &rest[..16])
    }
}

/// The bits that tell how a message is signed.
fn method(proof: Proof) -> u16 {
    match proof {
        Proof::Sha1 => SHA1_AND_AES,
        Proof::Sha256 => AES_AND_AES,
    }
}

fn signature(proof: Proof, key: &[u8; 16], parts: &[&[u8]]) -> [u8; 16] {
    match proof {
        Proof::Sha1 => {
            let sum = hmac(key, parts);
            std::array::from_fn(|i| sum[i])
        }
        Proof::Sha256 => later::sign(key, parts),
    }
}

/// Write an answer. It repeats the number of the message that it belongs to.
fn answer(
    proof: Proof,
    bits: u16,
    counter: u64,
    nonce: &Nonce,
    data: &[u8],
    sign: &[u8; 16],
) -> Vec<u8> {
    let mut bytes = vec![0; DATA];
    // The first byte is the oldest version that every access point understands.
    bytes[..5].copy_from_slice(&[1, KEYS, 0, 0, WPA2]);
    let length = (DATA - FORM + data.len()) as u16;
    bytes[LENGTH..FORM].copy_from_slice(&length.to_be_bytes());
    let bits = bits | SIGNED | method(proof);
    bytes[BITS..BITS + 2].copy_from_slice(&bits.to_be_bytes());
    bytes[COUNTER..NONCE].copy_from_slice(&counter.to_be_bytes());
    bytes[NONCE..NONCE + 32].copy_from_slice(nonce);
    bytes[DATA_LENGTH..DATA].copy_from_slice(&(data.len() as u16).to_be_bytes());
    bytes.extend(data);
    let sum = signature(proof, sign, &[&bytes]);
    bytes[SIGNATURE..DATA_LENGTH].copy_from_slice(&sum);
    bytes
}

/// Find a key in opened data by its first bytes, and return what follows them.
fn part<'a>(data: &'a [u8], kind: &[u8; 4], lengths: &[usize]) -> Option<&'a [u8]> {
    let mut rest = data;
    loop {
        // A part has a number, a length and a value. Zeros fill the end.
        let length = 2 + usize::from(*rest.get(1)?);
        let part = rest.get(..length)?;
        if part[0] == 221 && part[2..].starts_with(kind) && lengths.contains(&(length - 6)) {
            return Some(&part[6..]);
        }
        rest = &rest[length..];
    }
}

/// Find the key for packets to everybody in opened data.
fn group_key(data: &[u8], packet: &[u8]) -> Option<GroupKey> {
    let part = part(data, &GROUP_KEY, &[18, 34])?;
    Some(GroupKey {
        number: part[0] & 3,
        key: part[2..].to_vec(),
        packet: packet.try_into().ok()?,
    })
}

/// Find the key that checks management packets. It brings its own packet number.
fn management_key(data: &[u8]) -> Option<ManagementKey> {
    let part = part(data, &MANAGEMENT_KEY, &[24])?;
    let number = u16::from_le_bytes([part[0], part[1]]);
    matches!(number, 4 | 5).then_some(ManagementKey {
        number: number as u8,
        packet: part[2..8].try_into().ok()?,
        key: part[8..].try_into().ok()?,
    })
}

impl Handshake {
    /// Expect the first message of the access point `point`. `wish` is the element that
    /// the TV has sent when it joined, and `announced` that of the access point. `nonce`
    /// is a random number that is used only here.
    pub fn new(
        master: Master,
        own: Hardware,
        point: Hardware,
        wish: Vec<u8>,
        announced: Vec<u8>,
        nonce: Nonce,
    ) -> Self {
        let (proof, guarded) = asked(&wish);
        Self {
            master,
            own,
            point,
            wish,
            proof,
            guarded,
            announced,
            nonce,
            counter: None,
            session: None,
            group: None,
            management: None,
            answered: false,
        }
    }

    /// Has the access point asked for a proof and got one? If it then says nothing more,
    /// the key of the network is most likely wrong.
    pub fn has_answered(&self) -> bool {
        self.answered && self.session.is_none()
    }

    fn session(&self, theirs: &Nonce) -> Session {
        let (own, point) = (&self.own, &self.point);
        let (low, high) = (own.min(point), own.max(point));
        let (first, second) = (theirs.min(&self.nonce), theirs.max(&self.nonce));
        let data = [&low[..], high, first, second].concat();
        let label = b"Pairwise key expansion";
        let keys: [u8; 48] = match self.proof {
            Proof::Sha1 => expand(&self.master, label, &data),
            Proof::Sha256 => later::expand(&self.master, label, &data),
        };
        let part = |at: usize| std::array::from_fn(|i| keys[at + i]);
        Session {
            theirs: *theirs,
            sign: part(0),
            open: part(16),
            packets: part(32),
        }
    }

    /// Read a message of the access point. Anything that is not right has no effect.
    /// `fresh` is a new random number in case this starts another exchange.
    pub fn take(&mut self, bytes: &[u8], fresh: Nonce) -> Vec<Action> {
        let Some(message) = Message::read(bytes) else {
            return Vec::new();
        };
        let old = self.counter.is_some_and(|last| message.counter <= last);
        let foreign = message.bits & METHODS != method(self.proof);
        if old || foreign || message.bits & ANSWER_ME == 0 {
            return Vec::new();
        }
        let actions = match message.bits & (PAIR | SIGNED | SEALED) {
            PAIR => Some(self.first(&message, fresh)),
            bits if bits == PAIR | SIGNED | SEALED => self.third(&message),
            bits if bits == SIGNED | SEALED => self.new_group(&message),
            _ => None,
        };
        actions.unwrap_or_default()
    }

    /// The first message brings only a random number, and everybody could have sent it.
    /// So nothing changes except that a new number starts a new exchange.
    fn first(&mut self, message: &Message, fresh: Nonce) -> Vec<Action> {
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.theirs != message.nonce)
        {
            self.nonce = fresh;
        }
        self.answered = true;
        let session = self.session(&message.nonce);
        let (counter, wish) = (message.counter, &self.wish);
        let answer = answer(self.proof, PAIR, counter, &self.nonce, wish, &session.sign);
        vec![Action::Send(answer)]
    }

    /// The third message proves that the access point knows the key, too.
    fn third(&mut self, message: &Message) -> Option<Vec<Action>> {
        // After a lost answer it comes again, and the keys are already in use then.
        let again = self.session.take_if(|s| s.theirs == message.nonce);
        let known = again.is_some();
        let session = again.unwrap_or_else(|| self.session(&message.nonce));
        if !message.is_signed_with(self.proof, &session.sign) {
            if known {
                self.session = Some(session);
            }
            return None;
        }
        self.counter = Some(message.counter);
        let data = unwrap(&session.open, message.data)?;
        if protection(&data) != Some(&self.announced) {
            return Some(vec![Action::Leave]);
        }
        let group = group_key(&data, &message.whole[PACKET_NUMBER..PACKET_NUMBER + 6])?;
        let bits = PAIR | SECURE;
        let answer = answer(
            self.proof,
            bits,
            message.counter,
            &[0; 32],
            &[],
            &session.sign,
        );
        let mut actions = vec![Action::Send(answer)];
        if !known {
            actions.push(Action::UsePairKey(session.packets));
        }
        self.session = Some(session);
        actions.extend(self.use_group(group));
        actions.extend(self.use_management(&data));
        actions.push(Action::Joined);
        Some(actions)
    }

    fn new_group(&mut self, message: &Message) -> Option<Vec<Action>> {
        let session = self.session.as_ref()?;
        if !message.is_signed_with(self.proof, &session.sign) {
            return None;
        }
        self.counter = Some(message.counter);
        let data = unwrap(&session.open, message.data)?;
        let group = group_key(&data, &message.whole[PACKET_NUMBER..PACKET_NUMBER + 6])?;
        let answer = answer(
            self.proof,
            SECURE,
            message.counter,
            &[0; 32],
            &[],
            &session.sign,
        );
        let mut actions = vec![Action::Send(answer)];
        actions.extend(self.use_group(group));
        actions.extend(self.use_management(&data));
        Some(actions)
    }

    /// Hand a group key out once.
    fn use_group(&mut self, new: GroupKey) -> Option<Action> {
        let same = |old: &GroupKey| old.key == new.key && old.number == new.number;
        if self.group.as_ref().is_some_and(same) {
            return None;
        }
        self.group = Some(new.clone());
        Some(Action::UseGroupKey(new))
    }

    /// Hand the key for management packets out once, if the TV has asked for them. Without one
    /// the radio cannot check such packets to everybody, but all others are protected.
    fn use_management(&mut self, data: &[u8]) -> Option<Action> {
        let new = management_key(data).filter(|_| self.guarded)?;
        let same = |old: &ManagementKey| old.key == new.key && old.number == new.number;
        if self.management.as_ref().is_some_and(same) {
            return None;
        }
        self.management = Some(new.clone());
        Some(Action::UseManagementKey(new))
    }
}

#[cfg(test)]
mod guarded;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::{AES, wish};
    use lumo_line::dice::{Dice, rounds};

    // A whole exchange, written by another program with fixed random numbers. The name
    // of the network is `SX7A Lab` and the passphrase `a phrase for the lab`.
    const FIRST: &str = "0203007502008a00100000000000000001a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000016dd14000fac0477777777777777777777777777777777";
    const SECOND: &str = "0103007502010a00000000000000000001505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f0000000000000000000000000000000000000000000000000000000000000000b9c0d910d206663b4a788dba0e9ba9b6001630140100000fac040100000fac040100000fac020000";
    const THIRD: &str = "020300970213ca00100000000000000002a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf00000000000000000000000000000000090807060504000000000000000000006d2a42ef2c80955f283be55a24ef02ff00382d278d4f3994e4f0451da70c1254991acae347211efac4a0871a7e2858cf5b07c7bbd8a97d4ce191f30fd7a6522ce98b89682c255855fa92";
    const FOURTH: &str = "0103005f02030a0000000000000000000200000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000229e4ae13dac5641d09c6d816fe1fdfe0000";
    const THIRD_AGAIN: &str = "020300970213ca00100000000000000003a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf00000000000000000000000000000000090807060504000000000000000000006c539a5937e952c6ac3166e27cfd299400382d278d4f3994e4f0451da70c1254991acae347211efac4a0871a7e2858cf5b07c7bbd8a97d4ce191f30fd7a6522ce98b89682c255855fa92";
    const FOURTH_AGAIN: &str = "0103005f02030a000000000000000000030000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000007696141ce11110fc33143dc696a17120000";
    const WEAKENED: &str = "020300970213ca00100000000000000002a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf00000000000000000000000000000000090807060504000000000000000000002f2ba989033ac58b2d7c9297dec80aa900389abadbfdaef343b20654fce50a8397f99ab57e7dcc354fc6f94c3d0db7a0c7260b1198f30311b0d07065871467ee82e72b5b97b36b5645b8";
    const NEW_GROUP: &str = "0203007f02138200000000000000000004000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000090807060504000000000000000000005f3f6742fb439110826ee73e0383671100204603247ccc15c485297b77b2e3c2ae393a4c270ae9b0c5aff81858b05fcc2e28";
    const GROUP_ANSWER: &str = "0103005f0203020000000000000000000400000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000d3adee7ec9991d71b8f341497fffc7650000";
    pub(super) const MASTER: &str =
        "66149d78f13c7e4f56a0e9517406e1a69850b0f56ce549d465dd2658c4c5a189";
    const PAIR_KEY: &str = "3c781c7a47f5fa3b4a727a95d59dcd25";

    pub(super) const OWN: Hardware = [2, 0x57, 7, 0x21, 5, 1];
    pub(super) const POINT: Hardware = [2, 0x57, 7, 0x21, 5, 2];
    pub(super) const FRESH: Nonce = [0x99; 32];

    pub(super) fn hex(text: &str) -> Vec<u8> {
        let digit = |i: usize| u8::from_str_radix(&text[i..i + 2], 16).unwrap();
        (0..text.len()).step_by(2).map(digit).collect()
    }

    fn start() -> Handshake {
        let master = hex(MASTER).try_into().unwrap();
        let nonce = std::array::from_fn(|i| 0x50 + i as u8);
        Handshake::new(master, OWN, POINT, wish(AES), wish(AES), nonce)
    }

    fn take(handshake: &mut Handshake, message: &str) -> Vec<Action> {
        handshake.take(&hex(message), FRESH)
    }

    pub(super) fn send(message: &str) -> Action {
        Action::Send(hex(message))
    }

    pub(super) fn group(number: u8, first: u8) -> Action {
        Action::UseGroupKey(GroupKey {
            number,
            key: (first..first + 16).collect(),
            packet: [9, 8, 7, 6, 5, 4],
        })
    }

    fn pair() -> Action {
        Action::UsePairKey(hex(PAIR_KEY).try_into().unwrap())
    }

    #[test]
    fn the_whole_exchange_has_the_expected_bytes() {
        let mut handshake = start();
        assert!(!handshake.has_answered());
        assert_eq!(take(&mut handshake, FIRST), [send(SECOND)]);
        assert!(handshake.has_answered());
        let expected = [send(FOURTH), pair(), group(1, 0x10), Action::Joined];
        assert_eq!(take(&mut handshake, THIRD), expected);
        assert!(!handshake.has_answered());
        let expected = [send(GROUP_ANSWER), group(2, 0x30)];
        assert_eq!(take(&mut handshake, NEW_GROUP), expected);
    }

    #[test]
    fn a_repeated_message_never_gives_a_key_again() {
        let mut handshake = start();
        take(&mut handshake, FIRST);
        assert_eq!(take(&mut handshake, THIRD).len(), 4);
        // The very same message, recorded by somebody.
        assert_eq!(take(&mut handshake, THIRD), []);
        // The access point repeats it because the answer was lost.
        let expected = [send(FOURTH_AGAIN), Action::Joined];
        assert_eq!(take(&mut handshake, THIRD_AGAIN), expected);
        assert_eq!(take(&mut handshake, NEW_GROUP).len(), 2);
        assert_eq!(take(&mut handshake, NEW_GROUP), []);
        assert_eq!(take(&mut handshake, THIRD_AGAIN), []);
    }

    #[test]
    fn a_false_first_message_does_not_disturb() {
        let mut handshake = start();
        let mut other = hex(FIRST);
        other[NONCE] ^= 1;
        // Before the keys exist, the answer changes but not the own number.
        take(&mut handshake, FIRST);
        assert_eq!(handshake.take(&other, FRESH).len(), 1);
        assert_eq!(take(&mut handshake, THIRD).len(), 4);
        // Afterwards the keys in use stay.
        other[COUNTER + 7] = 3;
        assert_eq!(handshake.take(&other, FRESH).len(), 1);
        assert_eq!(handshake.nonce, FRESH);
        let expected = [send(FOURTH_AGAIN), Action::Joined];
        assert_eq!(take(&mut handshake, THIRD_AGAIN), expected);
    }

    #[test]
    fn a_wrong_passphrase_gives_no_keys() {
        let mut handshake = start();
        handshake.master[0] ^= 1;
        let answer = take(&mut handshake, FIRST);
        assert!(answer.len() == 1 && answer != [send(SECOND)]);
        assert_eq!(take(&mut handshake, THIRD), []);
        assert!(handshake.has_answered());
    }

    #[test]
    fn a_changed_message_has_no_effect() {
        let good = hex(THIRD);
        for place in 0..good.len() {
            let mut handshake = start();
            take(&mut handshake, FIRST);
            let mut bad = good.clone();
            bad[place] ^= 0x40;
            let actions = handshake.take(&bad, FRESH);
            assert_eq!(actions, [], "byte {place}");
            assert_eq!(handshake.take(&good[..place], FRESH), []);
        }
    }

    #[test]
    fn an_access_point_that_changes_its_mind_is_left() {
        let mut handshake = start();
        take(&mut handshake, FIRST);
        assert_eq!(take(&mut handshake, WEAKENED), [Action::Leave]);
    }

    #[test]
    fn keys_are_never_printed() {
        assert_eq!(
            format!("{:?} {:?}", pair(), group(1, 0)),
            "UsePairKey UseGroupKey"
        );
    }

    #[test]
    fn a_damaged_message_brings_no_key() {
        let mut dice = Dice::new();
        let mut handshake = start();
        take(&mut handshake, FIRST);
        for _ in 0..rounds(20_000) {
            let good = hex(dice.pick(&[FIRST, THIRD, THIRD_AGAIN, WEAKENED, NEW_GROUP]));
            let mut message = good.clone();
            dice.damage(&mut message);
            // What comes after the end of a message is no part of it.
            if !message.starts_with(&good) {
                let actions = handshake.take(&message, FRESH);
                let is_answer = |action: &Action| matches!(action, Action::Send(_));
                assert!(actions.iter().all(is_answer), "{message:?}");
            }
        }
        // The true access point still gets through.
        take(&mut handshake, FIRST);
        assert!(take(&mut handshake, THIRD).contains(&Action::Joined));
    }
}
