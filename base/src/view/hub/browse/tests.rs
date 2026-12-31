// SPDX-License-Identifier: GPL-2.0-or-later
use super::super::{Art, Canvas, INK, Kind};
use super::*;
use std::sync::Arc;

fn link(id: &str, name: &str, summary: &str) -> Item {
    Item::new(
        id,
        name,
        Kind::Page {
            id: id.into(),
            summary: summary.into(),
        },
    )
}

fn sample(name: &str, title: &str, summary: &str, rows: Vec<Item>) -> Hub {
    Hub {
        name: format!("player.{name}"),
        clock: "8:15 PM".into(),
        page: Content {
            title: title.into(),
            summary: summary.into(),
            rows,
            ..Content::default()
        },
        depth: 3,
        focus: Some(0),
        player: None,
        photo: None,
        web: None,
        ticket: 1,
        covered: false,
        film: false,
        pending: false,
        art: None,
        covers: Vec::new(),
    }
}

fn picker(setup: bool) -> Hub {
    let mut rows = Vec::new();
    for (s, help) in [
        (Source::Jellyfin, "Movies, shows, music and books"),
        (Source::Immich, "Photos, albums and videos"),
        (Source::Music, "Music from a Subsonic server"),
        (Source::Usb, "Videos, photos and music"),
    ] {
        if setup || s != Source::Music {
            rows.push(
                link(
                    s.page(),
                    s.name(),
                    if s == Source::Usb {
                        "Local"
                    } else if setup {
                        "Set up"
                    } else {
                        "Signed in"
                    },
                )
                .with_help(help),
            );
        }
    }
    if !setup {
        rows.push(
            link("settings", "Settings", "").with_help("Add a source or manage your accounts."),
        );
    }
    sample(ROOT, "Choose a source", "Sources", rows)
}

fn usb(present: bool) -> Hub {
    let mut rows = Vec::new();
    if present {
        for (i, title) in ["All Files", "Videos", "Photos", "Music"]
            .into_iter()
            .enumerate()
        {
            rows.push(
                link(&format!("u-{i}"), title, "exFAT").with_help("Browse folders on this drive."),
            );
        }
    }
    rows.push(
        Item::new("retry", "Check Again", Kind::Action)
            .with_help("Insert a drive while the TV is on, then choose Check Again."),
    );
    if !present {
        rows.push(Item::new("back", "Back", Kind::Action));
    }
    let mut hub = sample(Source::Usb.page(), "USB Drive", "", rows);
    if !present {
        hub.page.about = "No drive connected".into();
    }
    hub
}

fn home(source: Source) -> Hub {
    let entries = match source {
        Source::Immich => [
            ("pm-recent", "Recent Photos", ""),
            ("pm-albums", "Albums", ""),
            ("pm-videos", "Videos", ""),
            ("pm-short", "Short Videos", ""),
            ("pm-day", "On This Day", ""),
            ("pm-favorites", "Favorites", ""),
            ("pm-people", "People", ""),
            ("pm-months", "All Photos by Month", ""),
        ],
        _ => [
            ("begun", "Continue Watching", "First Light"),
            ("next", "Next Episodes", "Night Flight"),
            ("added", "Recently Added", "The Island"),
            ("a", "Movies", ""),
            ("b", "Shows", ""),
            ("c", "Music", ""),
            ("d", "Audiobooks", ""),
            ("e", "Concerts", ""),
        ],
    };
    let mut rows: Vec<_> = entries
        .iter()
        .map(|(id, name, description)| {
            let mut row = link(id, name, description);
            if source == Source::Jellyfin {
                row.help = if description.is_empty() {
                    (*name).into()
                } else {
                    "2026 · 1 h 37 min".into()
                };
            }
            row
        })
        .collect();
    rows.push(link("search", "Search", ""));
    rows.push(link("settings", "Settings", ""));
    let mut hub = sample(source.page(), source.name(), "", rows);
    if source == Source::Jellyfin {
        hub.page.rows[0].progress = Some(46);
        hub.page.rows[0].help = "49 min left · 2026 · 1 h 32 min".into();
        for i in 0..3 {
            let cover = image(i, [293, 440]);
            hub.page.rows[i].art = cover.name.clone();
            hub.covers.push(cover);
        }
    }
    hub
}

