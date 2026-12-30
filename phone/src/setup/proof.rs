// SPDX-License-Identifier: GPL-2.0-or-later
//! The arithmetic of the first pairing over Bluetooth: what ties a proof to one encrypted
//! connection, whether a proof is right, and the number that both screens show.
//!
//! The code on the TV holds a secret of 16 random bytes. A phone that has read it proves
//! that without sending it. The proof also covers `channel`, which only the two ends of
//! this one connection know, so a copy of it is worth nothing on another one. Both numbers
//! come from the same HMAC with different words in front, and the phone computes the same.
//!
//! `Secret` has no `Debug` and overwrites its bytes at its end. Nothing here is logged.
use lumo_line::erase::erase;
use lumo_line::json::read_hex;
use ring::hmac::{HMAC_SHA256, Key, sign, verify};
use rustls::{ProtocolVersion, ServerConnection};

/// RFC 8446, section 7.5. The word in front marks a label that nobody has registered. The
/// test of a release looks for this text in the finished program.
pub const LABEL: &str = "EXPERIMENTAL lumo setup 1";
const PROOF: &[u8] = b"lumo setup proof 1";
const NUMBER: &[u8] = b"lumo setup number 1";

/// What only the two ends of one TLS 1.3 connection know.
pub type Channel = [u8; 32];

/// `None` for an older protocol, whose exporter does not cover the whole greeting, and
/// before the two ends have agreed on anything.
pub fn channel(tls: &ServerConnection) -> Option<Channel> {
    if tls.protocol_version() != Some(ProtocolVersion::TLSv1_3) {
        return None;
    }
    tls.export_keying_material([0; 32], LABEL.as_bytes(), Some(&[]))
        .ok()
}

/// The one-time secret of a code.
pub struct Secret([u8; 16]);

impl Secret {
    pub fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// The number for the question on the TV if the phone has proved that it knows the
    /// secret. `ring` compares in constant time.
    pub fn check(&self, channel: &Channel, id: &str, name: &str, proof: &str) -> Option<String> {
        let bound = bound(channel, id, name)?;
        let key = Key::new(HMAC_SHA256, &self.0);
        let is_plain = |digit: u8| matches!(digit, b'0'..=b'9' | b'a'..=b'f');
        let given = read_hex(proof).filter(|_| proof.len() == 64 && proof.bytes().all(is_plain))?;
        verify(&key, &[PROOF, &bound].concat(), &given).ok()?;
        let sum = sign(&key, &[NUMBER, &bound].concat());
        let first = sum.as_ref().first_chunk::<4>()?;
        Some(format!("{:04}", u32::from_be_bytes(*first) % 10_000))
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        erase(&mut self.0);
    }
}

