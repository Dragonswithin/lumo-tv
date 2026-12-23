// SPDX-License-Identifier: GPL-2.0-or-later
//! What the tests of Lumo's manager share. Nothing here touches a real TV.
//!
//! `Scratch` is a folder that goes away with its test. The TV is the synthetic one of
//! the other Home tests (home/synthetic.rs). It keeps a returned key in its list of
//! changes, as `RETURNED`. `Glass` is a window without a screen. It carries out an order
//! only when the test calls `answer`, like a slow TV. room.rs puts them together.
#![allow(dead_code)]
pub mod room;
#[path = "../../../synthetic.rs"]
pub mod synthetic;

use lumo_home::status::Refusal;
use lumo_home::tv::{Reply, Tv};
use lumo_service::file::Folder;
use lumo_service::television::Host;
use lumo_service::window::Window;
use serde_json::Value;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use synthetic::Synthetic;

pub const RETURNED: &str = "app/key/delegate";

impl Host for Synthetic {
    fn give_back(&mut self, keys: &Value) -> Result<(), Refusal> {
        self.write(RETURNED, "", keys)
    }
}

pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("lumo-service-{}-{next}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Lumo's own folder on the card.
    pub fn folder(&self) -> Rc<Folder> {
        Rc::new(Folder::open(&self.path("lumo")).unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn result(reply: &Reply) -> &str {
    reply.body["STATUS"]["RESULT"].as_str().unwrap()
}

/// Every file below a folder, as one text.
pub fn contents(folder: &Path) -> String {
    let entries = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path());
    let texts = entries.map(|path| match path.is_dir() {
        true => contents(&path),
        false => String::from_utf8_lossy(&fs::read(path).unwrap()).into_owned(),
    });
    texts.collect()
}

#[derive(Clone, Copy)]
enum Order {
    Show(u32),
    Hide,
    TakeOver,
}

#[derive(Default)]
pub struct Glass {
    /// The picture that someone in front of the TV can see.
    pub visible: Option<u32>,
    /// How often the window has taken the TV's connection for picture and sound.
    pub taken: usize,
    /// What the window has been told and not done yet.
    order: Option<(Order, Instant)>,
    /// The size of the last picture.
    pub size: usize,
    /// Every order fails from now on.
    pub broken: bool,
    /// It has failed too often.
    pub resting: bool,
}

impl Glass {
    fn accept(&mut self, order: Order, now: Instant) -> io::Result<()> {
        assert!(self.order.is_none(), "one order at a time");
        self.order = Some((order, now + Duration::from_secs(10)));
        match self.broken {
            true => Err(ErrorKind::BrokenPipe.into()),
            false => Ok(()),
        }
    }
}

impl Window for Glass {
    fn usable(&self, _: Instant) -> bool {
        !self.resting
    }

    fn due(&self) -> Option<Instant> {
        self.order.map(|(_, due)| due)
    }

    fn show(&mut self, revision: u32, picture: Vec<u8>, now: Instant) -> io::Result<()> {
        self.size = picture.len();
        self.accept(Order::Show(revision), now)
    }

    fn hide(&mut self, now: Instant) -> io::Result<()> {
        self.accept(Order::Hide, now)
    }

    fn take_over(&mut self, now: Instant) -> io::Result<()> {
        assert!(self.visible.is_some(), "the picture comes first");
        self.accept(Order::TakeOver, now)
    }

    fn answer(&mut self, now: Instant) -> io::Result<Option<u32>> {
        let (order, due) = self.order.take().expect("an order");
        if self.broken || now >= due {
            return Err(ErrorKind::TimedOut.into());
        }
        match order {
            Order::Show(revision) => self.visible = Some(revision),
            Order::Hide => self.visible = None,
            Order::TakeOver => self.taken += 1,
        }
        Ok(self.visible.filter(|_| matches!(order, Order::Show(_))))
    }

    fn stop(&mut self, _: Instant) {
        self.visible = None;
        self.order = None;
    }
}
