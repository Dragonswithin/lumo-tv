// SPDX-License-Identifier: GPL-2.0-or-later
//! Service owns the deadlines and the waiting request of each controller.
//! Only the cursor in use goes to the slow reader. No TV work waits on it.
use super::*;
use crate::pages::{PhoneSelection, Visit};
use lumo_line::mailbox::{Mailbox, mailbox};
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::mpsc::{SyncSender, sync_channel};

const LIFE: Duration = Duration::from_secs(30);

struct Cursor {
    handle: String,
    catalog: Catalog,
    until: Instant,
    queued: Option<Request>,
    selection: Option<Box<PhoneSelection>>,
}

struct Work {
    request: Request,
    reader: Box<dyn Library>,
    catalog: Catalog,
    local: bool,
    generation: u64,
}

struct Returned {
    work: Work,
    data: Value,
    selection: Option<Box<PhoneSelection>>,
}

impl Work {
    fn run(mut self) -> Returned {
        let mut selection = None;
        let mut data = if self.request.body["OP"] == "PLAY" {
            // The accepted operation prepares the destination here. Base
            // requests this exact page after any previous item has ended.
            let mut staged = Visit::new(self.request.ticket).local_only(self.local);
            let data = self.catalog.play(
                self.reader.as_mut(),
                self.local,
                &self.request.body,
                &mut staged,
            );
            selection = staged.pending_phone.take();
            data
        } else {
            self.catalog.read(
                self.reader.as_mut(),
                self.local,
                &self.request.body,
                self.request.cap(),
            )
        };
        // Base reports loss before it grants a new mount. A late reply
        // from this cursor must not invalidate the replacement.
        if !self.catalog.connected() {
            self.catalog.forget_usb();
            selection = None;
            data = json!({"STATE":"STALE"});
        } else if self.catalog.uses_usb()
            && matches!(
                data["STATE"].as_str(),
                Some("OPEN" | "PAGE" | "TITLE" | "ART")
            )
        {
            // Private to Base. Never an account, drive name or path.
            data["USB"] = true.into();
        }
        Returned {
            work: self,
            data,
            selection,
        }
    }
}

pub(crate) struct Lane {
    send: SyncSender<Work>,
    answers: Mailbox<Returned>,
    // At most two active handles. Never bring a closed visit back for
    // a request already on the separate page socket.
    cursors: Vec<Cursor>,
    ended: std::collections::VecDeque<(String, Instant)>,
    reader: Option<Box<dyn Library>>,
    generation: u64,
    local: bool,
    running: bool,
    initialized: bool,
}

impl AsFd for Lane {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.answers.as_fd()
    }
}

impl Lane {
    pub fn drain(&mut self, socket: &mut Server) {
        if let Some(done) = self.answers.take() {
            self.running = false;
            socket.disconnect(done.work.request.client);
        }
    }
    pub fn start() -> io::Result<Self> {
        let (send, recv) = sync_channel::<Work>(1);
        let (mut out, answers) = mailbox()?;
        std::thread::Builder::new()
            .name("phone-library".into())
            .spawn(move || {
                while let Ok(work) = recv.recv() {
                    out.put(work.run());
                }
            })?;
        Ok(Self {
            send,
            answers,
            cursors: vec![],
            ended: Default::default(),
            reader: None,
            generation: 0,
            local: false,
            running: false,
            initialized: false,
        })
    }

    pub fn clear(&mut self, socket: &mut Server) {
        self.generation = self.generation.wrapping_add(1);
        self.reader = None;
        self.initialized = false;
        self.ended.clear();
        for cursor in self.cursors.drain(..) {
            if let Some(request) = cursor.queued {
                socket.disconnect(request.client)
            }
        }
    }

    pub fn sources(&mut self, socket: &mut Server, local: bool, reader: Option<Box<dyn Library>>) {
        if self.initialized {
            self.clear(socket);
        }
        self.local = local;
        self.initialized = true;
        self.reader = reader;
    }

    pub fn timeout(&self) -> Duration {
        let now = Instant::now();
        self.cursors
            .iter()
            .map(|c| {
                let end = c.catalog.expiry().map_or(c.until, |s| s.min(c.until));
                c.selection.as_ref().map_or(end, |p| p.expires.min(end))
            })
            .min()
            .map_or(LIFE, |expiry| expiry.saturating_duration_since(now))
    }

    fn end(&mut self, socket: &mut Server, handle: String, now: Instant) {
        if let Some(i) = self.cursors.iter().position(|c| c.handle == handle)
            && let Some(request) = self.cursors.remove(i).queued
        {
            socket.disconnect(request.client)
        }
        if self.ended.len() == 32 {
            self.ended.pop_front();
        }
        self.ended.push_back((handle, now + LIFE));
    }

    pub fn control(&mut self, socket: &mut Server, line: &str, now: Instant) -> bool {
        let Ok(fields) = serde_json::from_str::<Value>(line) else {
            return false;
        };
        if !handle(&fields["visit"]) || fields.as_object().is_none_or(|o| o.len() != 2) {
            return false;
        }
        let id = fields["visit"].as_str().unwrap();
        match fields["order"].as_str() {
            Some("library-end") => self.end(socket, id.into(), now),
            Some("library-touch") => {
                if let Some(cursor) = self
                    .cursors
                    .iter_mut()
                    .find(|c| c.handle == id && c.until > now)
                {
                    cursor.until = now + LIFE;
                }
            }
            _ => return false,
        }
        true
    }

