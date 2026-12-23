// SPDX-License-Identifier: GPL-2.0-or-later
//! home/service/src/properties.rs with areas in the layout of the TV's `init`, and with
//! damaged ones. The lab (home/service/lab.py) also has the place where the TV keeps its
//! own.
use lumo_service::properties::Properties;
use std::fs::File;
use std::io::{ErrorKind, Write};

const SIZE: usize = 32 * 1024;
/// Where `init` puts the first property, and how far apart they are.
const FIRST: usize = 1024;
const NEXT: usize = 128;

fn area(properties: &[(&str, &str)]) -> Vec<u8> {
    let mut area = vec![0; SIZE];
    let mut put = |at: usize, bytes: &[u8]| area[at..at + bytes.len()].copy_from_slice(bytes);
    let word = |number: usize| (number as u32).to_le_bytes();
    put(0, &word(properties.len()));
    put(8, b"PROPvOCE");
    for (index, (name, value)) in properties.iter().enumerate() {
        let place = FIRST + NEXT * index;
        put(32 + 4 * index, &word(name.len() << 24 | place));
        put(place, name.as_bytes());
        put(place + 32, &word(value.len() << 24));
        put(place + 36, value.as_bytes());
    }
    area
}

/// The file with this area, which has no name.
fn file(area: &[u8]) -> File {
    let path = std::env::temp_dir().join(format!("lumo-area-{}-{:p}", std::process::id(), area));
    let mut file = File::create_new(&path).unwrap();
    file.write_all(area).unwrap();
    let again = File::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    again
}

#[test]
fn a_property_has_exactly_one_value() {
    let long = "x".repeat(91);
    let all = [
        ("ro.first", "1"),
        ("sys.long", &long),
        ("sys.ready", "true"),
    ];
    let properties = Properties::new(file(&area(&all))).unwrap();
    for (name, value) in all {
        assert!(properties.is(name, value), "{name}");
    }
    for (name, value) in [
        ("sys.ready", "tru"),
        ("sys.ready", "true "),
        ("sys.ready", ""),
        ("sys.read", "true"),
        ("sys.ready2", "true"),
        ("ro.first", "true"),
        ("nobody", ""),
        ("", ""),
    ] {
        assert!(!properties.is(name, value), "{name} {value}");
    }
}

/// `init` writes a new property first and counts it afterwards.
#[test]
fn only_a_property_that_counts_is_there() {
    let mut early = area(&[("sys.ready", "true")]);
    early[0] = 0;
    assert!(
        !Properties::new(file(&early))
            .unwrap()
            .is("sys.ready", "true")
    );
}

#[test]
fn an_unknown_area_is_an_error() {
    let mut other = area(&[]);
    other[12] = b'2';
    for (bytes, expected) in [
        (&other[..], ErrorKind::InvalidData),
        (&area(&[])[..SIZE - 1], ErrorKind::UnexpectedEof),
    ] {
        let error = Properties::new(file(bytes)).err().unwrap();
        assert_eq!(error.kind(), expected);
    }
}

#[test]
fn a_damaged_area_has_no_properties() {
    let good = area(&[("sys.ready", "true")]);
    // Far too many properties, and one that lies outside of the area.
    let mut many = good.clone();
    many[..4].fill(0xff);
    let mut outside = good.clone();
    outside[32..36].fill(0xff);
    assert!(
        Properties::new(file(&many))
            .unwrap()
            .is("sys.ready", "true")
    );
    for area in [many, outside] {
        assert!(
            !Properties::new(file(&area))
                .unwrap()
                .is("sys.other", "true")
        );
    }
}
