// SPDX-License-Identifier: GPL-2.0-or-later
//! Reads shared by the sample and a permitted visit. Never inspect an
//! address, Quick Connect code, credential or media URL here.
use super::*;
use crate::immich;
use crate::jellyfin;
use crate::library::{self, Account, Item, Kind, Library, Medium, books};
use crate::subsonic;
use crate::words;

pub(super) fn catalog() -> Vec<Value> {
    let item = || json!({"type":"string","pattern":"^[a-f0-9]{32}$"});
    // A library with music and an artist have lists of their own. The names of a music server begin
    // with an s and those of a photo server with a p.
    let list = || json!({"type":"string","pattern":"^([a-f0-9]{32}(-(artists|albums)(-in-([a-z]|signs|other))?|-songs)?|[sp][a-z0-9-]{1,74})$"});
    let offset = || json!({"type":"integer","minimum":0,"maximum":5000});
    let limit = || json!({"type":"integer","minimum":1,"maximum":20});
    vec![
        tool(
            "player_status",
            "Check the session and permissions before requesting titles.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "player_home",
            "Read Continue Watching, next episodes, recently added titles and folders. Offset and limit apply to each shelf.",
            json!({"offset":offset(),"limit":limit()}),
            &[],
            true,
        ),
        tool(
            "player_list",
            "List a folder or collection by ID. For pm-videos or pm-short, video_info=true reads only the codec, coded dimensions, references, average rate in thousandths of a frame per second and rotation flag at one zero-based offset. No playback.",
            json!({"id":list(),"offset":offset(),"limit":limit(),"video_info":{"type":"boolean"}}),
            &["id"],
            true,
        ),
        tool(
            "player_search",
            "Find titles in this library.",
            json!({"query":{"type":"string","minLength":1,"maxLength":128},"offset":offset(),"limit":limit()}),
            &["query"],
            true,
        ),
        tool(
            "player_title",
            "Read a film or episode, its resume position, expected conversion and available track numbers.",
            json!({"id":item()}),
            &["id"],
            true,
        ),
    ]
}

#[derive(Clone, Copy)]
struct Window {
    offset: usize,
    limit: usize,
}

impl Window {
    fn read(args: &Value) -> Option<Self> {
        let number = |name: &str, default: usize| match args.get(name) {
            Some(n) => usize::try_from(n.as_u64()?).ok(),
            None => Some(default),
        };
        let offset = number("offset", 0)?;
        let limit = number("limit", 12)?;
        (offset <= library::MOST_ITEMS && (1..=20).contains(&limit))
            .then_some(Self { offset, limit })
    }

    fn items(self, list: &[Item]) -> Value {
        let entries: Vec<_> = list
            .iter()
            .skip(self.offset)
            .take(self.limit)
            .map(item)
            .collect();
        let after = self.offset + entries.len();
        let next = (after < list.len()).then_some(after);
        json!({"items":entries,"offset":self.offset,"available":list.len(),"next_offset":next,
            "at_library_limit":list.len()==library::MOST_ITEMS})
    }
}

fn item(i: &Item) -> Value {
    let kind = match i.kind {
        Kind::Folder => "folder",
        Kind::Show => "show",
        Kind::Season => "season",
        Kind::Film => "film",
        Kind::Episode => "episode",
        Kind::Artist => "artist",
        Kind::Album => "album",
        Kind::Song => "song",
        Kind::Book => "book",
        Kind::Chapter => "chapter",
        Kind::Photo => "photo",
        Kind::Video => "video",
    };
    json!({"id":i.id,"kind":kind,"name":i.name,"show":i.show,"artist":i.artist,"album":i.album,"year":i.year,"note":i.note,
        "season":i.season,"episode":i.episode,"duration_ms":ms(i.length),"resume_ms":ms(i.position),"seen":i.is_seen})
}

pub(crate) fn ms(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

fn title(title: &library::Title) -> Value {
    let tracks:Vec<_>=title.tracks.iter().take(96).map(|t|json!({
        "number":t.number,"type":if t.medium==Medium::Sound {"sound"} else {"subtitles"},
        "name":words::track(t),"language":t.language,"default":t.is_usual,"channels":t.channels,
        "original":t.is_original,"drawn_by_server":t.is_drawn,"available":words::obstacle(t).is_empty(),
    })).collect();
    json!({"item":item(&title.item),"description":words::cut(&title.about,600),
        "picture":{"width":title.picture.width,"height":title.picture.height,
            "range":format!("{:?}",title.picture.range),"original_expected":title.picture.is_original},
        "tracks":tracks,"more_tracks":title.tracks.len()>96,
        "next_parts":title.parts.iter().map(item).collect::<Vec<_>>(),
        "next_episode":title.next.as_ref().map(item)})
}

pub(crate) fn identifier(args: &Value) -> Option<&str> {
    args["id"].as_str().filter(|id| is_entry(id))
}

/// The name of something that plays. A chapter has one with its place in the file.
pub(crate) fn playable(args: &Value) -> Option<&str> {
    let id = args["id"].as_str()?;
    (subsonic::is_own(id) || is_entry(books::read(id).0)).then_some(id)
}

fn is_entry(id: &str) -> bool {
    let is_digit = |b: u8| b.is_ascii_hexdigit() && !b.is_ascii_uppercase();
    id.len() == 32 && id.bytes().all(is_digit)
}

/// The name of an entry, or of a list that belongs to one.
pub(super) fn list(args: &Value) -> Option<&str> {
    let id = args["id"].as_str()?;
    let is_own = subsonic::is_own(id) || immich::is_own(id);
    (is_own || jellyfin::list_entry(id).is_some_and(is_entry)).then_some(id)
}

pub(crate) fn only(args: &Value, keys: &[&str]) -> bool {
    args.as_object()
        .is_some_and(|m| m.keys().all(|k| keys.contains(&k.as_str())))
}

fn read(
    library: &mut dyn Library,
    operation: &str,
    args: &Value,
) -> Option<library::Result<Value>> {
    let win = Window::read(args)?;
    Some(match operation {
        "player_home" if only(args,&["offset","limit"])=>library.home().map(|home|
            json!({"continue_watching":win.items(&home.begun),"next_episodes":win.items(&home.next),"recently_added":win.items(&home.added),"folders":win.items(&home.folders),
                "not_answering":home.silent.as_ref().map(|(server,_)|server)})),
        "player_list" if only(args,&["id","offset","limit","video_info"])=>{
            let id = list(args)?;
            match args.get("video_info") {
                None | Some(Value::Bool(false)) => library.list(id).map(|list|win.items(&list)),
                Some(Value::Bool(true)) if matches!(id, "pm-videos" | "pm-short")
                    && (args.get("limit").is_none() || win.limit == 1) =>
                        library.video_info(id, win.offset).map(|video|json!({"video":video})),
                _ => return None,
            }
        }
        "player_search" if only(args,&["query","offset","limit"])=>{
            let query=args["query"].as_str()?;
            if query.trim().is_empty() || query.chars().count()>128 || query.contains(char::is_control) {return None;}
            library.search(query).map(|list|win.items(&list))
        }
        "player_title" if only(args,&["id"])=>library.title(identifier(args)?).map(|info|title(&info)),
        _=>return None,
    })
}

pub(crate) fn inspect(library: &mut dyn Library, operation: &str, args: &Value) -> Value {
    if !matches!(library.identity(), Account::SignedIn { .. }) {
        return error("no_library");
    }
    match read(library, operation, args) {
        None => error("invalid_arguments"),
        Some(Err(_)) => error("unavailable"),
        Some(Ok(result)) => result,
    }
}