fn image(i: usize, size: [u16; 2]) -> Arc<Art> {
    let [w, h] = size.map(usize::from);
    let mut colors = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let horizon = (x.abs_diff(w / 3) * 2 / 3 + h / 3).min(h * 2 / 3);
            let rgb = if y > horizon {
                [16, ((h - y) * 135 / h) as u8, 100 + (i * 9 % 90) as u8]
            } else if x.abs_diff(w * 2 / 3).pow(2) + y.abs_diff(h / 3).pow(2) < (w / 8).pow(2) {
                [250, 230, 171]
            } else {
                [
                    64 + (i * 40 % 160) as u8,
                    60 + (y * 178 / h) as u8,
                    130 + (x * 100 / w) as u8,
                ]
            };
            colors.extend_from_slice(&rgb);
        }
    }
    Arc::new(Art {
        name: format!("art{i}"),
        size,
        colors,
    })
}

fn collection(which: Section) -> Hub {
    let (title, size) = match which {
        Section::Movies => ("Movies", [293, 440]),
        Section::Tracks => ("Harbor lights", [440, 440]),
        Section::Albums => ("Albums", [440, 440]),
        _ => ("Recent Photos", [600, 400]),
    };
    let mut rows = Vec::new();
    let mut covers = Vec::new();
    for i in 0..16 {
        let name = match which {
            Section::Photos => format!("June {}, 2026, 10:05", i + 1),
            _ => [
                "Blue Hour",
                "Soundings",
                "Dark River",
                "First Light",
                "Night Flight",
                "Coast",
            ][i % 6]
                .into(),
        };
        let number = format!("item{i}");
        let mut row = if which == Section::Tracks {
            Item::new(
                &number,
                &name,
                Kind::Pick {
                    chosen: false,
                    note: "2:41".into(),
                },
            )
            .with_help("The Salt Flats")
        } else {
            link(&number, &name, "").with_help("At the pier")
        };
        if which == Section::Movies && i < 2 {
            row.progress = Some([18, 74][i]);
            row.help = ["1 h 22 min left", "25 min left"][i].into();
        }
        row.art = format!("art{i}");
        rows.push(row);
        if i < MOST {
            covers.push(image(i, size));
        }
    }
    let mut hub = sample("list.a", title, which.label(), rows);
    hub.art = covers.first().cloned();
    hub.covers = covers;
    hub
}

fn usb_files(tracks: bool) -> Hub {
    let mut rows = vec![link("list.u-b", "Extras", "Folder")];
    for (id, name) in [("u-c", "2.mp3"), ("u-d", "10.mp3")] {
        rows.push(Item::new(
            id,
            name,
            Kind::Pick {
                chosen: false,
                note: String::new(),
            },
        ));
    }
    let section = if tracks {
        rows.insert(
            0,
            Item::new("play", "Play", Kind::Action).with_help("2 songs"),
        );
        rows.insert(1, Item::new("shuffle", "Shuffle", Kind::Action));
        Section::Tracks
    } else {
        rows.push(link("title.u-e", "Film.mp4", "Video"));
        rows.push(Item::new(
            "u-f",
            "Cover.jpg",
            Kind::Photo(lumo_line::page::Photo {
                name: "u-f".into(),
                number: 1,
                count: 1,
            }),
        ));
        Section::Library
    };
    sample("list.u-a", "Concert", section.label(), rows)
}

fn title() -> Hub {
    let rows = [
        "Resume at 15:02",
        "Play from Beginning",
        "Chapters",
        "Sound",
        "Subtitles",
        "Mark as Watched",
    ]
    .into_iter()
    .enumerate()
    .map(|(at, name)| {
        link(&format!("item{at}"), name, "").with_help(
            "The last ferry has left. The island has one evening to find out who is still on it.",
        )
    })
    .collect();
    let mut hub = sample("title.3", "The Island", "1080p · Plays as it is", rows);
    hub.page.about = "2026 · 1 h 37 min".into();
    hub.art = Some(image(2, [293, 440]));
    hub
}

fn draw(hub: &Hub, canvas: &mut Canvas) {
    canvas.rounded(Area::SCREEN, 0, INK);
    Browse::new(Layout::of(hub).unwrap(), hub, false).draw(hub, canvas);
}

fn pages() -> impl Iterator<Item = (&'static str, Hub)> {
    [
        ("sources", picker(false)),
        ("setup", picker(true)),
        ("jellyfin", home(Source::Jellyfin)),
        ("immich", home(Source::Immich)),
        ("usb", usb(true)),
        ("usb-files", usb_files(false)),
        ("usb-album", usb_files(true)),
        ("insert", usb(false)),
        ("movies", collection(Section::Movies)),
        ("albums", collection(Section::Albums)),
        ("photos", collection(Section::Photos)),
        ("tracks", collection(Section::Tracks)),
        ("title", title()),
    ]
    .into_iter()
}

