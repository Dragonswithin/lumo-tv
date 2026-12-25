// SPDX-License-Identifier: GPL-2.0-or-later
//! A lab tool for the bare system in the emulator. It is never part of a TV.
//!
//! It looks at the network from the outside, like any other program. Each argument is one
//! step, and one line follows for each:
//!
//! - `links`: the interfaces, their addresses and the routers.
//! - `name:HOST`: the addresses of a host, found with `/etc/resolv.conf`.
//! - `get:HOST:PORT`: connect with TCP, ask for a page and print the last line of it.
//! - `order:JSON`: give `lumo-net` an order and print what it says until that is done.
//! - `listen:MS`: print what `lumo-net` says to everybody.
//! - `chip:FOLDER`: give the radio chip its firmware from this folder.
//! - `clock`: the time of the system.
//! - `written:PATH`: when a file was written, by the same clock.
//! - `pauses:COUNT`: how long so many pauses of 50 us take, and how many lengths they have.
//! - `wait:MS`: a pause.
use lumo_net::chip;
use lumo_net::link::{addresses, links, routers};
use lumo_net::netlink::Netlink;
use std::io::{BufRead, BufReader, Read, Result, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

fn look() -> Result<String> {
    let mut kernel = Netlink::open(libc::NETLINK_ROUTE)?;
    let mut text = String::new();
    for link in links(&mut kernel)? {
        let state = match (link.up, link.carrier) {
            (false, _) => "off",
            (true, false) => "no carrier",
            (true, true) => "carrier",
        };
        text += &format!("{} {state}", link.name);
        for found in addresses(&mut kernel, link.index)? {
            text += &format!(" {}/{}", found.address, found.prefix);
        }
        text += "; ";
    }
    for (index, router, metric) in routers(&mut kernel)? {
        text += &format!("router {router} over {index} metric {metric}; ");
    }
    Ok(text)
}

fn get(place: &str) -> Result<String> {
    let start = Instant::now();
    let mut addresses = place.to_socket_addrs()?;
    let address = addresses.next().ok_or(std::io::ErrorKind::NotFound)?;
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))?;
    let own = stream.local_addr()?.ip();
    let time = start.elapsed().as_millis();
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(b"GET / HTTP/1.0\r\n\r\n")?;
    let mut page = String::new();
    stream.read_to_string(&mut page)?;
    let last = page.lines().last().unwrap_or("nothing");
    Ok(format!("{own} -> {address} after {time} ms: {last}"))
}

/// Speak with `lumo-net` for at most this time.
fn speak(order: Option<&str>, time: Duration) -> Result<String> {
    let start = Instant::now();
    let mut stream = UnixStream::connect("/tmp/lumo-net/socket")?;
    if let Some(order) = order {
        stream.write_all(format!("{order}\n").as_bytes())?;
    }
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let mut text = String::new();
    while let Some(left) = time
        .checked_sub(start.elapsed())
        .filter(|left| !left.is_zero())
    {
        stream.set_read_timeout(Some(left))?;
        let Some(Ok(line)) = lines.next() else {
            break;
        };
        text += &format!("\n  {:.3} {line}", start.elapsed().as_secs_f64());
        if order.is_some() && (line.contains("\"done\"") || line.contains("\"failed\"")) {
            break;
        }
    }
    Ok(text)
}

fn step(name: &str, value: &str) -> Result<String> {
    Ok(match name {
        "links" => look()?,
        "name" => {
            let start = Instant::now();
            let found: Vec<_> = (value, 0).to_socket_addrs()?.map(|a| a.ip()).collect();
            format!("{found:?} after {} ms", start.elapsed().as_millis())
        }
        "get" => get(value)?,
        "order" => speak(Some(value), Duration::from_secs(60))?,
        "listen" => {
            let time = value.parse().unwrap_or(1000);
            speak(None, Duration::from_millis(time))?
        }
        "chip" => {
            let start = Instant::now();
            chip::prepare(Path::new(value))?;
            format!("ready after {} ms", start.elapsed().as_millis())
        }
        "clock" => {
            let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
            format!("{:.3}", time.unwrap_or_default().as_secs_f64())
        }
        "written" => {
            let time = std::fs::metadata(value)?.modified()?;
            let time = time.duration_since(SystemTime::UNIX_EPOCH);
            format!("{:.3}", time.unwrap_or_default().as_secs_f64())
        }
        "pauses" => {
            let start = Instant::now();
            let mut lengths = std::collections::BTreeMap::new();
            for _ in 0..value.parse().unwrap_or(0) {
                let pause = Instant::now();
                std::thread::sleep(Duration::from_micros(50));
                *lengths.entry(pause.elapsed().as_nanos()).or_insert(0) += 1;
            }
            let most = lengths.values().max().copied().unwrap_or(0);
            let time = start.elapsed().as_millis();
            let (first, last) = (lengths.keys().next(), lengths.keys().last());
            let count = lengths.len();
            format!(
                "{time} ms, {count} lengths from {first:?} to {last:?} ns, one up to {most} times"
            )
        }
        "wait" => {
            std::thread::sleep(Duration::from_millis(value.parse().unwrap_or(0)));
            "waited".into()
        }
        _ => "unknown step".into(),
    })
}

fn main() {
    for argument in std::env::args().skip(1) {
        let (name, value) = argument.split_once(':').unwrap_or((&argument, ""));
        match step(name, value) {
            Ok(text) => println!("{argument} = {text}"),
            Err(e) => println!("{argument} FAILED {e}"),
        }
    }
}
