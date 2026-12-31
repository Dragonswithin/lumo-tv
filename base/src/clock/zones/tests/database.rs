// SPDX-License-Identifier: GPL-2.0-or-later
//! Every place of the world finds its clock among the rows of its part.
//!
//! This compares the rows with the zone database of the IANA for ten years. `zic`, which
//! comes with every Linux system, turns the database into the moments at which the clocks
//! change, so nothing here depends on how `Rule` reads a line.
//!
//! The database is the archive tzdata of `tools/sources.lock`. `make fetch` puts it into the
//! folder `sources`, or into the one that LUMO_SOURCES names. The database of the PC does
//! not count, because it changes with each update. Without the archive or without `zic`,
//! the test only says that it has compared nothing.
//!
//! To renew the rows, change the archive in `tools/sources.lock` to the newest one of
//! https://data.iana.org/time-zones/releases and YEARS to the next ten years. The test
//! then names every place whose clocks now go in another way.
use super::super::*;
use crate::clock::{DAY, Daylight, days};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const YEARS: Range<i64> = 2027..2037;

/// The files with the clocks, and the one with the places.
const CLOCKS: [&str; 9] = [
    "africa",
    "antarctica",
    "asia",
    "australasia",
    "europe",
    "northamerica",
    "southamerica",
    "etcetera",
    "backward",
];
const PLACES: &str = "zone.tab";

/// Places whose clocks differ from every row during these years, and why.
const WITHOUT: [(&str, &str); 5] = [
    ("Antarctica/Troll", "only a research station"),
    (
        "America/Havana",
        "has no winter time before the fall of 2027",
    ),
    ("America/Danmarkshavn", "only a weather station"),
    (
        "Asia/Gaza",
        "ends the summer a week earlier in 2036, for Ramadan",
    ),
    ("Asia/Hebron", "like Gaza"),
];

/// How far clocks are ahead of UTC at the beginning of `YEARS`, and each change after it.
type Course = Vec<(i64, i64)>;

fn course(ahead: impl Fn(i64) -> i64) -> Course {
    let [start, end] = [YEARS.start, YEARS.end].map(|year| days(year, 1, 1) * DAY);
    let mut course = vec![(start, ahead(start))];
    for day in (start..end).step_by(DAY as usize) {
        let last = course[course.len() - 1].1;
        let (mut before, mut after) = (day, day + DAY);
        if ahead(after) == last {
            continue;
        }
        while after - before > 1 {
            let middle = (before + after) / 2;
            if ahead(middle) == last {
                before = middle;
            } else {
                after = middle;
            }
        }
        course.push((after, ahead(after)));
    }
    course
}

/// Read a file of `zic`: a head with six numbers, then the moments of all changes, the
/// kind of time that begins with each, and the kinds.
fn read(file: &Path) -> Course {
    let data = fs::read(file).unwrap();
    let number = |at: usize| i32::from_be_bytes(data[at..at + 4].try_into().unwrap());
    let count = number(32) as usize;
    let (moments, kinds) = (44, 44 + 4 * count);
    let ahead = |kind: usize| i64::from(number(kinds + count + 6 * kind));
    let changes: Vec<_> = (0..count)
        .map(|i| {
            let kind = data[kinds + i] as usize;
            (i64::from(number(moments + 4 * i)), ahead(kind))
        })
        .collect();
    course(|time| {
        let next = changes.partition_point(|(moment, _)| *moment <= time);
        next.checked_sub(1).map_or(ahead(0), |last| changes[last].1)
    })
}

/// The archive, or what is missing.
fn archive() -> Result<PathBuf, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let lock = fs::read_to_string(root.join("tools/sources.lock")).unwrap();
    let line = lock.lines().find(|line| line.contains("/tzdata")).unwrap();
    let (sum, name) = (&line[..64], line.rsplit('/').next().unwrap());
    let folder = env::var_os("LUMO_SOURCES").map_or(root.join("sources"), PathBuf::from);
    let archive = folder.join(name);
    if !archive.is_file() {
        return Err(archive.display().to_string());
    }
    let real = Command::new("sha256sum").arg(&archive).output().unwrap();
    assert!(real.stdout.starts_with(sum.as_bytes()), "another {name}");
    Ok(archive)
}