#[test]
fn every_item_and_both_top_actions_are_reachable() {
    for (_, hub) in pages() {
        let mut layout = Layout::of(&hub).unwrap();
        let last = if layout.page == Page::Sources {
            layout.cells
        } else {
            100 - layout.tools
        };
        for count in layout.featured.max(1)..=last {
            layout.cells = count;
            let mut reachable = vec![false; count + layout.tools];
            let mut pending = vec![0];
            while let Some(at) = pending.pop() {
                if std::mem::replace(&mut reachable[at], true) {
                    continue;
                }
                let range = layout.window(at);
                assert!(range.len() <= MOST && range.end <= count);
                assert!(at >= count || range.contains(&at));
                for key in [Key::Left, Key::Right, Key::Up, Key::Down] {
                    pending.push(layout.moved(at, key));
                }
            }
            assert!(reachable.iter().all(|seen| *seen), "{layout:?}");
        }
    }
}

#[test]
fn changing_focus_or_one_cover_repaints_every_changed_pixel() {
    for (name, mut hub) in pages() {
        let layout = Layout::of(&hub).unwrap();
        let mut screen = Canvas::new();
        draw(&hub, &mut screen);
        let mut test = |hub: &mut Hub, old: &Hub| {
            let mut areas = Vec::new();
            Browse::new(layout, old, false).turn_to(old, hub, &mut areas);
            assert!(!areas.contains(&Area::SCREEN));
            for area in &areas {
                screen.within(*area, |canvas| draw(hub, canvas));
            }
            let mut all = Canvas::new();
            draw(hub, &mut all);
            let a = all.pixels();
            let b = screen.pixels();
            let first = a.iter().zip(b).position(|(x, y)| *x != y);
            assert_eq!(
                first.map(|i| (i % 1920, i / 1920)),
                None,
                "{name} {areas:?}"
            );
        };
        let old = hub.clone();
        let at = if name == "usb-album" { 2 } else { 1 };
        hub.focus = Some(at);
        hub.art = hub.covers.get(at).cloned();
        test(&mut hub, &old);
        if layout.gallery(1).is_some() && !hub.covers.is_empty() {
            let old = hub.clone();
            hub.covers.remove(0);
            test(&mut hub, &old);
        }
    }
}

#[test]
fn a_saved_place_is_visible_on_home_and_shelves_even_without_art() {
    for mut hub in [
        home(Source::Jellyfin),
        collection(Section::Movies),
        collection(Section::Videos),
    ] {
        let layout = Layout::of(&hub).unwrap();
        let area = layout.damage(0, 0);
        for _ in 0..2 {
            let mut canvas = Canvas::new();
            hub.page.rows[0].progress = None;
            draw(&hub, &mut canvas);
            let before = canvas.pixels();
            let mut previous = 0;
            for percent in [1, 46, 99] {
                hub.page.rows[0].progress = Some(percent);
                draw(&hub, &mut canvas);
                let after = canvas.pixels();
                let mut color = 0;
                for (i, (&old, new)) in before.iter().zip(after).enumerate() {
                    if old != new {
                        let x = (i % 1920) as i32;
                        let y = (i / 1920) as i32;
                        assert!((area.x..area.right()).contains(&x));
                        assert!((area.y..area.bottom()).contains(&y));
                        color += usize::from(new == super::super::MINT);
                    }
                }
                assert!(color > previous, "{percent} percent");
                previous = color;
            }
            hub.covers.clear();
        }
    }
}

/// Optional local previews. Only the made-up entries above go here.
#[test]
#[ignore = "writes synthetic page previews to the developer's private scratch"]
fn preview_player_pages() {
    let folder = std::path::PathBuf::from(std::env::var_os("LUMO_PLAYER_PAGES").unwrap());
    previews(&folder, pages());
}

