// SPDX-License-Identifier: GPL-2.0-or-later
//! Lab tool: does the TLS library of a phone export the same bytes as the one of the TV?
//!
//! `setup_channel [PORT]` listens on the loopback address alone, on any free port without a
//! number. It makes a certificate for this run and prints its SHA-256. For each connection
//! it prints the 32 bytes that `setup::proof::channel` takes out of it, or why there are
//! none. It also sends them in the answer to any request, so that a test can compare them by
//! itself. A real TV never shows or sends them.
//!
//! The next lines are the proof and the number for the secret, the ID and the name of the
//! test vectors on this connection. The program goes on until somebody ends it.
use lumo_line::json::hex;
use lumo_phone::setup::proof::{LABEL, Secret, channel};
use rcgen::generate_simple_self_signed;
use ring::digest::{SHA256, digest};
use ring::hmac::{HMAC_SHA256, Key, sign};
use rustls::crypto::ring as provider;
use rustls::pki_types::PrivatePkcs8KeyDer;
use rustls::version::{TLS12, TLS13};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use std::error::Error;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const ID: &str = "lumo-remote-test";
const NAME: &str = "Pixel";

fn serve(config: Arc<ServerConfig>, socket: TcpStream) -> Result<(), Box<dyn Error>> {
    socket.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut stream = StreamOwned::new(ServerConnection::new(config)?, socket);
    while stream.conn.is_handshaking() {
        stream.conn.complete_io(&mut stream.sock)?;
    }
    let suite = stream.conn.negotiated_cipher_suite();
    println!("connection {:?}", suite.map(|suite| suite.suite()));
    let own = channel(&stream.conn);
    let text = own.map_or("none, this is not TLS 1.3".into(), |own| hex(&own));
    println!("channel    {text}");
    if let Some(own) = own {
        // Written out here, so that this does not only repeat what `proof` does.
        let mut bound = vec![0];
        bound.extend(own);
        for part in [ID, NAME] {
            bound.extend((part.len() as u16).to_be_bytes());
            bound.extend(part.as_bytes());
        }
        let secret = std::array::from_fn(|i| i as u8);
        let all = [b"lumo setup proof 1", &bound[..]].concat();
        let proof = hex(sign(&Key::new(HMAC_SHA256, &secret), &all).as_ref());
        let number = Secret::new(secret).check(&own, ID, NAME, &proof);
        println!("proof      {proof}");
        println!("number     {}", number.ok_or("the two sums differ")?);
    }
    // Some clients only agree on the encryption.
    if stream.read(&mut [0; 4096]).unwrap_or(0) > 0 {
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
            text.len()
        )?;
        stream.conn.send_close_notify();
        stream.flush()?;
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let port = std::env::args().nth(1).map_or(Ok(0), |port| port.parse())?;
    let new = generate_simple_self_signed(["lumo.local".to_owned()])?;
    let certificate = new.cert.der().clone();
    println!(
        "certificate {}",
        hex(digest(&SHA256, &certificate).as_ref())
    );
    let key = PrivatePkcs8KeyDer::from(new.signing_key.serialize_der());
    #[expect(
        deprecated,
        reason = "the TV uses this one, see `lumo_phone::identity`"
    )]
    let provider = Arc::new(provider::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&TLS13, &TLS12])?
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key.into())?;
    let config = Arc::new(config);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    println!("label      {LABEL}");
    println!("listens at {}", listener.local_addr()?);
    for socket in listener.incoming() {
        if let Err(error) = serve(config.clone(), socket?) {
            println!("ended      {error}");
        }
    }
    Ok(())
}
