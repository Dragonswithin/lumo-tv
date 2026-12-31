// SPDX-License-Identifier: GPL-2.0-or-later
//! Tests of `parts` with made-up files and a list of their own, and of its real list against
//! what `clean` keeps and what the streaming apps need.
use super::*;
use crate::stock;
use lumo_line::streaming::{IMAGE, LIBRARIES, NETFLIX, OPEN_LIBRARIES};
use std::os::unix::fs::MetadataExt;

const MADE_UP: &[Part] = &[
    Part {
        path: "system/lib/libone.so.1",
        size: 9,
        sha256: "87c09f6cacb7bcbe9611b88605f8219853a788bf2bdaa692f35dadb0d4f7b315",
    },
    Part {
        path: "data/Demo/apps/two",
        size: 9,
        sha256: "ebb1d07cc0a0ad0bbba6d3185213e33f9d633f2b5708935efc1e43a130b47c92",
    },
];
const NAMES: &[(&str, &str)] = &[("system/lib/libone.so", "libone.so.1")];
const GOOD: &str =
    "lumo-parts 1\nsystem/lib/libone.so.1 9\none of usdata/Demo/apps/two 9\ntwo of us";

#[test]
fn only_missing_parts_of_the_list_are_written() {
    let root = std::env::temp_dir().join(format!("lumo-parts-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (system, data) = (root.join("system"), root.join("data"));
    fs::create_dir_all(system.join("lib")).unwrap();
    fs::create_dir_all(&data).unwrap();
    let places = Places {
        system: &system,
        data: &data,
    };
    let file = root.join("file");
    let planned = |text: &str| {
        fs::write(&file, text).unwrap();
        plan(&file, &places, MADE_UP)
    };
    // One wrong thing anywhere, and nothing is written.
    for bad in [
        "other\n".into(),
        GOOD.replace("one of us", "one of as"),
        GOOD.replace("libone.so.1 9", "libone.so.1 8"),
        GOOD.replace("apps/two", "apps/three"),
        GOOD.replace("system/lib", "system/../lib"),
        format!("{GOOD}data/Demo/apps/two 9\ntwo of us"),
        format!("{GOOD}more"),
        GOOD[..GOOD.len() - 2].into(),
    ] {
        assert!(planned(&bad).is_err(), "{bad}");
    }
    assert!(!data.join("Demo").exists() && !system.join("lib/libone.so.1").exists());

    let plan = planned(GOOD).unwrap();
    assert!(plan.changes_system(&places, NAMES));
    assert!(plan.check_space(&places, |_| Ok(SPARE + 8)).is_err());
    plan.check_space(&places, free).unwrap();
    fs::write(system.join("lib/libone.so.1.lumo-part"), "half").unwrap();
    let mut done = Vec::new();
    plan.apply(&file, &places, NAMES, |line| done.push(line))
        .unwrap();
    assert_eq!(done.len(), 3);
    assert_eq!(
        fs::read(system.join("lib/libone.so")).unwrap(),
        b"one of us"
    );
    assert!(data.join("Demo/apps/two").is_file());
    let mode = |place: PathBuf| fs::metadata(place).unwrap().mode() & 0o777;
    assert_eq!(mode(data.join("Demo/apps/two")), 0o644);
    assert_eq!(mode(data.join("Demo/apps")), 0o755);
    assert!(!system.join("lib/libone.so.1.lumo-part").exists());

    // Again, and with a file that somebody has changed: all stays.
    fs::write(system.join("lib/libone.so.1"), "own").unwrap();
    let again = planned(GOOD).unwrap();
    assert!(!again.changes_system(&places, NAMES));
    assert!(again.found[0].contains("left alone"));
    again
        .apply(&file, &places, NAMES, |line| panic!("{line}"))
        .unwrap();
    assert_eq!(fs::read(system.join("lib/libone.so.1")).unwrap(), b"own");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_list_brings_all_that_the_apps_need_and_clean_keeps_it() {
    let has = |path: &str| {
        files().iter().any(|part| part.path == path) || LINKS.iter().any(|(name, _)| *name == path)
    };
    assert!(has(IMAGE.trim_start_matches('/')));
    assert!(has(&format!("system/{NETFLIX}/bin/netflix")));
    for name in LIBRARIES.iter().chain(&OPEN_LIBRARIES) {
        assert!(has(&format!("system/lib/{name}")), "{name}");
    }
    for path in files()
        .iter()
        .map(|part| part.path)
        .chain(LINKS.iter().map(|it| it.0))
    {
        let kept = match path.split_once('/').unwrap() {
            ("system", rest) => {
                stock::SYSTEM.contains(&rest) || Path::new(rest).starts_with(NETFLIX)
            }
            (_, rest) => stock::DATA.contains(&rest),
        };
        assert!(kept, "{path}");
    }
}

#[test]
fn netflix_comes_whole_without_an_identity_and_its_programs_can_start() {
    let lines = super::NETFLIX.lines().count();
    let read: Vec<_> = super::NETFLIX.lines().filter_map(Part::read).collect();
    assert_eq!((read.len(), files().len()), (lines, lines + FILES.len()));
    let paths: BTreeSet<_> = files().iter().map(|part| part.path).collect();
    assert_eq!(paths.len(), files().len());
    assert!(stock::SYSTEM.contains(&NETFLIX));
    let is_secret = |path: &str| path.contains("credentials") || path.ends_with(".enc");
    assert!(!paths.iter().any(|path| is_secret(path)));
    let mode = |end: &str| {
        let part = files().iter().find(|part| part.path.ends_with(end));
        part.unwrap().mode()
    };
    assert_eq!(mode("netflix/bin/netflix"), 0o755);
    assert_eq!(mode("netflix/data/etc/conf/common.xml"), 0o644);
    assert_eq!(mode("amazon/amazonHawaiiServer"), 0o755);
    assert_eq!(mode("lib/libcutils.so"), 0o644);
}

#[test]
fn only_a_program_as_listed_gets_the_right_to_start_later() {
    const PROGRAM: &[Part] = &[Part {
        path: "system/bin/amazon/one",
        ..MADE_UP[0]
    }];
    let root = std::env::temp_dir().join(format!("lumo-parts-rights-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (system, data) = (root.join("system"), root.join("data"));
    let place = system.join("bin/amazon/one");
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    let places = Places {
        system: &system,
        data: &data,
    };
    let file = root.join("file");
    fs::write(&file, "lumo-parts 1\nsystem/bin/amazon/one 9\none of us").unwrap();
    // As a version before this one has left it, and with something else in it.
    for (text, after) in [("one of us", 0o755), ("one of as", 0o644)] {
        fs::write(&place, text).unwrap();
        fs::set_permissions(&place, Permissions::from_mode(0o644)).unwrap();
        let first = plan(&file, &places, PROGRAM).unwrap();
        assert_eq!(first.changes_system(&places, &[]), after == 0o755);
        first.apply(&file, &places, &[], |_| ()).unwrap();
        assert_eq!(fs::metadata(&place).unwrap().mode() & 0o777, after);
        assert_eq!(fs::read_to_string(&place).unwrap(), text);
        assert!(
            !plan(&file, &places, PROGRAM)
                .unwrap()
                .changes_system(&places, &[])
        );
    }
    fs::remove_dir_all(root).unwrap();
}
