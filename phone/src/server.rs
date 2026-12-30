// SPDX-License-Identifier: GPL-2.0-or-later
//! The door for phones: takes their connections and keeps a limited number of them.
//!
//! A new phone always gets in. If all places are taken, the connection that has rested
//! longest ends, and its phone opens another one for its next request. Whoever is slow
//! holds up nobody else, because nothing here waits.
//!
//! Phones look for the first address, so the server needs that one. Another program can have
//! one of the others, as Google's Cast receiver does with port 9000 if it starts first. The server
//! goes on without it and tries again from time to time.
use crate::connection::Connection;
use crate::http::Request;
#[cfg(test)]
use crate::reply::Reply;
use crate::reply::{Delivery, Pending};
use rustls::ServerConfig;
use std::io::{ErrorKind, Result};
use std::net::{SocketAddr, TcpListener};
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Several for each person at home, and some for other remotes.
const MOST: usize = 24;
/// When the system has no room for a connection, the next attempt is a little later.
const PAUSE: Duration = Duration::from_millis(100);
/// How long until the server asks again for an address that another program has.
const AGAIN: Duration = Duration::from_secs(30);

pub struct Server {
    config: Arc<ServerConfig>,
    listeners: Vec<TcpListener>,
    /// The addresses that another program has, and when to ask for them again.
    taken: Vec<SocketAddr>,
    again: Instant,
    connections: Vec<Connection>,
}

fn listen(address: &SocketAddr) -> Result<TcpListener> {
    let listener = TcpListener::bind(address)?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

impl Server {
    pub fn open(config: Arc<ServerConfig>, addresses: &[SocketAddr]) -> Result<Self> {
        let mut server = Self {
            config,
            listeners: Vec::new(),
            taken: addresses.to_vec(),
            again: Instant::now() + AGAIN,
            connections: Vec::new(),
        };
        if let Some(first) = addresses.first() {
            server.listeners.push(listen(first)?);
            server.taken.remove(0);
        }
        server.take();
        Ok(server)
    }

    /// Listen at the addresses that are free by now.
    fn take(&mut self) {
        self.taken.retain(|address| match listen(address) {
            Ok(listener) => {
                self.listeners.push(listener);
                false
            }
            Err(_) => true,
        });
    }

    /// The ports that phones cannot use at the moment.
    pub fn taken(&self) -> impl Iterator<Item = u16> {
        self.taken.iter().map(SocketAddr::port)
    }

    /// The files to wait for, and whether each one is for writing.
    pub fn files(&self) -> impl Iterator<Item = (BorrowedFd<'_>, bool)> {
        let listeners = self.listeners.iter().map(|l| (l.as_fd(), false));
        listeners.chain(self.connections.iter().map(Connection::file))
    }

    /// When a phone has had enough time.
    pub fn deadline(&self) -> Option<Instant> {
        let again = (!self.taken.is_empty()).then_some(self.again);
        let connections = self.connections.iter().map(Connection::next);
        connections.chain(again).min()
    }

    /// Answer everything that has arrived, and then let new phones in.
    pub(crate) fn go_on(
        &mut self,
        now: Instant,
        mut answer: impl FnMut(&Request, Option<Pending>) -> Delivery,
    ) {
        self.connections.retain_mut(|connection| {
            let mut answer = |request: &Request, pending, _: &_| answer(request, pending);
            connection.go_on(now, None, &mut answer).is_ok() && connection.deadline() > now
        });
        if !self.taken.is_empty() && self.again <= now {
            self.take();
            self.again = now + AGAIN;
        }
        for listener in &self.listeners {
            loop {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let new = Connection::new(stream, self.config.clone(), now);
                        make_room(&mut self.connections);
                        self.connections.extend(new);
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(_) => {
                        std::thread::sleep(PAUSE);
                        break;
                    }
                }
            }
        }
    }
}

/// End the connection that has rested longest, or the oldest if none is resting.
fn make_room(connections: &mut Vec<Connection>) {
    if connections.len() < MOST {
        return;
    }
    let order = |c: &Connection| (!c.is_resting(), c.since());
    let first = connections.iter().enumerate().min_by_key(|(_, c)| order(c));
    if let Some((place, _)) = first {
        connections.remove(place);
    }
}

#[cfg(test)]
mod tests;
