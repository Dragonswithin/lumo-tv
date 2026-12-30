// SPDX-License-Identifier: GPL-2.0-or-later
//! Lab tool: a phone that pairs with the code on the TV, without the app and without a radio.
//!
//! `setup_phone SOCKET ID NAME` reads one step per line and answers each with a line of JSON.
//! It follows `docs/bluetooth-setup.md` of Lumo Remote and does the sums by itself, so that it
//! cannot repeat a mistake of `lumo_phone::setup`. SOCKET belongs to a virtual radio. For each
//! link the tool connects there, sends the address and the channel out of the code, and gets
//! one byte with the value 1 as soon as the channel is open. After that both sides only carry
//! TLS.
//!
//! | Step | What it does |
//! | --- | --- |
//! | `code HEX` | Takes the 60 bytes that a camera read |
//! | `spoil` | Changes one bit of the secret, or back |
//! | `link`, `drop` | Opens a link and TLS 1.3 with the certificate of the code, or drops it |
//! | `prove`, `wait`, `finish`, `cancel` | The steps of the contract |
//! | `get PATH`, `key SET CODE` | Ordinary requests with the new key |
//! | `other FILE` | Asks for the power state with the key in this file |
//! | `keep FILE` | Adds the new key to this file, for a check that no log has it |
//! | `ended SECONDS` | Waits until the TV ends the link |
//!
//! It prints the number, because a phone shows it. It never prints the secret, a proof, a key
//! or the address. All of them end with the tool, except for a key after `keep`.
use lumo_line::json::{hex, read_hex};
use ring::digest::{SHA256, digest};
use ring::hmac::{HMAC_SHA256, Key, sign};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, ring as provider, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::version::TLS13;
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme,
    StreamOwned,
};
use serde_json::{Value, json};
use std::error::Error;
use std::fs::File;
use std::io::{ErrorKind, Read, Write, stdin};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const PATIENCE: Duration = Duration::from_secs(12);
const PATH: &str = "/lumo/setup";

/// Exactly the certificate whose digest is in the code.
#[derive(Debug)]
struct Pinned([u8; 32], Arc<CryptoProvider>);

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        if digest(&SHA256, end_entity).as_ref() == self.0 {
            return Ok(ServerCertVerified::assertion());
        }
        Err(CertificateError::ApplicationVerificationFailure.into())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(CertificateError::BadSignature.into())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        let known = &self.1.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signed, known)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.1.signature_verification_algorithms.supported_schemes()
    }
}

struct Phone {
    socket: String,
    id: String,
    name: String,
    code: Vec<u8>,
    link: Option<StreamOwned<ClientConnection, UnixStream>>,
    key: String,
}

impl Phone {
    fn part(&self, from: usize, to: usize) -> Result<&[u8]> {
        self.code.get(from..to).ok_or_else(|| "no code yet".into())
    }

    fn take(&mut self, digits: &str) -> Result<Value> {
        let code = read_hex(digits).ok_or("not hexadecimal")?;
        let [b'L', b'U', b'M', b'O', 1, channel, first, ..] = code[..] else {
            return Err("not a code of Lumo TV".into());
        };
        if code.len() != 60 || channel < 128 || first >> 6 != 3 {
            return Err("a damaged code".into());
        }
        let secret_is_new = self.code.get(12..28) != code.get(12..28);
        self.code = code;
        Ok(json!({"channel": channel, "new": secret_is_new}))
    }

