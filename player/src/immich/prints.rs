// SPDX-License-Identifier: GPL-2.0-or-later
//! The pictures of a photo server, for the thread of `service::easel`.
//!
//! The server keeps a smaller JPEG of each photo, upright and 1440 points on its short side. Player takes
//! that one for the whole screen and for the place beside a list, so the photo that somebody opens is
//! usually here already: the last few files stay. The portrait of a person is a small file of its own.
//!
//! A server that makes these files in another format has no pictures here, and neither has a photo that
//! came in a moment ago.
use super::names::Name;
use crate::jpeg;
use crate::library::Pictures;
use crate::png;
use crate::wire::Client;
use lumo_line::player::art::{Art, MOST, WHOLE};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A picture that takes longer comes too late for what somebody looks at.
const SOON: Duration = Duration::from_secs(5);
/// Of all files together, in bytes. Most have less than one million.
const ROOM: usize = 6 << 20;

// Share ownership of the downloaded buffer without copying all its bytes
// while the other picture thread may already be decoding a preview.
type Preview = Arc<Vec<u8>>;
type Cache = Mutex<Vec<(String, Preview)>>;

pub(super) struct Prints {
    client: Client,
    /// The last one that somebody wanted is at the end.
    kept: Option<Cache>,
}

impl Prints {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            kept: Some(Mutex::default()),
        }
    }

    // The phone operates on a separate connection pool and keeps no
    // second copy of the TV's full-size previews between requests.
    pub fn uncached(client: Client) -> Self {
        Self { client, kept: None }
    }

    fn file(&self, path: String) -> Option<Preview> {
        let Some(cache) = &self.kept else {
            return Some(self.client.photo(&path, Instant::now() + SOON).ok()?.into());
        };
        let kept = || cache.lock().unwrap_or_else(PoisonError::into_inner);
        let known = {
            let mut kept = kept();
            let at = kept.iter().position(|(name, _)| *name == path);
            at.map(|at| kept.remove(at).1)
        };
        // Nobody waits for the lock while the server works.
        let file = match known {
            Some(file) => file,
            None => self.client.photo(&path, Instant::now() + SOON).ok()?.into(),
        };
        let mut kept = kept();
        kept.push((path, file.clone()));
        while kept.iter().map(|(_, file)| file.capacity()).sum::<usize>() > ROOM {
            kept.remove(0);
        }
        Some(file)
    }
}

impl Pictures for Prints {
    fn picture(&self, name: &str) -> Option<Art> {
        let preview = |id: &str| format!("/api/assets/{id}/thumbnail?size=preview");
        let (path, room) = match Name::read(name)? {
            Name::Photo(id) => (preview(id), WHOLE),
            Name::Small(id) => (preview(id), MOST),
            Name::Face(id) => (format!("/api/people/{id}/thumbnail"), MOST),
            _ => return None,
        };
        let file = self.file(path)?;
        let _space = jpeg::PHOTO.lock().ok()?;
        let png::Image { size, colors } = jpeg::read(&file, room)?;
        Some(Art {
            name: name.into(),
            size,
            colors,
        })
    }
}