/// The connection and what the phone says about itself. The lengths keep one text from
/// passing for a part of the other.
fn bound(channel: &Channel, id: &str, name: &str) -> Option<Vec<u8>> {
    let mut all = vec![0];
    all.extend(channel);
    for text in [id, name] {
        all.extend(u16::try_from(text.len()).ok()?.to_be_bytes());
        all.extend(text.as_bytes());
    }
    Some(all)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::identity::tests::pair;
    use lumo_line::json::hex;
    use ring::digest::{Algorithm, SHA256, SHA384, digest};
    use ring::hkdf;
    use rustls::pki_types::ServerName;
    use rustls::{ClientConnection, KeyLog};
    use std::net::Ipv4Addr;
    use std::sync::{Arc, Mutex};

    pub fn bytes<const SIZE: usize>(first: u8) -> [u8; SIZE] {
        std::array::from_fn(|i| first + i as u8)
    }

    /// The phone's side of the same sums.
    pub fn prove(secret: &[u8; 16], channel: &Channel, id: &str, name: &str) -> String {
        let all = [PROOF, &bound(channel, id, name).unwrap()].concat();
        hex(sign(&Key::new(HMAC_SHA256, secret), &all).as_ref())
    }

    #[test]
    fn proofs_and_numbers_are_those_that_the_phone_computes() {
        let (secret, channel) = (Secret::new(bytes(0)), bytes(0x20));
        for (name, length, proof, number) in [
            (
                "Pixel",
                58,
                "4bd8cd7979a57014351882b31e3ee2ebde02cf98251b22cfa48ee5791869b677",
                "4467",
            ),
            (
                "K\u{fc}che \u{1f4f1}",
                64,
                "161f08873bc12fee68d1f7a463b75a0943e14ac504cdaf8dd32d1175be758d6f",
                "1929",
            ),
            (
                "Phone 121",
                62,
                "3c26ab0581c495fff7ad8b7d5327a95edc84a9756aca5e9928a1b26a5f223755",
                "0002",
            ),
        ] {
            let id = "lumo-remote-test";
            assert_eq!(bound(&channel, id, name).unwrap().len(), length);
            assert_eq!(prove(secret.bytes(), &channel, id, name), proof);
            let check = |channel, id, name, proof: &str| secret.check(channel, id, name, proof);
            assert_eq!(check(&channel, id, name, proof).as_deref(), Some(number));
            let other = format!("0{}", &proof[1..]);
            for (channel, id, name, proof) in [
                (&bytes(0x21), id, name, proof),
                (&channel, "lumo-remote-tes", name, proof),
                (&channel, id, "Pixe", proof),
                (&channel, id, name, &other),
                (&channel, id, name, &proof.to_uppercase()),
                (&channel, id, name, &proof[2..]),
                (&channel, id, name, ""),
            ] {
                assert_eq!(check(channel, id, name, proof), None);
            }
            assert!(
                Secret::new(bytes(1))
                    .check(&channel, id, name, proof)
                    .is_none()
            );
        }
    }

    /// The same values as in `SetupCodeTest.kt` of Lumo Remote, worked out by neither side.
    #[test]
    fn the_vector_that_both_sides_share() {
        let secret = Secret::new(std::array::from_fn(|i| 0x10 + i as u8));
        let channel = std::array::from_fn(|i| i as u8);
        let (id, name) = ("0b9fd9f2-4f57-4c0e-9e0b-5d2f3c1a7e64", "Lumo Remote");
        let proof = "25ed063e34abbcea5a78816c2d184adf32861e8c0efd7cf18a9d5ed04c40d709";
        assert_eq!(
            bound(&channel, id, name).unwrap().len(),
            1 + 32 + 2 + 36 + 2 + 11
        );
        assert_eq!(prove(secret.bytes(), &channel, id, name), proof);
        let number = secret.check(&channel, id, name, proof);
        assert_eq!(number.as_deref(), Some("9124"));
    }

    #[test]
    fn a_number_keeps_its_leading_zeros() {
        let (secret, channel) = (Secret::new(bytes(0)), bytes(0x20));
        let numbers = (0..200).map(|i| {
            let id = format!("phone-{i}");
            let proof = prove(secret.bytes(), &channel, &id, "A");
            secret.check(&channel, &id, "A", &proof).unwrap()
        });
        let numbers: Vec<_> = numbers.collect();
        assert!(numbers.iter().all(|number| number.len() == 4));
        assert!(numbers.iter().any(|number| number.starts_with('0')));
    }

    /// RFC 8446, sections 7.1 and 7.5, from the exporter secret of a connection.
    fn formula(secret: &[u8], sum: &'static Algorithm) -> Vec<u8> {
        struct Length(usize);
        impl hkdf::KeyType for Length {
            fn len(&self) -> usize {
                self.0
            }
        }
        let kind = match sum.output_len() {
            32 => hkdf::HKDF_SHA256,
            _ => hkdf::HKDF_SHA384,
        };
        let expand = |secret: &[u8], label: &str, length: usize| {
            let label = format!("tls13 {label}");
            let nothing = digest(sum, b"");
            let parts: [&[u8]; 5] = [
                &(length as u16).to_be_bytes(),
                &[label.len() as u8],
                label.as_bytes(),
                &[nothing.as_ref().len() as u8],
                nothing.as_ref(),
            ];
            let mut out = vec![0; length];
            let key = hkdf::Prk::new_less_safe(kind, secret);
            let filled = key.expand(&parts, Length(length)).unwrap().fill(&mut out);
            filled.unwrap();
            out
        };
        let own = expand(secret, LABEL, sum.output_len());
        expand(&own, "exporter", 32)
    }

    #[test]
    fn the_formula_gives_the_values_of_the_contract() {
        for (length, sum, value) in [
            (
                32,
                &SHA256,
                "505371cb6c166b94ee2bc4a8578c2a01e254110c5a26df1c8f45a5dda47e3f99",
            ),
            (
                48,
                &SHA384,
                "cbe90a0945cd65b0937df1f51ca774df19b043ba5c572cce51dce4eacb891226",
            ),
        ] {
            let secret: [u8; 48] = bytes(0x60);
            assert_eq!(hex(&formula(&secret[..length], sum)), value);
        }
    }

    #[derive(Debug, Default)]
    struct Log(Mutex<Vec<Vec<u8>>>);

    impl KeyLog for Log {
        fn log(&self, label: &str, _: &[u8], secret: &[u8]) {
            if label == "EXPORTER_SECRET" {
                self.0.lock().unwrap().push(secret.into());
            }
        }
    }

    /// Both ends of a connection in memory.
    pub fn greet(
        server: Arc<rustls::ServerConfig>,
        client: Arc<rustls::ClientConfig>,
    ) -> (ServerConnection, ClientConnection) {
        let mut tv = ServerConnection::new(server).unwrap();
        let name = ServerName::from(Ipv4Addr::LOCALHOST);
        let mut phone = ClientConnection::new(client, name).unwrap();
        assert!(channel(&tv).is_none(), "nobody has agreed on anything");
        while tv.is_handshaking() || phone.is_handshaking() {
            for _ in 0..2 {
                let mut wire = Vec::new();
                while phone.wants_write() {
                    phone.write_tls(&mut wire).unwrap();
                }
                tv.read_tls(&mut wire.as_slice()).unwrap();
                tv.process_new_packets().unwrap();
                wire.clear();
                while tv.wants_write() {
                    tv.write_tls(&mut wire).unwrap();
                }
                let mut wire = wire.as_slice();
                while !wire.is_empty() {
                    phone.read_tls(&mut wire).unwrap();
                    phone.process_new_packets().unwrap();
                }
            }
        }
        (tv, phone)
    }

    #[test]
    fn both_ends_and_the_formula_have_the_same_channel() {
        let (server, client) = pair();
        let mut seen = Vec::new();
        for suite in ["TLS13_AES_128_GCM_SHA256", "TLS13_AES_256_GCM_SHA384"] {
            let log = Arc::new(Log::default());
            let mut server = (*server).clone();
            server.key_log = log.clone();
            let mut provider = (**server.crypto_provider()).clone();
            let is_it = |s: &rustls::SupportedCipherSuite| format!("{:?}", s.suite()) == suite;
            provider.cipher_suites.retain(is_it);
            let mut client = (*client).clone();
            client.resumption = rustls::client::Resumption::disabled();
            // Only the order of the client decides here, so offer it one suite.
            let mut server_with = rustls::ServerConfig::builder_with_provider(provider.into())
                .with_protocol_versions(&[&rustls::version::TLS13])
                .unwrap()
                .with_no_client_auth()
                .with_cert_resolver(server.cert_resolver.clone());
            server_with.key_log = log.clone();
            let (tv, phone) = greet(server_with.into(), client.into());
            let own = channel(&tv).unwrap();
            let other = phone.export_keying_material([0; 32], LABEL.as_bytes(), None);
            assert_eq!(own, other.unwrap(), "no context is an empty one here");
            let secret = log.0.lock().unwrap().pop().unwrap();
            let sum = if secret.len() == 32 { &SHA256 } else { &SHA384 };
            assert_eq!(own.to_vec(), formula(&secret, sum));
            seen.push(own);
        }
        assert_ne!(seen[0], seen[1], "each connection has its own");
    }

    #[test]
    fn an_older_protocol_has_no_channel() {
        let (server, client) = pair();
        let provider = client.crypto_provider().clone();
        let old = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS12])
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(server.cert_resolver.clone());
        let (tv, _) = greet(old.into(), client);
        assert_eq!(channel(&tv), None);
    }
}
