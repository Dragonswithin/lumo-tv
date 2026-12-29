// SPDX-License-Identifier: GPL-2.0-or-later
//! Tests the exchange of keys in networks that insist on protected management packets.
//!
//! Another program wrote both exchanges with fixed random numbers, one for each `Proof`. It
//! shares nothing with this crate, and it also writes the older exchange of the other tests
//! byte for byte. The name of the network is `SX7A Lab` and the passphrase
//! `a phrase for the lab`.
use super::tests::{FRESH, MASTER, OWN, POINT, group, hex, send};
use super::*;
use crate::network::{AES, guarded_wish, wish};
use lumo_line::dice::{Dice, rounds};

/// What the access point says, and what the TV has to answer.
struct Recorded {
    proof: Proof,
    first: &'static str,
    second: &'static str,
    third: &'static str,
    fourth: &'static str,
    third_again: &'static str,
    fourth_again: &'static str,
    new_group: &'static str,
    group_answer: &'static str,
    pair_key: &'static str,
}

const EXCHANGES: [Recorded; 2] = [
    Recorded {
        proof: Proof::Sha1,
        first: "0203005f02008a00100000000000000001a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
        second: "0103007b02010a00000000000000000001505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f0000000000000000000000000000000000000000000000000000000000000000a347228bc46d8a717c186b890d8171d4001c301a0100000fac040100000fac040100000fac02c0000000000fac06",
        third: "020300bf0213ca00100000000000000002a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf0000000000000000000000000000000009080706050400000000000000000000f35391545b5bb52d98f2c7ebbc1fc9ca0060302f1d30b8cfb8835ec732781bb9391be0f8fd465b98d4ef2ae99cbbead1fb6b86939023e04682173b2e31793d8306da9d4d0a72fa820a06bd9d91489ba2f02022d464850222d93aeb2d541cde5c81c7c7b39d8e5dd0eea5f305776235cf6c4c",
        fourth: "0103005f02030a0000000000000000000200000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000229e4ae13dac5641d09c6d816fe1fdfe0000",
        third_again: "020300bf0213ca00100000000000000003a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf0000000000000000000000000000000009080706050400000000000000000000468e4f616584fbd7d9c46edb20f3a2120060302f1d30b8cfb8835ec732781bb9391be0f8fd465b98d4ef2ae99cbbead1fb6b86939023e04682173b2e31793d8306da9d4d0a72fa820a06bd9d91489ba2f02022d464850222d93aeb2d541cde5c81c7c7b39d8e5dd0eea5f305776235cf6c4c",
        fourth_again: "0103005f02030a000000000000000000030000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000007696141ce11110fc33143dc696a17120000",
        new_group: "0203009f02138200100000000000000004000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000090807060504000000000000000000008a83370635a591e359f7e17866a1141600407de9de41c8671f88415df00219892505fedca28c0dfeb369f94da2d29b2b2f73582a7669ba619ed4bb8722db3651c357ea968de12cf36e46ee93a7c0cba91359",
        group_answer: "0103005f0203020000000000000000000400000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000d3adee7ec9991d71b8f341497fffc7650000",
        pair_key: "3c781c7a47f5fa3b4a727a95d59dcd25",
    },
    Recorded {
        proof: Proof::Sha256,
        first: "0203005f02008b00100000000000000001a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
        second: "0103007b02010b00000000000000000001505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f00000000000000000000000000000000000000000000000000000000000000000dc7bdd32ac1d03d756970331a4ad6b7001c301a0100000fac040100000fac040100000fac06c0000000000fac06",
        third: "020300bf0213cb00100000000000000002a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf0000000000000000000000000000000009080706050400000000000000000000aad723052204b8354627571595b167fe0060ddc8300ff635e3f477c73c154e8cbe571134b1fd4f1a6e9d56826cb6b6dfa4e1c74ebada7439434d508bfb25e5b9146ed59c4f6f6e36589711210db320113a3dab7cca7688e81a5b1d27a33c9ebe6eef416b31bae745d8253150302a09715b18",
        fourth: "0103005f02030b00000000000000000002000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000004ea11b3894196579a9894272f6f1cf460000",
        third_again: "020300bf0213cb00100000000000000003a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf0000000000000000000000000000000009080706050400000000000000000000d5c6061e8671da4fbdf8e23e337273fb0060ddc8300ff635e3f477c73c154e8cbe571134b1fd4f1a6e9d56826cb6b6dfa4e1c74ebada7439434d508bfb25e5b9146ed59c4f6f6e36589711210db320113a3dab7cca7688e81a5b1d27a33c9ebe6eef416b31bae745d8253150302a09715b18",
        fourth_again: "0103005f02030b000000000000000000030000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000081f471f1552e66dcf21223eecd9302f30000",
        new_group: "0203009f0213830010000000000000000400000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000009080706050400000000000000000000de1ebd91ea86107e8d54de9dc71cb0170040ba002d6f48c65476c228573eeacda4646ee37997af1815bf59ff9cedac11372576249043bdfada87f6bfa597f01d6e5b4ca23222a40b60e99fa424b5060b7ef9",
        group_answer: "0103005f0203030000000000000000000400000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000e05c8bf85cd7a9c2f2456ab37dcc8cc90000",
        pair_key: "44cf1924a909be3c24eef2e9fb66431a",
    },
];

