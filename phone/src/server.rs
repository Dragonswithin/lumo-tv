// SPDX-License-Identifier: GPL-2.0-or-later
//! The door for phones: takes their connections and keeps a limited number of them.
//!
//! A new phone always gets in. If all places are taken, the connection that has rested
//! longest ends, and its phone opens another one for its next request. Whoever is slow
//! holds up nobody else, because nothing here waits.
use crate::connection::Connection;
use crate::http::Request;
use crate::reply::Reply;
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

pub struct Server {
    config: Arc<ServerConfig>,
    listeners: Vec<TcpListener>,
    connections: Vec<Connection>,
}

impl Server {
    pub fn open(config: Arc<ServerConfig>, addresses: &[SocketAddr]) -> Result<Self> {
        let listen = |address: &SocketAddr| {
            let listener = TcpListener::bind(address)?;
            listener.set_nonblocking(true)?;
            Ok(listener)
        };
        Ok(Self {
            config,
            listeners: addresses.iter().map(listen).collect::<Result<_>>()?,
            connections: Vec::new(),
        })
    }

    /// The files to wait for, and whether each one is for writing.
    pub fn files(&self) -> impl Iterator<Item = (BorrowedFd<'_>, bool)> {
        let listeners = self.listeners.iter().map(|l| (l.as_fd(), false));
        listeners.chain(self.connections.iter().map(Connection::file))
    }

    /// When a phone has had enough time.
    pub fn deadline(&self) -> Option<Instant> {
        self.connections.iter().map(Connection::deadline).min()
    }

    /// Answer everything that has arrived, and then let new phones in.
    pub fn go_on(&mut self, now: Instant, mut answer: impl FnMut(&Request) -> Reply) {
        self.connections.retain_mut(|connection| {
            connection.go_on(now, &mut answer).is_ok() && connection.deadline() > now
        });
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
