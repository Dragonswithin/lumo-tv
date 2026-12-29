// SPDX-License-Identifier: GPL-2.0-or-later
//! Brings the pictures of a library to the base, one after the other and beside everything else.
//!
//! The base asks for the picture of the row that somebody looks at. A thread of its own fetches it with
//! `Pictures`, which the library hands out for the account that is signed in, and carries it to the
//! door for pictures. Nothing waits for that: neither a page nor a film nor the end of the visit.
//! Only the last question counts, because the ones before are about rows that nobody sees any more.
//! Every question that is not replaced gets an answer, also if there is no picture. If the door is
//! closed, the visit is over.
use crate::library::Pictures;
use crate::work;
use lumo_line::player::art::Art;
use std::io::{self, BufWriter, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// The base reads at once. This is for one that has stopped.
const PATIENCE: Duration = Duration::from_secs(3);

/// Where the pictures come from at the moment, if somebody is signed in.
#[derive(Clone, Default)]
pub(super) struct Source(Arc<Mutex<Option<Arc<dyn Pictures>>>>);

impl Source {
    pub fn set(&self, pictures: Option<Arc<dyn Pictures>>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = pictures;
    }

    fn picture(&self, name: &str) -> Art {
        // Only for the look at it. The library must never wait for a picture.
        let pictures = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let art = pictures.and_then(|pictures| pictures.picture(name));
        art.unwrap_or_else(|| Art::none(name))
    }
}

fn carry(art: &Art, door: &Path) -> io::Result<()> {
    let base = UnixStream::connect(door)?;
    base.set_write_timeout(Some(PATIENCE))?;
    let mut base = BufWriter::new(base);
    art.write(&mut base)?;
    base.flush()
}

pub(super) struct Easel(work::Sender<String>);

impl Easel {
    pub fn start(source: Source, door: PathBuf) -> io::Result<Self> {
        let (wishes, queue) = work::channel::<String>();
        let run = move || {
            while let Some(name) = queue.recv() {
                let _ = carry(&source.picture(&name), &door);
            }
        };
        std::thread::Builder::new()
            .name("pictures".into())
            .spawn(run)?;
        Ok(Self(wishes))
    }

    /// Somebody looks at this one now.
    pub fn look(&self, name: String) -> io::Result<()> {
        self.0.change(|wishes| {
            wishes.clear();
            wishes.push_back(name);
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc::{Receiver, Sender, channel};

    /// It says which picture somebody wants, and has it when the test says so.
    struct Slow {
        wanted: Sender<String>,
        ready: Mutex<Receiver<()>>,
    }
    impl Pictures for Slow {
        fn picture(&self, name: &str) -> Option<Art> {
            self.wanted.send(name.into()).ok()?;
            self.ready.lock().ok()?.recv().ok()?;
            let is_there = name != "none";
            is_there.then(|| Art {
                name: name.into(),
                size: [1, 2],
                colors: vec![7; 6],
            })
        }
    }

    #[test]
    fn only_the_last_question_waits_and_a_closed_door_ends_nothing() {
        let door = std::env::temp_dir().join(format!("lumo-easel-{}", std::process::id()));
        let _ = std::fs::remove_file(&door);
        let base = UnixListener::bind(&door).unwrap();
        let next = |base: &UnixListener| Art::read(base.accept().unwrap().0).unwrap();
        let source = Source::default();
        let easel = Easel::start(source.clone(), door.clone()).unwrap();
        let look = |name: &str| easel.look(name.into()).unwrap();
        // Nobody is signed in.
        look("a");
        assert_eq!(next(&base), Art::none("a"));
        let (wanted, wishes) = channel();
        let (go, ready) = channel();
        source.set(Some(Arc::new(Slow {
            wanted,
            ready: Mutex::new(ready),
        })));
        look("b");
        assert_eq!(wishes.recv().unwrap(), "b");
        for name in ["c", "d", "none"] {
            look(name);
        }
        go.send(()).unwrap();
        let art = next(&base);
        assert_eq!((&*art.name, art.size), ("b", [1, 2]));
        assert_eq!(wishes.recv().unwrap(), "none");
        go.send(()).unwrap();
        assert_eq!(next(&base), Art::none("none"));
        // The visit ends in the middle of a picture, and another one begins.
        look("e");
        assert_eq!(wishes.recv().unwrap(), "e");
        drop(base);
        std::fs::remove_file(&door).unwrap();
        go.send(()).unwrap();
        look("f");
        assert_eq!(wishes.recv().unwrap(), "f");
        let base = UnixListener::bind(&door).unwrap();
        go.send(()).unwrap();
        assert_eq!(next(&base).name, "f");
        std::fs::remove_file(&door).unwrap();
    }
}
