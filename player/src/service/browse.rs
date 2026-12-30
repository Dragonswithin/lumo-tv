// SPDX-License-Identifier: GPL-2.0-or-later
//! An independent request from Base, bound to the open TV visit. There is
//! no way to enter Player, choose a settings row, or change an account here.
mod lane;
use super::{Server, Service, catalog::Catalog};
use crate::library::{Account, Library, Special};
pub(super) use lane::Lane;
use serde_json::{Value, json};
use std::io;
use std::time::{Duration, Instant};

pub(super) struct Request {
    pub client: u64,
    pub ticket: u64,
    radio: bool,
    body: Value,
}

fn handle(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        s.len() == 32
            && s.bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    })
}

impl Request {
    fn read(client: u64, text: &str) -> Option<Self> {
        let mut parts = text.splitn(4, ' ');
        if parts.next()? != "library" {
            return None;
        }
        let ticket = parts.next()?.parse().ok()?;
        let radio = match parts.next()? {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        let data = parts.next()?;
        let body: Value = serde_json::from_str(data).ok()?;
        let fields = body.as_object()?.len();
        if ticket == 0
            || fields != lumo_line::json::read(data)?.len()
            || body["VERSION"] != 1
            || !handle(&body["VISIT"])
            || !matches!(body["SEQ"].as_u64(), Some(1..=4_294_967_295))
        {
            return None;
        }
        let item = handle(&body["REF"]);
        let page = body["LIMIT"]
            .as_u64()
            .is_some_and(|n| n >= 1 && n <= if radio { 8 } else { 20 })
            && body["OFFSET"].as_u64().is_some_and(|n| n <= 5000);
        match body["OP"].as_str()? {
            "LIST" if (item || body["REF"] == "ROOT") && fields == 7 && page => {}
            "SEARCH"
                if item
                    && fields == 8
                    && page
                    && body["QUERY"]
                        .as_str()
                        .is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= 128) => {}
            "TITLE" if item && fields == 5 => {}
            "ART" if !radio && item && fields == 5 => {}
            "PLAY"
                if item
                    && fields == 7
                    && handle(&body["LIST"])
                    && matches!(body["MODE"].as_str(), Some("START" | "RESUME")) => {}
            _ => return None,
        }
        Some(Self {
            client,
            ticket,
            radio,
            body,
        })
    }

    fn cap(&self) -> usize {
        // Reserve the phone's HTTP JSON envelope, including a ten-digit SEQ.
        (if self.radio {
            4096
        } else if self.body["OP"] == "ART" {
            34 * 1024
        } else {
            16384
        }) - 160
    }
}

pub(super) fn respond(socket: &mut Server, client: u64, data: &Value) {
    socket.say(client, &format!("{data}\n{{\"done\":\"page\"}}"));
}

