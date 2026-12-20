// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use crate::{
    media::Timeline,
    tv::{Film, Link, PREVIEW},
};

fn paired() -> Tv {
    let mut tv = Tv {
        paired: Some(Link::Wifi),
        page: Page::Home,
        focus: 3,
        selected: 3,
        ..Tv::default()
    };
    tv.apps.enabled = true;
    tv
}

fn keys(tv: &mut Tv, keys: &[Key]) {
    for &key in keys {
        tv.key(key, Instant::now());
    }
}

fn frame(focus: usize, quality: u16) -> Frame {
    let rows = ["One copy", "Two copies"]
        .iter()
        .enumerate()
        .map(|(i, name)| runtime::Row {
            label: name.to_string(),
            input: false,
            color: None,
            background: None,
            item: Some(i),
            quality: if i == 0 { 0 } else { quality },
            progress: 0,
            detail: String::new(),
        })
        .collect();
    Frame {
        title: String::new(),
        hint: String::new(),
        accent: None,
        rows,
        focus,
    }
}

#[test]
fn manager_skips_absent_apps_and_defaults_to_cancel() {
    use Key::*;
    let mut tv = paired();
    keys(&mut tv, &[Up, Right]);
    assert_eq!(tv.focus, APPS);
    keys(&mut tv, &[Left]);
    assert_eq!(tv.focus, PREVIEW);
    tv.apps.version = 1;
    keys(&mut tv, &[Right]);
    assert_eq!(tv.focus, JELLYFIN);
    keys(&mut tv, &[Right, Ok, Down, Down, Ok]);
    assert!(tv.apps.confirm && tv.apps.row == 0);
    keys(&mut tv, &[Ok]);
    assert!(!tv.apps.confirm && tv.apps.change.is_none());
    keys(&mut tv, &[Ok, Down, Ok]);
    assert!(tv.apps.change == Some(Change::Uninstall));
    assert_eq!(tv.selected, 3);
}

#[test]
fn version_controls_keep_resume_and_input_and_reject_wrong_items() {
    let mut tv = paired();
    tv.page = Page::Library;
    tv.focus = JELLYFIN;
    tv.library = Some(Library {
        titles: ["One copy", "Two copies"]
            .iter()
            .enumerate()
            .map(|(i, name)| Film {
                name: name.to_string(),
                resume: Duration::from_secs((i + 1) as u64),
                timeline: Timeline::CLIP,
                has_720p_option: i == 1,
                hdr: false,
                conversion: false,
            })
            .collect(),
        ..Library::default()
    });
    let selection = |tv: &Tv| {
        let lib = tv.library.as_ref().unwrap();
        (lib.titles[lib.row].resume.as_secs(), lib.prefer_720)
    };
    assert!(
        apply(
            &mut tv,
            frame(0, 720),
            Action::Quality(720),
            Some("ArrowLeft")
        )
        .is_err()
    );
    assert_eq!(selection(&tv), (1, false));
    apply(&mut tv, frame(1, 1080), Action::None, Some("ArrowDown")).unwrap();
    assert_eq!(selection(&tv), (2, false));
    apply(
        &mut tv,
        frame(1, 720),
        Action::Quality(720),
        Some("ArrowLeft"),
    )
    .unwrap();
    assert_eq!(selection(&tv), (2, true));
    apply(&mut tv, frame(0, 720), Action::None, Some("ArrowUp")).unwrap();
    assert_eq!(selection(&tv), (1, true));
    apply(&mut tv, frame(1, 720), Action::None, Some("ArrowDown")).unwrap();
    assert_eq!(selection(&tv), (2, true));
    apply(
        &mut tv,
        frame(1, 1080),
        Action::Quality(1080),
        Some("ArrowRight"),
    )
    .unwrap();
    assert_eq!(selection(&tv), (2, false));
    for action in [Action::Play(0, 0), Action::Play(1, 720), Action::SignOut] {
        assert!(apply(&mut tv, frame(1, 1080), action, Some("Enter")).is_err());
    }
    apply(
        &mut tv,
        frame(1, 1080),
        Action::Play(1, 1080),
        Some("Enter"),
    )
    .unwrap();
    assert_eq!(
        (tv.page, tv.focus, tv.selected),
        (Page::Download, JELLYFIN, 3)
    );
}

#[test]
fn browser_text_requires_a_focused_field_and_back_returns_to_the_page() {
    let mut tv = paired();
    keys(&mut tv, &[Key::Up, Key::Right, Key::Right, Key::Ok]);
    assert_eq!((tv.page, tv.focus), (Page::Opening, BROWSER));
    let mut f = frame(0, 0);
    f.rows[0].input = true;
    apply(&mut tv, f, Action::None, None).unwrap();
    assert!(tv.text_focus());
    assert!(!tv.apps.text("line\nbreak"));
    assert!(!tv.apps.text(&"w".repeat(25)));
    assert!(tv.apps.text("New name"));
    let before = tv.apps.frame.clone();
    tv.page = Page::Player;
    assert!(!tv.text_focus());
    keys(&mut tv, &[Key::Back]);
    assert!(tv.page == Page::Browser && tv.apps.frame == before);
    keys(&mut tv, &[Key::Back]);
    assert_eq!((tv.page, tv.focus, tv.selected), (Page::Home, BROWSER, 3));
}