/// All places with their countries and how their clocks go, or what is missing.
fn places() -> Result<Vec<(String, String, Course)>, String> {
    let archive = archive()?;
    let out = Path::new(env!("OUT_DIR"));
    let [files, zones] = ["tzdata", "zones"].map(|name| out.join(name));
    fs::create_dir_all(&files).unwrap();
    let mut tar = Command::new("tar");
    tar.arg("-xf").arg(archive).arg("-C").arg(&files);
    assert!(tar.args(CLOCKS).arg(PLACES).status().unwrap().success());
    // The fat form has all changes until 2037 and not only a rule for them.
    let mut zic = Command::new("zic");
    zic.args(["-b", "fat", "-d"]).arg(&zones);
    match zic.args(CLOCKS.map(|name| files.join(name))).status() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Err("zic".into()),
        status => assert!(status.unwrap().success()),
    }
    let table = fs::read_to_string(files.join(PLACES)).unwrap();
    let lines = table.lines().filter(|line| !line.starts_with('#'));
    let places = lines.map(|line| {
        let mut fields = line.split('\t');
        let country = fields.next().unwrap();
        let name = fields.nth(1).unwrap();
        (name.into(), country.into(), read(&zones.join(name)))
    });
    Ok(places.collect())
}

/// The part of the world in which people look for a place.
fn part(name: &str, country: &str) -> &'static str {
    let ocean_or_land = name.split('/').next().unwrap();
    match (ocean_or_land, country) {
        (_, "US" | "CA" | "MX" | "GL" | "PM" | "BM" | "PR" | "VI") => "North America",
        ("America", _) | (_, "FK" | "GS" | "CL" | "EC") => "South America",
        ("Europe" | "Arctic", _) | (_, "CY" | "PT" | "ES" | "FO" | "IS") => "Europe",
        ("Africa" | "Atlantic", _) | (_, "MU" | "RE" | "SC" | "MG" | "KM" | "YT") => "Africa",
        ("Asia", "IL" | "PS" | "LB" | "SY" | "JO" | "IQ" | "SA" | "KW") => "Middle East",
        ("Asia", "BH" | "QA" | "YE" | "AE" | "OM" | "IR") => "Middle East",
        ("Asia" | "Indian", _) => "Asia",
        // The people of a station take the clock of any place.
        ("Antarctica", _) => "",
        _ => "Australia and Pacific",
    }
}

#[test]
fn every_place_has_a_row_with_its_clock() {
    let places = match places() {
        Ok(places) => places,
        Err(missing) => {
            // Nobody would see `eprintln` in a test that passes.
            let mut all = std::io::stderr();
            let text = "warning: no clock was compared with the zone database, without";
            return writeln!(all, "{text} {missing}").unwrap();
        }
    };
    let rows: Vec<_> = PARTS
        .iter()
        .flat_map(|part| part.zones.iter().map(|zone| (part.name, zone)))
        .map(|(part, zone)| {
            let rule = zone.rule().unwrap();
            (part, zone, course(|time| rule.ahead(time, Daylight::Auto)))
        })
        .collect();
    assert!(places.len() > 400);
    let mut without = Vec::new();
    for (name, country, clock) in &places {
        let part = part(name, country);
        let is_same = |(own, _, course): &(&str, _, Course)| {
            (part.is_empty() || *own == part) && course == clock
        };
        if !rows.iter().any(is_same) {
            without.push(name.as_str());
        }
    }
    assert_eq!(without, WITHOUT.map(|(name, _)| name));
    // So does the place that a browser hears of. For Cuba and Gaza it is the place itself.
    for (_, zone, clock) in &rows {
        if without.contains(&zone.id()) {
            continue;
        }
        let file = Path::new(env!("OUT_DIR")).join("zones").join(zone.id());
        assert!(read(&file) == *clock, "{} for {}", zone.id(), zone.name);
    }
    // A town that a row names is one of those with its clock.
    let towns: BTreeMap<_, _> = places
        .iter()
        .filter(|(name, ..)| !without.contains(&name.as_str()))
        .map(|(name, country, clock)| {
            let town = name.rsplit('/').next().unwrap().replace('_', " ");
            ((part(name, country), town), clock)
        })
        .collect();
    let mut known = 0;
    for (part, zone, clock) in &rows {
        for town in zone.name.split(", ").chain(zone.places.split(", ")) {
            if let Some(real) = towns.get(&(*part, plain(town))) {
                assert!(*real == clock, "{town} in {}", zone.name);
                known += 1;
            }
        }
    }
    assert!(known > 150);
}

/// The name of a town as the database writes it.
fn plain(town: &str) -> String {
    let letters = town.chars().map(|letter| match letter {
        'á' | 'ã' => 'a',
        'é' => 'e',
        'í' => 'i',
        'ó' => 'o',
        'ü' | 'ú' => 'u',
        'ç' => 'c',
        other => other,
    });
    letters.collect()
}
