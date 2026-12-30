// SPDX-License-Identifier: GPL-2.0-or-later
//! A full local catalog for tests only. Keep it out of the three playable offers.
use lumo_hub::package::{Button, Count, MAX_APPS, MAX_BYTES, Package, Screen};
use std::fs;
use std::path::Path;

pub fn id(series: char, number: usize) -> String {
    format!("capacity{series}{number:013}")
}

pub fn supply(folder: &Path, series: char) {
    for number in 1..=MAX_APPS {
        let mut app = Package {
            format: 1,
            keep_awake: false,
            id: id(series, number),
            title: format!("Capacity {series}{number:02}"),
            version: 1,
            summary: "Synthetic app for a full library on a virtual TV.".into(),
            screens: (0..32)
                .map(|i| Screen {
                    heading: format!("Page {} of 32. Score $a", i + 1),
                    body: "Capacity test.".into(),
                    choices: (1..=4)
                        .map(|j| Button {
                            label: format!("Choice {j} on page {:02}", i + 1),
                            to: (i + j) % 32,
                            count: Some(Count::AddA),
                        })
                        .collect(),
                })
                .collect(),
        };
        // Each quote occupies two bytes on disk. Fill from the end so the
        // first few screens have ordinary, readable text for remote tests.
        let mut remaining = MAX_BYTES - app.bytes();
        for screen in app.screens.iter_mut().rev() {
            let bytes = remaining.min(2 * (150 - screen.body.len()));
            screen.body.push_str(&"\"".repeat(bytes / 2));
            if !bytes.is_multiple_of(2) {
                screen.body.push('.');
            }
            remaining -= bytes;
        }
        assert!(app.valid());
        let data = serde_json::to_vec(&app).unwrap();
        assert_eq!(data.len(), MAX_BYTES);
        fs::write(folder.join(format!("{}.lumo", app.id)), data).unwrap();
    }
}