fn previews(folder: &std::path::Path, pages: impl Iterator<Item = (&'static str, Hub)>) {
    for (name, hub) in pages {
        let mut canvas = Canvas::new();
        draw(&hub, &mut canvas);
        let mut bytes = b"P6\n1920 1080\n255\n".to_vec();
        for pixel in canvas.pixels() {
            bytes.extend_from_slice(&pixel.to_be_bytes()[1..]);
        }
        std::fs::write(folder.join(format!("{name}.ppm")), bytes).unwrap();
    }
}

fn hub_pages() -> [(&'static str, Hub); 6] {
    let mut home = sample(
        "",
        "Apps and inputs",
        "",
        vec![
            link("tv.player", "Lumo Player", "Ready").with_help("Your media library"),
            link("web.weather", "Weather", "Ready").with_help("Local forecast"),
            link("store", "App Store", "2 updates").with_help("Get and update apps"),
            link("inputs", "Inputs", "3 connected").with_help("Switch devices"),
            link("settings", "Settings", ""),
        ],
    );
    home.name = lumo_line::hub::ROOT.into();
    let mut inputs = sample(
        "",
        "Inputs",
        "HDMI-2   ·   1080p   ·   60 Hz",
        vec![
            link("hdmi1", "HDMI-1", "Chromecast"),
            link("hdmi2", "HDMI-2", "Game console"),
            link("hdmi3", "HDMI-3", "No signal"),
            link("hdmi4", "HDMI-4", "No signal"),
            link("hdmi5", "HDMI-5", "Computer"),
            link("chromecast", "Chromecast", "Built in"),
        ],
    );
    inputs.name = "devices".into();
    inputs.page.about = "Game console".into();
    inputs.focus = Some(1);
    let mut named = inputs.clone();
    let device = "A shared computer in the downstairs living room";
    named.page.rows[1] = link("hdmi2", "HDMI-2", device);
    named.page.about = device.into();
    named.page.summary.clear();
    named
        .page
        .rows
        .push(link("lumohub", "Lumo Hub", "Current input"));
    let mut selected = named.clone();
    selected.focus = Some(6);
    selected.page.about = "Lumo Hub".into();
    selected.page.summary = "Current input".into();
    let mut manage = sample(
        "",
        "Manage apps",
        "",
        vec![
            link("tv.locks", "App Locks", "")
                .with_help("Choose which apps need the PIN. Set or remove the PIN in Inputs."),
            link("tv.player", "Lumo Player", "Ready"),
            link("web.weather", "Weather", "Ready"),
            link("store", "App Store", ""),
        ],
    );
    manage.name = "apps".into();
    let mut installed = home.clone();
    installed.page.rows.splice(
        1..2,
        [
            link("app.lanternbay", "Lantern Bay", "Ready").with_help("Find a way through the fog"),
            link("app.quickcount", "Quick Count", "Ready").with_help("Five math puzzles"),
            link("app.scoreboard", "Scoreboard", "Ready").with_help("Score for two teams"),
        ],
    );
    [
        ("home", home),
        ("inputs", inputs),
        ("named", named),
        ("selected", selected),
        ("manage", manage),
        ("installed", installed),
    ]
}

#[test]
fn long_localized_hub_labels_stay_on_their_own_card() {
    let [(_, mut home), ..] = hub_pages();
    let mut canvas = Canvas::new();
    draw(&home, &mut canvas);
    let original = canvas.pixels().to_vec();
    let layout = Layout::of(&home).unwrap();
    let area = layout.damage(2, 0);
    for (name, status) in [
        ("Tienda de aplicaciones", "12 actualizaciones"),
        ("Boutique", "12 mises à jour"),
        ("Entrées", "Entrées actives 5"),
        ("Aplicaciones y entradas", ""),
    ] {
        home.page.rows[2] = link("store", name, status)
            .with_help("HDMI-5 · Un appareil avec un nom exceptionnellement long");
        draw(&home, &mut canvas);
        let mut changed = false;
        for (i, (&a, &b)) in original.iter().zip(canvas.pixels().iter()).enumerate() {
            if a != b {
                changed = true;
                assert!((area.x..area.right()).contains(&((i % 1920) as i32)));
                assert!((area.y..area.bottom()).contains(&((i / 1920) as i32)));
            }
        }
        assert!(changed);
    }
}

#[test]
fn hub_uses_the_same_cards_and_lists_and_shows_the_current_input() {
    use super::super::MINT;
    let [
        (_, mut home),
        (_, inputs),
        (_, named),
        (_, selected),
        (_, manage),
        (_, installed),
    ] = hub_pages();
    let mut c = Canvas::new();
    let mut inspect = |hub: &Hub, x: usize, y: usize| {
        draw(hub, &mut c);
        c.pixels()[y * 1920 + x]
    };
    assert_eq!(inspect(&home, 300, 304), MINT);
    assert_eq!(inspect(&home, 136, 776), MINT);
    home.page.rows[0] = link("tv.player", "Lumo Player", "");
    assert_ne!(inspect(&home, 136, 776), MINT);
    assert_eq!(inspect(&inputs, 806, 387), MINT);
    assert_eq!(inspect(&manage, 806, 287), MINT);
    assert_eq!(Layout::of(&named).unwrap().window(6), 1..7);
    assert_eq!(Layout::of(&installed).unwrap().window(5), 2..6);
    // The dot uses dark ink on the focused row and mint otherwise.
    assert_eq!(inspect(&selected, 802, 826), INK);
    let mut elsewhere = selected;
    elsewhere.focus = Some(5);
    assert_eq!(inspect(&elsewhere, 802, 826), MINT);
}

#[test]
#[ignore = "writes synthetic Hub pages to the developer's private scratch"]
fn preview_hub_pages() {
    let folder = std::path::PathBuf::from(std::env::var_os("LUMO_HUB_PAGES").unwrap());
    let streaming = [
        ("streaming", services(services::ALL, 98, 17)),
        ("streaming-middle", services(services::ALL, 98, 49)),
        ("streaming-end", services(services::ALL, 98, 97)),
        ("streaming-choice", services(services::CHOICE, 98, 0)),
    ];
    previews(&folder, hub_pages().into_iter().chain(streaming));
}

/// The names in the list of the streaming extra, in the order of the page.
fn shipped() -> Vec<String> {
    let list = include_str!("../../../../../streaming/apps");
    let name = |line| serde_json::from_str::<serde_json::Value>(line).unwrap()["name"].take();
    let mut names: Vec<_> = list
        .lines()
        .map(|line| name(line).as_str().unwrap().to_owned())
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

fn services(name: &str, count: usize, focus: usize) -> Hub {
    let names = shipped();
    let mut rows: Vec<_> = (0..count)
        .map(|n| {
            let title = &names[n % names.len()];
            let note = if name == services::CHOICE && n % 3 == 0 {
                "On Lumo Hub"
            } else {
                ""
            };
            link(&format!("web.a{n}"), title, note)
        })
        .collect();
    if name == services::ALL {
        rows.push(link(services::CHOOSE, "Choose for Hub", ""));
    }
    let mut hub = sample("", "Streaming Apps", "", rows);
    hub.name = name.into();
    hub.focus = Some(focus);
    hub
}

#[test]
fn the_card_of_the_streaming_apps_has_its_whole_name() {
    use crate::language::{say, speak};
    use crate::text::LABEL;
    let [(_, home), ..] = hub_pages();
    // `source_card` leaves 34 pixels at each side.
    let room = Layout::of(&home).unwrap().cell(0, 0).width - 68;
    for language in lumo_line::language::Language::ALL {
        let name = speak(language, || say(services::CARD));
        assert!(LABEL.width(name) <= room, "{name}");
    }
}

#[test]
fn every_streaming_app_has_its_whole_name_on_its_tile() {
    let hub = services(services::ALL, 1, 0);
    let room = Layout::of(&hub).unwrap().cell(0, 0).width - 2 * draw::TILE_EDGE;
    for name in shipped() {
        let width = super::super::SMALL.width(&name);
        assert!(width <= room, "{name}: {width} of {room}");
    }
}

#[test]
fn a_hundred_apps_move_past_the_focus_line_by_line() {
    let hub = services(services::ALL, 98, 0);
    let layout = Layout::of(&hub).unwrap();
    assert_eq!((layout.window(0), layout.window(11)), (0..20, 0..20));
    assert_eq!((layout.window(12), layout.window(16)), (4..24, 8..28));
    assert_eq!((layout.window(97), layout.window(84)), (80..98, 76..96));
    // Down to the end, where a short line takes the focus to its last tile, and up to the button.
    let mut at = 3;
    for _ in 0..40 {
        let next = layout.moved(at, Key::Down);
        assert!(layout.window(next).contains(&next) && next < 98);
        at = next;
    }
    assert_eq!(at, 97);
    for _ in 0..24 {
        at = layout.moved(at, Key::Up);
    }
    assert_eq!((at, layout.moved(at, Key::Up)), (1, 98));
    assert_eq!(
        (layout.moved(98, Key::Down), layout.moved(98, Key::Up)),
        (0, 98)
    );
    let choice = Layout::of(&services(services::CHOICE, 3, 0)).unwrap();
    assert_eq!(
        (choice.moved(1, Key::Up), choice.moved(1, Key::Down)),
        (1, 1)
    );
}