    pub fn expire(&mut self, socket: &mut Server, now: Instant) {
        self.ended.retain(|(_, until)| now < *until);
        while let Some(c) = self.cursors.iter().find(|c| c.until <= now) {
            self.end(socket, c.handle.clone(), now);
        }
        for cursor in &mut self.cursors {
            if cursor.selection.as_ref().is_some_and(|p| p.expires <= now) {
                cursor.selection = None;
            }
            cursor.catalog.expire(now)
        }
    }

    pub fn selection(&mut self, name: &str) -> Option<Box<PhoneSelection>> {
        self.cursors
            .iter_mut()
            .find(|c| c.selection.as_ref().is_some_and(|p| p.name == name))?
            .selection
            .take()
    }

    pub fn queue(&mut self, socket: &mut Server, request: Request, now: Instant) {
        let handle = request.body["VISIT"].as_str().unwrap();
        if self.ended.iter().any(|(id, _)| id == handle) {
            respond(socket, request.client, &json!({"STATE":"STALE"}));
            return;
        }
        let mut cursor = if let Some(i) = self.cursors.iter().position(|c| c.handle == handle) {
            self.cursors.remove(i)
        } else if self.cursors.len() < 2 {
            Cursor {
                handle: handle.into(),
                catalog: Catalog::default(),
                until: now + LIFE,
                queued: None,
                selection: None,
            }
        } else {
            respond(socket, request.client, &json!({"STATE":"BUSY"}));
            return;
        };
        cursor.until = now + LIFE;
        cursor.selection = None;
        if let Some(prior) = cursor.queued.replace(request) {
            socket.disconnect(prior.client)
        }
        self.cursors.push(cursor);
    }

    pub fn follow(&mut self, socket: &mut Server, room: &super::super::Room) -> io::Result<()> {
        self.expire(socket, Instant::now());
        if let Some(Returned {
            work,
            data,
            selection,
        }) = self.answers.take()
        {
            self.running = false;
            let request = work.request;
            if self.generation == work.generation && room.ticket == request.ticket {
                self.reader = Some(work.reader);
                if let Some(cursor) = self
                    .cursors
                    .iter_mut()
                    .find(|c| c.handle == request.body["VISIT"])
                {
                    cursor.catalog.finish(work.catalog);
                    if cursor.queued.is_none() && socket.has(request.client) {
                        cursor.selection = selection;
                        respond(socket, request.client, &data);
                    } else {
                        socket.disconnect(request.client)
                    }
                } else {
                    socket.disconnect(request.client);
                }
            } else {
                socket.disconnect(request.client);
            }
        }
        if !self.initialized || self.running {
            return Ok(());
        }
        for cursor in &mut self.cursors {
            let Some(request) = cursor.queued.take() else {
                continue;
            };
            if !socket.has(request.client) {
                continue;
            }
            let Some(reader) = self.reader.take() else {
                respond(socket, request.client, &json!({"STATE":"UNAVAILABLE"}));
                continue;
            };
            let job = Work {
                catalog: cursor.catalog.dispatch(&request.body),
                request,
                reader,
                local: self.local,
                generation: self.generation,
            };
            self.send
                .try_send(job)
                .map_err(|_| io::ErrorKind::BrokenPipe)?;
            self.running = true;
            break;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{logins::tests::Room, sample::Sample};
    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn request(id: &str, client: u64) -> Request {
        Request {
            client,
            ticket: 7,
            radio: false,
            body: json!({"VISIT":id,"REF":"ROOT"}),
        }
    }

    #[test]
    fn two_slots_keep_only_the_latest_request_and_end_without_another_read() {
        let lab = Room::new("cursor-life");
        let mut socket = Server::private(&lab.0).unwrap();
        let mut lane = Lane::start().unwrap();
        let now = Instant::now();
        for i in 1..11 {
            lane.queue(&mut socket, request(A, i), now);
            lane.queue(&mut socket, request(B, i + 100), now);
        }
        assert_eq!(lane.cursors.len(), 2);
        assert_eq!(lane.cursors[0].queued.as_ref().unwrap().client, 10);
        assert_eq!(lane.cursors[1].queued.as_ref().unwrap().client, 110);
        let touch = json!({"order":"library-touch","visit":A}).to_string();
        assert!(lane.control(&mut socket, &touch, now + Duration::from_secs(5)));
        lane.expire(&mut socket, now + LIFE);
        assert_eq!(lane.cursors.len(), 1);
        assert_eq!(lane.cursors[0].handle, A);
        let cancel = json!({"order":"library-end","visit":A}).to_string();
        assert!(lane.control(&mut socket, &cancel, now + LIFE));
        lane.queue(&mut socket, request(A, 11), now + LIFE);
        assert!(lane.cursors.is_empty());
        lane.expire(&mut socket, now + LIFE * 2);
        assert!(lane.ended.is_empty());
        lane.sources(&mut socket, false, Sample::default().phone_reader());
        lane.queue(&mut socket, request(B, 12), now + LIFE * 2);
        let before = lane.generation;
        lane.sources(&mut socket, true, None);
        assert_ne!(before, lane.generation);
        assert!(lane.cursors.is_empty() && lane.reader.is_none());
    }
}
