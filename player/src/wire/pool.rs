// SPDX-License-Identifier: GPL-2.0-or-later
//! A server's finite read-only GETs share at most three sockets. A
//! different origin or sign-in always creates a different pool.
use super::*;
use std::sync::{Condvar, Mutex};

const LIMIT: usize = 3;
const IDLE: Duration = Duration::from_secs(30);

#[derive(Default)]
struct State {
    active: usize,
    generation: u64,
    idle: Vec<(Instant, BufReader<Channel>)>,
    timer: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Clone, Default)]
pub(super) struct Pool(Arc<Shared>);

impl Pool {
    pub(super) fn close(&self) {
        if let Ok(mut state) = self.0.state.lock() {
            state.idle.clear();
            state.generation = state.generation.wrapping_add(1);
            self.0.changed.notify_all();
        }
    }

    fn expire(&self) -> bool {
        let shared = Arc::downgrade(&self.0);
        std::thread::Builder::new()
            .name("idle-http".into())
            .spawn(move || {
                let mut wait = IDLE;
                loop {
                    std::thread::sleep(wait);
                    let Some(inner) = shared.upgrade() else {
                        return;
                    };
                    let Ok(mut state) = inner.state.lock() else {
                        return;
                    };
                    let now = Instant::now();
                    state.idle.retain(|(expires, _)| *expires > now);
                    let Some((first, _)) = state.idle.first() else {
                        state.timer = false;
                        return;
                    };
                    wait = *first - now;
                }
            })
            .is_ok()
    }

    pub(super) fn get(
        &self,
        client: &Client,
        path: &str,
        most: u64,
        until: Instant,
    ) -> Result<Vec<u8>> {
        let target = client.origin.path(path)?;
        let mut head = format!(
            "GET {target} HTTP/1.1\r\nHost: {}\r\nAccept-Encoding: identity\r\nConnection: keep-alive\r\n",
            client.origin.authority
        );
        if let Some(auth) = &client.auth {
            head += &format!("Authorization: {auth}\r\n");
        }
        head += "\r\n";
        let (generation, spare) = {
            let mut state = self.0.state.lock().map_err(|_| bad())?;
            let generation = state.generation;
            while state.active == LIMIT {
                state = self
                    .0
                    .changed
                    .wait_timeout(state, remaining(until)?)
                    .map_err(|_| bad())?
                    .0;
                if generation != state.generation {
                    return Err(ErrorKind::Interrupted.into());
                }
            }
            state.active += 1;
            state.idle.retain(|(expires, _)| *expires > Instant::now());
            (generation, state.idle.pop().map(|(_, socket)| socket))
        };
        let mut kept = None;
        let result = (|| {
            let ask = |mut source: BufReader<Channel>| {
                source.get_mut().socket().until = until;
                source.get_mut().request(head.as_bytes(), b"")?;
                response(source, None)
            };
            remaining(until)?;
            let mut answer = match spare.map(ask) {
                Some(Ok(answer)) => answer,
                // The server may have retired a socket while it was idle.
                // Retry once before the reply. Refusals are final.
                Some(Err(e))
                    if !matches!(
                        e.kind(),
                        ErrorKind::UnexpectedEof
                            | ErrorKind::ConnectionReset
                            | ErrorKind::BrokenPipe
                            | ErrorKind::NotConnected
                    ) =>
                {
                    return Err(e);
                }
                _ => ask(BufReader::with_capacity(32 * 1024, client.connect(until)?))?,
            };
            let mut bytes = Vec::new();
            answer.by_ref().take(most + 1).read_to_end(&mut bytes)?;
            remaining(until)?;
            if bytes.len() as u64 > most {
                return Err(bad());
            }
            if answer.persistent && answer.reader.buffer().is_empty() {
                kept = Some(answer.reader);
            }
            Ok(bytes)
        })();
        let mut state = self.0.state.lock().map_err(|_| bad())?;
        state.active -= 1;
        if let Some(socket) = kept
            && state.generation == generation
            && (state.timer || self.expire())
        {
            state.timer = true;
            state.idle.push((Instant::now() + IDLE, socket));
        }
        self.0.changed.notify_one();
        result
    }
}
