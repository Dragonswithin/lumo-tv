// SPDX-License-Identifier: GPL-2.0-or-later
//! Made-up descriptions and reports for `descriptor.rs`: what is read, what
//! is skipped, what is refused and which keys come out.
use super::*;
fn map(hex: &str) -> Vec<u8> {
    hex.split_ascii_whitespace()
        .map(|v| u8::from_str_radix(v, 16).unwrap())
        .collect()
}
// Same simple layouts as the LE lab. Report Reference, not the
// notification, provides each report ID.
const KEYBOARD: &str = "05 01 09 06 a1 01 85 01 05 07 19 e0 29 e7 15 00 25 01 75 01 95 08 81 02
    75 08 95 01 81 01 19 00 29 65 15 00 25 65 95 06 81 00 c0";
const REMOTE: &str = "05 0c 09 01 a1 01 85 02 15 00 26 ff 03 19 00 2a ff 03 75 10 95 01 81 00 c0";
const MOUSE: &str = "05 01 09 02 a1 01 85 01 09 01 a1 00 05 09 19 01 29 03 15 00 25 01 75 01
    95 03 81 02 75 05 95 01 81 01 05 01 09 30 09 31 09 38 15 81 25 7f 75 08 95 03 81 06 c0 c0";

#[test]
fn keyboard_rows_and_remote_directions_match_linux_input() {
    let letters = (4..=29)
        .map(|usage| key((7, usage)).unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert!(
        letters
            .into_iter()
            .eq((16..=25).chain(30..=38).chain(44..=50))
    );
    for step in 0..4 {
        assert!(key((7, 79 + step)) == key((12, 0x45 - step)));
    }
    for (usage, number) in [
        (4, 30),
        (29, 44),
        (42, 14),
        (76, 111),
        (89, 79),
        (93, 76),
        (97, 73),
    ] {
        assert!(key((7, usage)) == Some(number));
    }
    assert!(key((7, 102)).is_none() && key((12, 0x30)).is_none());
}

#[test]
fn independent_keys_and_consumer_controls() {
    let mut d = Descriptor::parse(&[map(KEYBOARD), map(REMOTE)].concat()).unwrap();
    assert!(d.kind() == Kind::Keyboard && d.accepts(1) && d.accepts(2) && !d.accepts(0));
    let mut out = Vec::new();
    let chord = [2, 0, 4, 0, 0, 0, 0, 0];
    assert!(d.report(1, &chord, &mut out));
    assert!(d.report(1, &chord, &mut out));
    assert!(d.report(2, &[0xcd, 0], &mut out));
    assert!(d.report(1, &[0; 8], &mut out));
    assert!(d.report(2, &[0; 2], &mut out));
    let key = |code, value| Input::Key { code, value };
    assert!(
        out == [
            key(42, 1),
            key(30, 1),
            key(164, 1),
            key(30, 0),
            key(42, 0),
            key(164, 0)
        ]
    );
}

#[test]
fn unauthenticated_mouse_never_sends_keys_or_consumer_controls() {
    assert!(Descriptor::for_link(&map(KEYBOARD), false).is_err());
    assert!(Descriptor::for_link(&map(KEYBOARD), true).is_ok());
    let composite = [map(KEYBOARD), map(MOUSE), map(REMOTE)].concat();
    let mut d = Descriptor::for_link(&composite, false).unwrap();
    assert!(d.kind() == Kind::Mouse && !d.accepts(2));
    let mut out = Vec::new();
    let report = [1, 0, 4, 0, 0, 0, 0, 0, 1, 23, 0, 1];
    assert!(d.report(1, &[], &mut out) && !d.mouse_report(1));
    out.clear();
    assert!(d.report(1, &report, &mut out));
    assert!(d.mouse_report(1) && !d.mouse_report(2));
    assert!(
        out == [
            Input::Key {
                code: 272,
                value: 1
            },
            Input::Motion { dx: 23, dy: 0 },
            Input::Wheel { x: 0, y: 120 }
        ]
    );
    let mut d = Descriptor::for_link(&composite, true).unwrap();
    out.clear();
    assert!(d.accepts(2) && d.report(1, &report, &mut out));
    assert!(!d.mouse_report(1));
    assert!(out.contains(&Input::Key { code: 30, value: 1 }));
}

#[test]
fn short_zero_and_unused_local_items_do_not_change_keys() {
    let bytes = map(&KEYBOARD.replace("15 00", "14 38 49 03 59 05 78 89 03 99 05"));
    let mut d = Descriptor::parse(&bytes).unwrap();
    let mut out = Vec::new();
    assert!(d.report(1, &[0, 255, 4, 0, 0, 0, 0, 0], &mut out));
    assert!(d.report(1, &[0, 127, 102, 0, 0, 0, 0, 0], &mut out));
    assert!(
        out == [
            Input::Key { code: 30, value: 1 },
            Input::Key { code: 30, value: 0 }
        ]
    );
}

#[test]
fn an_invalid_report_releases_the_chord_and_a_good_report_clears_the_streak() {
    let mut d = Descriptor::parse(&map(KEYBOARD)).unwrap();
    let mut out = Vec::new();
    let held = [1, 0, 4, 0, 0, 0, 0, 0];
    assert!(d.report(1, &held, &mut out));
    let initial = std::mem::take(&mut out);
    for data in [
        &[0; 7][..],
        &[0; 9],
        &[0, 0, 1, 0, 0, 0, 0, 0],
        &[0, 0, 9, 9, 0, 0, 0, 0],
    ] {
        assert!(d.report(1, data, &mut out));
        assert!(out == [Input::Cancel]);
        out.clear();
    }
    assert!(d.report(1, &held, &mut out));
    assert!(out == initial);
    for count in 1..=16 {
        out.clear();
        assert_eq!(d.report(1, &[], &mut out), count < 16);
        assert!(out == [Input::Cancel]);
    }
}

#[test]
fn shared_keys_need_the_last_release_and_output_ids_do_not_subscribe() {
    let mut desc = map(REMOTE);
    desc.pop();
    desc.extend(map("85 04 91 02 c0"));
    desc.extend(map(&REMOTE.replace("85 02", "85 03")));
    let mut d = Descriptor::parse(&desc).unwrap();
    assert!(d.kind() == Kind::Remote && !d.accepts(4));
    let mut out = Vec::new();
    for id in [2, 3] {
        assert!(d.report(id, &[0xe9, 0], &mut out))
    }
    assert!(d.report(2, &[0, 0], &mut out));
    assert!(
        out == [Input::Key {
            code: 115,
            value: 1
        }]
    );
    assert!(d.report(3, &[0, 0], &mut out));
    assert!(
        out.last()
            == Some(&Input::Key {
                code: 115,
                value: 0
            })
    );
}

#[test]
fn mouse_reports_are_relative_and_padded() {
    let mut d = Descriptor::parse(&map(MOUSE)).unwrap();
    let mut out = Vec::new();
    assert!(d.kind() == Kind::Mouse);
    assert!(d.report(1, &[1, 12, 249, 255], &mut out));
    assert!(d.report(1, &[249, 0, 0, 0], &mut out));
    assert!(d.report(1, &[0, 128, 0, 0], &mut out));
    assert!(d.report(1, &[0; 4], &mut out));
    assert!(
        out == [
            Input::Key {
                code: 272,
                value: 1
            },
            Input::Motion { dx: 12, dy: -7 },
            Input::Wheel { x: 0, y: -120 },
            Input::Key {
                code: 272,
                value: 0
            }
        ]
    );
}

#[test]
fn side_buttons_packed_axes_fine_scroll_and_horizontal_pan() {
    let descriptor = map(
        "05 01 09 02 a1 01 05 09 19 01 29 08 15 00 25 01 75 01 95 08 81 02
        05 01 09 30 09 31 16 00 f8 26 ff 07 75 0c 95 02 81 06
        a1 02 a4 09 48 15 00 25 01 35 08 45 08 75 01 95 01 b1 02 b4
        09 38 15 81 25 7f 75 08 95 01 81 06 c0
        05 0c 0a 38 02 81 06 c0",
    );
    let mut d = Descriptor::parse(&descriptor).unwrap();
    let mut out = Vec::new();
    assert!(d.report(0, &[8, 0xff, 0x07, 0x80, 0xfe, 1], &mut out));
    assert!(
        out == [
            Input::Key {
                code: 275,
                value: 1
            },
            Input::Motion {
                dx: 2047,
                dy: -2048
            },
            Input::Wheel { x: 120, y: -30 }
        ]
    );
}

fn controller(other: bool) -> Vec<u8> {
    let mut desc = map("05 01 09 05 a1 01 85 01");
    let first = "05 01 09 30 09 31 15 00 27 ff ff 00 00 75 10 95 02 81 02";
    let second = "05 01 09 32 09 35 15 00 27 ff ff 00 00 75 10 95 02 81 02";
    let left = "05 02 09 c5 15 00 26 ff 03 75 0a 95 01 81 02 75 06 81 03";
    let right = "05 02 09 c4 15 00 26 ff 03 75 0a 95 01 81 02 75 06 81 03";
    let hat = "05 01 09 39 15 01 25 08 75 04 95 01 81 42";
    let buttons = "05 09 19 01 29 0f 15 00 25 01 75 01 95 0f 81 02";
    let share = "05 0c 09 b2 15 00 25 01 75 01 95 01 81 02";
    if other {
        for part in [
            second,
            first,
            right,
            left,
            share,
            buttons,
            hat,
            "75 0c 81 03 c0",
        ] {
            desc.extend(map(part))
        }
    } else {
        for part in [
            first,
            second,
            left,
            right,
            hat,
            "75 04 81 03",
            buttons,
            "95 01 81 03",
            share,
            "75 07 81 03 c0",
        ] {
            desc.extend(map(part))
        }
    }
    desc
}

#[test]
fn reordered_controller_layouts_preserve_share_and_all_axes() {
    for other in [false, true] {
        let mut d = Descriptor::parse(&controller(other)).unwrap();
        assert!(d.kind() == Kind::Controller);
        let fields: [u16; 8] = if other {
            [432, 50123, 111, 65432, 910, 231, 0x8003, 6]
        } else {
            [111, 65432, 432, 50123, 231, 910, 0x0106, 0x0140]
        };
        let mut data = fields
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let mut out = Vec::new();
        assert!(d.report(1, &data, &mut out));
        assert!(
            out == [Input::Controller {
                sticks: [111, 65432, 432, 50123],
                triggers: [231, 910],
                buttons: 0x4001,
                hat: 6,
                share: true
            }]
        );
        data[9] |= 4;
        assert!(d.report(1, &data, &mut out));
        assert!(out[0] == out[1]);
        data.fill(0);
        data[if other { 14 } else { 12 }] = 9;
        assert!(d.report(1, &data, &mut out));
        assert!(matches!(out.last(), Some(Input::Controller { hat: 0, .. })));
    }
}

#[test]
fn controller_reports_share_state_without_becoming_tv_keys() {
    let mut desc = map("05 01 09 05 a1 01 85 01 09 39 15 00 25 07 75 04 95 01 81 42
        85 02 05 09 09 01 15 00 25 01 75 01 95 01 81 02 c0");
    let mut d = Descriptor::parse(&desc).unwrap();
    let mut out = Vec::new();
    for (id, value) in [(1, 0), (2, 1), (1, 15), (2, 0)] {
        assert!(d.report(id, &[value], &mut out));
    }
    assert!(matches!(
        out.as_slice(),
        [
            Input::Controller {
                hat: 1,
                buttons: 0,
                ..
            },
            Input::Controller {
                hat: 1,
                buttons: 1,
                ..
            },
            Input::Controller {
                hat: 0,
                buttons: 1,
                ..
            },
            Input::Controller {
                hat: 0,
                buttons: 0,
                ..
            },
        ]
    ));
    desc.extend(map(REMOTE));
    desc.extend(map(&KEYBOARD.replace("85 01", "85 03")));
    let mut d = Descriptor::for_link(&desc, false).unwrap();
    assert!(d.kind() == Kind::Controller && !d.accepts(3));
    out.clear();
    assert!(d.report(2, &[1, 0xcd, 0], &mut out));
    assert!(matches!(
        out.as_slice(),
        [Input::Controller { buttons: 1, .. }]
    ));
}

#[test]
fn bounded_maps_and_values() {
    for bad in [
        "",
        "05 01 09 06 a1 01 85",
        "05 01 09 06 a1 01 85 00",
        "fe",
        "b4",
        "c0",
        "05 01 09 06 a1 01 05 07 19 20 29 01",
        "05 01 09 06 a1 01 75 01 97 ff ff ff ff 81 01 c0",
    ] {
        assert!(Descriptor::parse(&map(bad)).is_err());
    }
    assert!(Descriptor::parse(&[0xa4; DEPTH + 1]).is_err());
    assert!(Descriptor::parse(&[0; MAP + 1]).is_err());
    let mut output = Vec::new();
    for mut bytes in [map(KEYBOARD), map(REMOTE), map(MOUSE), controller(false)] {
        for i in 0..bytes.len() {
            assert!(Descriptor::parse(&bytes[..i]).is_err());
            let old = bytes[i];
            for change in [0, 1, 0x80, 0xff] {
                bytes[i] = change;
                if let Ok(mut d) = Descriptor::parse(&bytes) {
                    for index in 0..d.reports.len() {
                        let report = &d.reports[index];
                        let (id, len) = (report.id, report.bits.div_ceil(8));
                        for pattern in [0, 1, 0x80, 0xff] {
                            output.clear();
                            d.report(id, &vec![pattern; len], &mut output);
                        }
                    }
                }
            }
            bytes[i] = old;
        }
    }
}

// Keys as in KEYBOARD, then what a parser may not know. Each field keeps its
// bits, so the usage in the last byte still lands where it belongs.
const MIXED: &str = "05 01 09 06 a1 01 85 01
    05 07 19 e0 29 e7 15 00 25 01 75 01 95 08 81 02
    05 0c 09 cd 09 e9 75 01 95 02 81 0a 75 06 95 01 81 01
    75 20 95 01 09 30 81 02
    05 07 29 05 19 04 75 08 95 01 81 02
    a9 01 09 04 09 05 a9 00 81 02
    a1 01 05 07 19 04 29 04 15 00 25 01 75 08 95 01 81 02 c0
    05 0c 09 cd 09 e9 09 ea 15 01 25 03 75 08 95 01 81 00
    05 07 19 00 29 65 15 00 25 65 75 08 95 01 81 00 c0
    05 01 09 80 a1 01 85 02 09 81 15 00 25 01 75 08 95 01 81 02 c0";

#[test]
fn an_unknown_field_or_collection_only_loses_itself() {
    let mut d = Descriptor::parse(&map(MIXED)).unwrap();
    assert!(d.kind() == Kind::Keyboard && d.accepts(1) && !d.accepts(2));
    let mut out = Vec::new();
    let mut held = [0, 0xff, 1, 1, 1, 1, 1, 1, 1, 2, 4];
    assert!(d.report(1, &held, &mut out));
    let key = |code, value| Input::Key { code, value };
    // Volume up from the list, then the letter.
    assert!(out == [key(30, 1), key(115, 1)]);
    out.clear();
    (held[9], held[10]) = (4, 0);
    assert!(d.report(1, &held, &mut out));
    assert!(out == [key(30, 0), key(115, 0)]);
}

#[test]
fn a_refusal_names_the_item_and_its_place() {
    let refused = |hex: &str| Descriptor::parse(&map(hex)).err().unwrap().to_string();
    // An unknown global item, and a report longer than the limit.
    assert_eq!(refused("05 01 c4"), "map refused: item c4 value 0 byte 2");
    assert_eq!(
        refused("05 01 09 06 a1 01 75 20 96 00 01 81 02 c0"),
        "map refused: item 81 value 2 byte 11"
    );
    assert_eq!(
        refused("05 01 09 80 a1 01 75 08 95 01 81 02 c0"),
        "no report left"
    );
}

#[test]
fn media_keys_without_a_preferred_state_are_read() {
    // Keys and lock lights, two 16-bit consumer selectors with flags 0x60
    // and a vendor page of its own.
    let mut d = Descriptor::parse(&map(
        "05 01 09 06 a1 01 85 01 05 07 19 e0 29 e7 15 00 25 01 75 01 95 08 81 02
        05 08 19 01 29 05 95 05 91 02 75 03 95 01 91 01
        05 07 19 00 29 a4 15 00 26 a4 00 75 08 95 06 81 00 c0
        05 0c 09 01 a1 01 85 03 19 01 2a ff 02 15 01 26 ff 02 75 10 95 02 81 60 c0
        06 43 ff 0a 02 02 a1 01 85 11 09 02 15 00 26 ff 00 75 08 95 13 81 00 c0",
    ))
    .unwrap();
    assert!(d.kind() == Kind::Keyboard && d.accepts(1) && d.accepts(3) && !d.accepts(0x11));
    let mut out = Vec::new();
    assert!(d.report(3, &[0xe9, 0, 0, 0], &mut out));
    assert!(d.report(3, &[0; 4], &mut out));
    let key = |value| Input::Key { code: 115, value };
    assert!(out == [key(1), key(0)]);
}