impl Service {
    pub(super) fn browse(
        &mut self,
        socket: &mut Server,
        client: u64,
        text: &str,
    ) -> io::Result<()> {
        let Some(request) = Request::read(client, text) else {
            respond(socket, client, &json!({"STATE":"UNAVAILABLE"}));
            return Ok(());
        };
        let Some(_room) = self
            .room
            .as_ref()
            .filter(|r| r.ticket == request.ticket && r.owner != client && socket.has(r.owner))
        else {
            respond(socket, client, &json!({"STATE":"CLOSED"}));
            return Ok(());
        };
        // A running item stays in place during the live membership check.
        // Only Base can then choose Back and open the prepared page.
        self.browsers.queue(socket, request, Instant::now());
        Ok(())
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Accounts([Option<Account>; 3]);

impl Accounts {
    pub(super) fn read(library: &dyn Library) -> Self {
        let [music, photos] = Special::ALL.map(|s| library.special_account(s));
        Self(
            [Some(library.main_account()), photos, music]
                .map(|a| a.filter(|a| matches!(a, Account::SignedIn { .. }))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{logins::tests::Room, sample::Sample};
    use lumo_line::{page, player::Order, server};
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixStream,
    };
    const A: &str = "0000000000000000000000000000000a";
    const B: &str = "0000000000000000000000000000000b";

    fn root() -> Value {
        json!({"VERSION":1,"OP":"LIST","REF":"ROOT","VISIT":A,"SEQ":1,"LIMIT":8,"OFFSET":0})
    }
    #[test]
    fn library_job_runs_on_the_private_service_and_only_for_the_open_tv_visit() {
        let lab = Room::new("lib-page");
        let mut server = Server::private(&lab.0).unwrap();
        let connect = || BufReader::new(UnixStream::connect(server::socket(&lab.0)).unwrap());
        let mut owner = connect();
        let mut svc = Service::new(
            Box::new(Sample::default()),
            lab.0.join("media"),
            server::user_of(owner.get_ref()).unwrap(),
            lab.access(),
        )
        .unwrap();
        let mut ask = |s: &mut Service, ticket: u64, body: &Value| {
            let mut client = connect();
            let line = page::Order::Page(format!("library {ticket} 1 {body}")).line();
            writeln!(client.get_mut(), "{line}").unwrap();
            let until = Instant::now() + Duration::from_secs(2);
            loop {
                s.run(&mut server).unwrap();
                if lumo_line::wait(
                    &[std::os::fd::AsFd::as_fd(client.get_ref())],
                    Duration::from_millis(2),
                )
                .unwrap()[0]
                {
                    break;
                }
                assert!(Instant::now() < until);
            }
            let mut first = String::new();
            client.read_line(&mut first).unwrap();
            let mut last = String::new();
            client.read_line(&mut last).unwrap();
            assert_eq!(last, "{\"done\":\"page\"}\n");
            serde_json::from_str::<Value>(&first).unwrap()
        };
        assert_eq!(ask(&mut svc, 19, &root())["STATE"], "CLOSED");
        writeln!(owner.get_mut(), "{}", Order::Visit(19, None).line()).unwrap();
        let sources = ask(&mut svc, 19, &root());
        assert_eq!(sources["STATE"], "PAGE");
        let source = &sources["ROWS"][0]["REF"];
        let mut q = json!({"VERSION":1,"VISIT":A,"SEQ":2,"OP":"SEARCH","REF":source,"QUERY":"Blue Hour","OFFSET":0,"LIMIT":8});
        let found = ask(&mut svc, 19, &q);
        assert_eq!(found["ROWS"][0]["NAME"], "Blue Hour");
        q["VISIT"] = B.into();
        assert_eq!(ask(&mut svc, 19, &q)["STATE"], "STALE");
        let title =
            json!({"VERSION":1,"VISIT":A,"SEQ":3,"OP":"TITLE","REF":found["ROWS"][0]["REF"]});
        assert_eq!(ask(&mut svc, 19, &title)["STATE"], "TITLE");
        assert_eq!(ask(&mut svc, 20, &title)["STATE"], "CLOSED");
        drop(owner);
        assert_eq!(ask(&mut svc, 19, &title)["STATE"], "CLOSED");
        assert!(svc.transport.playing().is_none());
    }

    #[test]
    fn library_job_rechecks_source_and_local_only_and_drops_old_cursors() {
        let mut sample = Sample::default();
        let request = Request::read(2, &format!("library 42 1 {}", root())).unwrap();
        let mut local = Catalog::default();
        assert_eq!(
            local.read(&mut sample, true, &request.body, request.cap())["ROWS"],
            json!([])
        );
        let accounts = Accounts::read(&sample);
        sample.sign_out().unwrap();
        assert!(accounts != Accounts::read(&sample));
        let mut too_many = root();
        too_many["LIMIT"] = 9.into();
        assert!(Request::read(1, &format!("library 42 1 {too_many}")).is_none());
        assert!(Request::read(1, &format!("library 42 0 {too_many}")).is_some());
    }
}

#[cfg(test)]
mod launch_tests;
