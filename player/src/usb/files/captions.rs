// SPDX-License-Identifier: GPL-2.0-or-later
//! Only named companions of a video in the current folder. No extra
//! directory walk. Keep the file stamp until the viewer picks a track.
use super::{Entries, Entry, Kind, Parent, Stamp, inside};
use crate::library::{MOST_ITEMS, Medium, Result, Track};
use crate::words;
use std::collections::{HashMap, HashSet};
use std::ffi::{CString, OsStr, OsString};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

// Leave space under the Player process limit for the timed cues,
// the video index and the folder. Only one track is read at a time.
const LIMIT: u64 = 1 << 20;
const MISSING: &str = "Subtitles are unavailable.";

#[derive(Default)]
pub(super) struct Pending(Vec<(OsString, Stamp)>);

#[derive(Default)]
pub(in crate::usb) struct Captions(HashMap<OsString, Vec<Caption>>);

struct Caption {
    name: OsString,
    stamp: Stamp,
    track: Track,
}

fn tag(suffix: &str) -> Option<Track> {
    let lower = suffix.to_ascii_lowercase();
    let (code, qualifier) = match lower.rsplit_once('.') {
        Some((code, qualifier)) => (code, qualifier),
        None if matches!(lower.as_str(), "sdh" | "cc" | "forced") => ("", lower.as_str()),
        None => (lower.as_str(), ""),
    };
    let mut names = Vec::new();
    let language = if code.is_empty() {
        None
    } else {
        let language = match code.split_once('-') {
            Some((code, region))
                if region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic()) =>
            {
                names.push(region.to_ascii_uppercase());
                code
            }
            _ => code,
        };
        Some(words::subtitle_language(language)?.to_owned())
    };
    match qualifier {
        "sdh" | "cc" => names.push(qualifier.to_ascii_uppercase()),
        "forced" => names.push("Forced".into()),
        "" if suffix.is_empty() => names.push("SubRip".into()),
        "" => {}
        _ => return None,
    }
    Some(Track {
        number: 0,
        medium: Medium::Subtitles,
        language,
        name: (!names.is_empty()).then(|| names.join(" ")),
        channels: 0,
        is_original: true,
        is_usual: false,
        is_drawn: false,
    })
}

// A FAT short name can be returned in capitals, while the matching
// longer name retains its case. A folded name must be unique. On a
// case-sensitive disk a literal match always wins.
struct Videos<'a> {
    exact: HashSet<&'a OsStr>,
    folded: HashMap<OsString, Option<&'a OsStr>>,
}

impl<'a> Videos<'a> {
    fn new(entries: &'a Entries) -> Self {
        let exact: HashSet<_> = entries
            .values()
            .filter(|e| e.kind == Kind::Video)
            .filter_map(|e| Path::new(&e.name).file_stem())
            .collect();
        let mut folded = HashMap::new();
        for &name in &exact {
            folded
                .entry(name.to_ascii_lowercase())
                .and_modify(|choice| *choice = None)
                .or_insert(Some(name));
        }
        Self { exact, folded }
    }

    // An ambiguous spelling rules out choosing a shorter prefix too.
    fn resolve(&self, stem: &OsStr) -> Option<Option<&'a OsStr>> {
        self.exact
            .get(stem)
            .copied()
            .map(Some)
            .or_else(|| self.folded.get(&stem.to_ascii_lowercase()).copied())
    }
}

// Try the longest stem first. If both Trip.mp4 and Trip.en.mp4
// exist, Trip.en.srt is a direct match for the latter alone.
fn owner<'a>(name: &OsStr, videos: &Videos<'a>) -> Option<(&'a OsStr, Track)> {
    let whole = Path::new(name).file_stem()?;
    let mut stem = whole;
    for _ in 0..=2 {
        if let Some(movie) = videos.resolve(stem) {
            let extra = whole.as_bytes().strip_prefix(stem.as_bytes())?;
            let suffix = if extra.is_empty() {
                ""
            } else {
                let tag = std::str::from_utf8(extra.strip_prefix(b".")?).ok()?;
                if tag.is_empty() || tag.starts_with('.') || tag.ends_with('.') {
                    return None;
                }
                tag
            };
            return Some((movie?, tag(suffix)?));
        }
        stem = Path::new(stem).file_stem().filter(|s| *s != stem)?;
    }
    None
}

impl Pending {
    pub(super) fn consider(&mut self, name: OsString, stamp: Stamp) {
        if self.0.len() < MOST_ITEMS
            && (1..=LIMIT).contains(&stamp.size)
            && Path::new(&name)
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("srt"))
        {
            self.0.push((name, stamp));
        }
    }

    pub(super) fn finish(self, entries: &Entries) -> Captions {
        let mut index = Captions::default();
        if self.0.is_empty() {
            return index;
        }
        let videos = Videos::new(entries);
        for (name, stamp) in self.0 {
            if let Some((stem, track)) = owner(&name, &videos) {
                index
                    .0
                    .entry(stem.to_owned())
                    .or_default()
                    .push(Caption { name, stamp, track });
            }
        }
        for files in index.0.values_mut() {
            // Put the bare .srt first. Track numbers must survive a
            // return to the folder, regardless of directory order.
            let tagged = |f: &Caption| f.track.name.as_deref() != Some("SubRip");
            files.sort_unstable_by(|a, b| (tagged(a), &a.name).cmp(&(tagged(b), &b.name)));
            files.truncate(96); // Room on the track chooser.
            for (number, file) in files.iter_mut().enumerate() {
                file.track.number = number as u32 + 1;
            }
        }
        index
    }
}

impl Captions {
    fn for_video(&self, video: &Entry) -> Option<&Vec<Caption>> {
        self.0.get(Path::new(&video.name).file_stem()?)
    }

    pub(in crate::usb) fn tracks(&self, video: &Entry) -> Vec<Track> {
        self.for_video(video)
            .into_iter()
            .flatten()
            .map(|c| c.track.clone())
            .collect()
    }

    pub(in crate::usb) fn read(&self, video: &Entry, number: u32) -> Result<String> {
        let Parent::Folder(parent) = &video.parent else {
            return Err(MISSING);
        };
        let caption = self
            .for_video(video)
            .and_then(|files| files.iter().find(|c| c.track.number == number))
            .ok_or(MISSING)?;
        let folder = parent.file()?;
        let name = CString::new(caption.name.as_bytes()).map_err(|_| MISSING)?;
        let file = inside(folder.as_raw_fd(), &name, libc::O_RDONLY)?;
        let info = file.metadata().map_err(|_| MISSING)?;
        if !info.is_file() || Stamp::of(&info) != caption.stamp {
            return Err(MISSING);
        }
        let mut text = String::with_capacity(caption.stamp.size as usize);
        file.take(caption.stamp.size + 1)
            .read_to_string(&mut text)
            .map_err(|_| MISSING)?;
        if text.len() as u64 != caption.stamp.size || text.contains('\0') {
            return Err(MISSING);
        }
        Ok(text)
    }
}