fn start(wish: Vec<u8>, announced: Vec<u8>) -> Handshake {
    let master = hex(MASTER).try_into().unwrap();
    let nonce = std::array::from_fn(|i| 0x50 + i as u8);
    Handshake::new(master, OWN, POINT, wish, announced, nonce)
}

fn usual(proof: Proof) -> Handshake {
    start(guarded_wish(proof), guarded_wish(proof))
}

fn take(handshake: &mut Handshake, message: &str) -> Vec<Action> {
    handshake.take(&hex(message), FRESH)
}

fn management(number: u8, first: u8) -> Action {
    Action::UseManagementKey(ManagementKey {
        number,
        key: std::array::from_fn(|i| first + i as u8),
        packet: [3, 2, 1, 0, 0, 0],
    })
}

#[test]
fn both_exchanges_have_the_expected_bytes() {
    for e in EXCHANGES {
        let mut handshake = usual(e.proof);
        assert_eq!(take(&mut handshake, e.first), [send(e.second)]);
        let pair = Action::UsePairKey(hex(e.pair_key).try_into().unwrap());
        let keys = [pair, group(1, 0x10), management(4, 0x70)];
        let expected = [&[send(e.fourth)], &keys[..], &[Action::Joined]].concat();
        assert_eq!(take(&mut handshake, e.third), expected);
        // The answer was lost, so the message comes again. No key is used a second time.
        let expected = [send(e.fourth_again), Action::Joined];
        assert_eq!(take(&mut handshake, e.third_again), expected);
        let expected = [send(e.group_answer), group(2, 0x30), management(5, 0x90)];
        assert_eq!(take(&mut handshake, e.new_group), expected);
        assert_eq!(take(&mut handshake, e.new_group), []);
    }
}

#[test]
fn messages_signed_in_the_other_way_have_no_effect() {
    let [one, two] = &EXCHANGES;
    for (e, other) in [(one, two), (two, one)] {
        let mut handshake = usual(e.proof);
        for message in [other.first, other.third, other.new_group] {
            assert_eq!(take(&mut handshake, message), []);
        }
        assert_eq!(take(&mut handshake, e.first).len(), 1);
        assert_eq!(take(&mut handshake, other.third), []);
        assert_eq!(take(&mut handshake, e.third).len(), 5);
    }
}

#[test]
fn a_key_that_the_tv_has_not_asked_for_is_left_out() {
    let [e, _] = &EXCHANGES;
    let mut handshake = start(wish(AES), guarded_wish(e.proof));
    take(&mut handshake, e.first);
    let actions = take(&mut handshake, e.third);
    assert_eq!(actions.len(), 4);
    let is_management = |action: &Action| matches!(action, Action::UseManagementKey(_));
    assert!(!actions.iter().any(is_management));
}

#[test]
fn an_access_point_that_hides_the_protection_is_left() {
    for e in EXCHANGES {
        // Somebody announces the network without it, but the third message tells the truth.
        let mut handshake = start(guarded_wish(e.proof), wish(AES));
        take(&mut handshake, e.first);
        assert_eq!(take(&mut handshake, e.third), [Action::Leave]);
    }
}

#[test]
fn a_damaged_message_brings_no_key() {
    let mut dice = Dice::new();
    for e in EXCHANGES {
        let mut handshake = usual(e.proof);
        take(&mut handshake, e.first);
        for _ in 0..rounds(10_000) {
            let good = hex(dice.pick(&[e.first, e.third, e.third_again, e.new_group]));
            let mut message = good.clone();
            dice.damage(&mut message);
            if !message.starts_with(&good) {
                let actions = handshake.take(&message, FRESH);
                let is_answer = |action: &Action| matches!(action, Action::Send(_));
                assert!(actions.iter().all(is_answer), "{message:?}");
            }
        }
        take(&mut handshake, e.first);
        assert!(take(&mut handshake, e.third).contains(&Action::Joined));
    }
}

#[test]
fn only_the_two_numbers_of_the_standard_count() {
    let part = |number: u8, length: u8| {
        let mut part = vec![221, length, 0, 0x0f, 0xac, 9, number, 0];
        part.resize(2 + usize::from(length), 7);
        part
    };
    for number in [4, 5] {
        let key = management_key(&part(number, 28));
        assert_eq!(key.map(|key| key.number), Some(number));
    }
    for (number, length) in [(3, 28), (6, 28), (4, 27), (4, 44), (4, 6)] {
        assert!(management_key(&part(number, length)).is_none());
    }
}