    fn open(&mut self) -> Result<Value> {
        let start = Instant::now();
        self.link = None;
        let mut pipe = UnixStream::connect(&self.socket)?;
        pipe.set_read_timeout(Some(PATIENCE))?;
        pipe.set_write_timeout(Some(PATIENCE))?;
        pipe.write_all(&[self.part(6, 12)?, self.part(5, 6)?].concat())?;
        let mut answer = [0];
        if pipe.read_exact(&mut answer).is_err() || answer != [1] {
            return Ok(json!({"link": "none"}));
        }
        let channel = start.elapsed();
        #[expect(
            deprecated,
            reason = "the TV uses this one, see `lumo_phone::identity`"
        )]
        let provider = Arc::new(provider::default_provider());
        let pinned = Pinned(self.part(28, 60)?.try_into()?, provider.clone());
        let config = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&TLS13])?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(pinned))
            .with_no_client_auth();
        let name = ServerName::try_from("lumo.local")?;
        let mut link = StreamOwned::new(ClientConnection::new(Arc::new(config), name)?, pipe);
        while link.conn.is_handshaking() {
            if let Err(error) = link.conn.complete_io(&mut link.sock) {
                let why = match error.kind() {
                    ErrorKind::InvalidData => "another certificate",
                    _ => "lost",
                };
                return Ok(json!({"link": why}));
            }
        }
        self.link = Some(link);
        let ready = start.elapsed();
        Ok(json!({"link": "open", "channel_ms": channel.as_millis(), "ms": ready.as_millis()}))
    }

    fn request(&mut self, key: &str, uri: &str, body: &str) -> Result<(u16, Value)> {
        let link = self.link.as_mut().ok_or("no link")?;
        let method = if body.is_empty() { "GET" } else { "PUT" };
        let auth = match key {
            "" => String::new(),
            key => format!("AUTH: {key}\r\n"),
        };
        let length = body.len();
        let head = format!("{method} {uri} HTTP/1.1\r\nHost: lumo\r\n{auth}");
        write!(link, "{head}Content-Length: {length}\r\n\r\n{body}")?;
        link.flush()?;
        let (mut answer, mut piece) = (Vec::new(), [0; 1024]);
        loop {
            if let Ok(text) = std::str::from_utf8(&answer)
                && let Some((head, body)) = text.split_once("\r\n\r\n")
                && let Ok(body) = serde_json::from_str(body)
            {
                return Ok((head.get(9..12).ok_or("no status")?.parse()?, body));
            }
            match link.read(&mut piece)? {
                0 => return Err("the link ended".into()),
                count => answer.extend(&piece[..count]),
            }
        }
    }

    /// A step of the contract. The answer has its state, or why not.
    fn step(&mut self, key: &str, mut body: Value) -> Result<(Value, Value)> {
        body["VERSION"] = 1.into();
        let start = Instant::now();
        let (code, answer) = self.request(key, PATH, &body.to_string())?;
        let item = &answer["ITEM"];
        let word = if item["VERSION"] == 1 {
            &item["STATE"]
        } else {
            &answer["STATUS"]["RESULT"]
        };
        let ms = start.elapsed().as_millis();
        let line = json!({"code": code, "state": word, "ms": ms});
        Ok((line, item.clone()))
    }

    fn prove(&mut self) -> Result<Value> {
        let link = self.link.as_ref().ok_or("no link")?;
        let label = b"EXPERIMENTAL lumo setup 1";
        let channel = link.conn.export_keying_material([0; 32], label, None)?;
        let mut bound = [&[0][..], &channel].concat();
        for text in [&self.id, &self.name] {
            bound.extend((text.len() as u16).to_be_bytes());
            bound.extend(text.as_bytes());
        }
        let secret = Key::new(HMAC_SHA256, self.part(12, 28)?);
        let sum = |label: &[u8]| sign(&secret, &[label, &bound].concat());
        let proof = hex(sum(b"lumo setup proof 1").as_ref());
        let first = sum(b"lumo setup number 1").as_ref()[..4].try_into()?;
        let number = format!("{:04}", u32::from_be_bytes(first) % 10_000);
        let body = json!({"OP": "PROVE", "DEVICE_ID": self.id, "DEVICE_NAME": self.name,
            "PROOF": proof});
        let (mut line, _) = self.step("", body)?;
        if line["state"] == "ASKING" {
            line["number"] = number.into();
        }
        Ok(line)
    }

    fn ask(&mut self, key: &str, uri: &str, body: &str) -> Result<Value> {
        let start = Instant::now();
        let (code, answer) = self.request(key, uri, body)?;
        let ms = start.elapsed().as_millis();
        Ok(json!({"code": code, "state": answer["STATUS"]["RESULT"], "ms": ms}))
    }

    fn ended(&mut self, seconds: u64) -> Result<Value> {
        let start = Instant::now();
        let link = self.link.as_mut().ok_or("no link")?;
        link.sock
            .set_read_timeout(Some(Duration::from_secs(seconds)))?;
        let ended = match link.read(&mut [0; 1]) {
            Ok(0) => true,
            Ok(_) => return Err("something nobody asked for".into()),
            Err(error) => !matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut),
        };
        if ended {
            self.link = None;
        }
        Ok(json!({"ended": ended, "ms": start.elapsed().as_millis()}))
    }

    fn act(&mut self, line: &str) -> Result<Value> {
        let words: Vec<_> = line.split_whitespace().collect();
        let key = self.key.clone();
        match words[..] {
            ["code", digits] => self.take(digits),
            ["spoil"] => {
                *self.code.get_mut(12).ok_or("no code yet")? ^= 1;
                Ok(json!({"spoil": true}))
            }
            ["link"] => self.open(),
            ["drop"] => {
                self.link = None;
                Ok(json!({"link": "dropped"}))
            }
            ["prove"] => self.prove(),
            ["wait"] => {
                let (line, item) = self.step("", json!({"OP": "WAIT"}))?;
                if let Some(key) = item["AUTH_TOKEN"].as_str() {
                    self.key = key.into();
                }
                Ok(line)
            }
            ["finish"] => {
                let (mut line, item) = self.step(&key, json!({"OP": "FINISH"}))?;
                let is_whole = ["NAME", "MODEL", "SERIAL"]
                    .iter()
                    .all(|f| item[f].is_string());
                line["whole"] = is_whole.into();
                Ok(line)
            }
            ["cancel"] => Ok(self.step("", json!({"OP": "CANCEL"}))?.0),
            ["get", uri] => self.ask(&key, uri, ""),
            ["key", set, code] => {
                let press = json!({"CODESET": set.parse::<u8>()?, "CODE": code.parse::<u8>()?,
                    "ACTION": "KEYPRESS"});
                let body = json!({ "KEYLIST": [press] }).to_string();
                self.ask(&key, "/key_command/", &body)
            }
            ["other", file] => {
                let other = std::fs::read_to_string(file)?;
                self.ask(other.trim(), "/state/device/power_mode", "")
            }
            ["keep", file] => {
                let key = Some(&key)
                    .filter(|key| !key.is_empty())
                    .ok_or("no key yet")?;
                writeln!(File::options().append(true).open(file)?, "{key}")?;
                Ok(json!({"kept": true}))
            }
            ["ended", seconds] => self.ended(seconds.parse()?),
            _ => Err("no such step".into()),
        }
    }
}

fn main() -> Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [socket, id, name] = &arguments[..] else {
        return Err("usage: setup_phone SOCKET ID NAME".into());
    };
    let mut phone = Phone {
        socket: socket.clone(),
        id: id.clone(),
        name: name.clone(),
        code: Vec::new(),
        link: None,
        key: String::new(),
    };
    for line in stdin().lines() {
        let answer = phone.act(&line?);
        println!(
            "{}",
            answer.unwrap_or_else(|e| json!({"failed": e.to_string()}))
        );
    }
    Ok(())
}
