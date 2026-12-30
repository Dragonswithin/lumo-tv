// SPDX-License-Identifier: GPL-2.0-or-later
//! The catalog is replaceable. Installation, a pin and removal must be
//! authoritative even after the local catalog goes away.
mod support;

use lumo_hub::Hub;
use lumo_hub::library::{Catalog, Installed, Library};
use lumo_hub::package::{MAX_APPS, MAX_BYTES, Package, Position};
use lumo_line::hub::Sockets;
use lumo_line::page::{Answer, Choice, Order, Page, Value};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use support::{Scratch, catalog};

const INPUTS: Sockets = Sockets {
    retained: 1,
    visible: 31,
};

fn example() -> Package {
    Catalog::load(&catalog())
        .offers
        .remove("scoreboard")
        .unwrap()
}

fn offer(folder: &Path, app: &Package) {
    fs::write(
        folder.join(format!("{}.lumo", app.id)),
        serde_json::to_vec(app).unwrap(),
    )
    .unwrap();
}

fn action(hub: &Hub, screen: &str, row: &str) -> Order {
    let page = hub.page(screen, INPUTS).unwrap();
    let item = page.rows.iter().find(|r| r.id == row).unwrap();
    assert!(item.obstacle.is_empty());
    let Value::Page { id, .. } = &item.value else {
        panic!("missing page")
    };
    Order::Choose {
        page: INPUTS.id(1, screen),
        row: row.into(),
        choice: Choice::Text(id.clone()),
    }
}

fn select(hub: &mut Hub, page: &str, row: &str) {
    let lines = hub.respond(&action(hub, page, row));
    assert!(Answer::read(&lines).why.is_none(), "{lines:?}");
}

#[test]
fn every_shipped_choice_round_trips_and_stays_in_its_package() {
    let catalog = Catalog::load(&catalog());
    assert_eq!(catalog.rejected, 0);
    assert_eq!(catalog.offers.len(), 3);
    let scratch = Scratch::new("choices");
    let apps = catalog
        .offers
        .values()
        .map(|app| Installed {
            app: app.clone(),
            enabled: true,
        })
        .collect();
    Library {
        apps,
        ..Library::default()
    }
    .save(&scratch.0)
    .unwrap();
    let mut hub = Hub::open(&scratch.0, &scratch.0.join("absent")).unwrap();
    for (id, app) in &catalog.offers {
        for (i, screen) in app.screens.iter().enumerate() {
            let name = format!("run.{id}.{i}.99.0");
            let (_, pos) = Position::read(&name).unwrap();
            let address = INPUTS.id(432, &name);
            let lines = hub.respond(&Order::Page(address.clone()));
            let rendered = Page::read(&lines, &address).unwrap();
            assert_eq!(rendered.title, app.title);
            assert_eq!(rendered.about, pos.fill(&screen.heading));
            assert_eq!(rendered.rows.len(), screen.choices.len());
            for (row, button) in rendered.rows.iter().zip(&screen.choices) {
                assert_eq!(row.title, pos.fill(&button.label));
                assert_eq!(row.help, pos.fill(&screen.body));
                let Value::Page { id: target, .. } = &row.value else {
                    panic!("no choice")
                };
                assert_eq!(target, &pos.press(button).id(id));
                assert!(hub.page(target, INPUTS).is_some());
            }
        }
    }
}

#[test]
fn a_counter_never_wraps_and_a_session_has_no_outside_destination() {
    let app = example();
    let mut p = Position::default();
    for _ in 0..300 {
        p = p.press(&app.screens[0].choices[0]);
    }
    assert_eq!(p.fill("$a/$b"), "99/0");
    for _ in 0..300 {
        p = p.press(&app.screens[1].choices[1]);
    }
    assert_eq!(p.fill("$a/$b"), "0/0");
    for s in [
        "run.a.1.100.0",
        "run.a.2.1.-1",
        "run.a.3.1.0.foo",
        "run.a.1",
    ] {
        assert!(Position::read(s).is_none());
    }
}

#[test]
fn reject_damaged_or_oversized_files_links_and_unknown_capabilities() {
    let shelf = Scratch::new("reject");
    let dir = &shelf.0;
    let app = example();
    offer(dir, &app);
    symlink(dir.join("scoreboard.lumo"), dir.join("link.lumo")).unwrap();
    fs::create_dir(dir.join("folder.lumo")).unwrap();
    fs::write(dir.join("large.lumo"), vec![b' '; MAX_BYTES + 1]).unwrap();
    fs::write(dir.join("bad.lumo"), b"{").unwrap();
    fs::write(
        dir.join("different.lumo"),
        serde_json::to_vec(&app).unwrap(),
    )
    .unwrap();
    let mut extra = serde_json::to_value(&app).unwrap();
    extra["id"] = "extra".into();
    extra["screens"][0]["choices"][0]["command"] = "unrecognized".into();
    fs::write(dir.join("extra.lumo"), serde_json::to_vec(&extra).unwrap()).unwrap();
    fs::write(dir.join("unrelated.txt"), b"unrelated").unwrap();
    let result = Catalog::load(dir);
    assert_eq!(result.offers.len(), 1);
    assert_eq!(result.rejected, 6);
    symlink(dir, dir.join("linked")).unwrap();
    assert!(Catalog::load(&dir.join("linked")).offers.is_empty());
    assert_eq!(fs::read(dir.join("unrelated.txt")).unwrap(), b"unrelated");
}

#[test]
fn validate_the_entire_graph_before_offer_or_install() {
    let base = example();
    let mut bad = base.clone();
    bad.screens[1].choices[0].to = usize::MAX;
    assert!(!bad.valid());
    bad = base.clone();
    bad.screens.push(base.screens[1].clone());
    assert!(!bad.valid());
    bad = base.clone();
    bad.screens[0].choices[0].label = bad.screens[0].choices[1].label.clone();
    assert!(!bad.valid());
    bad = base.clone();
    bad.screens[0].body = "A\nB".into();
    assert!(!bad.valid());
    bad = base.clone();
    bad.title = " ".into();
    assert!(!bad.valid());
    bad = base.clone();
    for id in [
        "",
        "../a",
        "a.b",
        "score-board",
        "id with spaces",
        "12345678901234567890123",
    ] {
        bad.id = id.into();
        assert!(!bad.valid());
    }
    bad = base.clone();
    bad.version = 0;
    assert!(!bad.valid());
    bad = base;
    bad.format = 2;
    assert!(!bad.valid());
}

#[test]
fn publisher_follows_the_complete_offer_and_installed_copy_separately() {
    let shelf = Scratch::new("source");
    let data = Scratch::new("identity");
    for (_, app) in Catalog::load(&catalog()).offers {
        assert_eq!(app.publisher(), Some("Lumo TV"));
    }
    let mut app = example();
    offer(&shelf.0, &app);
    let mut hub = Hub::open(&data.0, &shelf.0).unwrap();
    let page = hub.page("detail.scoreboard", INPUTS).unwrap();
    assert!(page.about.starts_with("Lumo TV"));
    assert!(page.rows[0].help.starts_with("Lumo TV"));
    assert!(page.rows[0].help.contains("No network"));
    select(&mut hub, "detail.scoreboard", "install");

    // This catalog still offers the same title and ID, but a press of
    // Blue no longer adds a point. An ID or version alone cannot tell.
    app.screens[0].choices[0].count = None;
    assert!(app.valid());
    assert_eq!(app.publisher(), None);
    app.version = u32::MAX;
    app.title = "Name on the new package".into();
    offer(&shelf.0, &app);
    let mut hub = Hub::open(&data.0, &shelf.0).unwrap();
    let page = hub.page("detail.scoreboard", INPUTS).unwrap();
    assert!(page.about.starts_with("Lumo TV"));
    let upgrade = page.rows.iter().find(|row| row.id == "update").unwrap();
    assert!(upgrade.help.starts_with("Publisher unverified"));
    assert!(upgrade.help.contains(&format!("Version {}", app.version)));
    assert!(upgrade.help.contains("No network"));
    assert!(upgrade.help.contains(&app.title));
    assert!(upgrade.help.contains(&format!("{} bytes", app.bytes())));
    select(&mut hub, "detail.scoreboard", "update");
    let hub = Hub::open(&data.0, &shelf.0).unwrap();
    let page = hub.page("detail.scoreboard", INPUTS).unwrap();
    assert!(page.about.starts_with("Publisher unverified"));
    // Base reserves 44 pixels on either side of a 672-pixel panel.
    assert!(lumo_base::text::SMALL.width(&page.about) <= 672 - 2 * 44);
    assert!(
        page.rows[0]
            .help
            .contains(&format!("{} bytes", app.bytes()))
    );
}

#[test]
fn a_changed_offer_or_a_stale_key_never_installs_the_wrong_revision() {
    let shelf = Scratch::new("offers");
    let data = Scratch::new("upgrade");
    let mut app = example();
    offer(&shelf.0, &app);
    let mut hub = Hub::open(&data.0, &shelf.0).unwrap();
    let stale = action(&hub, "detail.scoreboard", "install");
    select(&mut hub, "detail.scoreboard", "install");
    assert!(Answer::read(&hub.respond(&stale)).why.is_some());
    let reply = hub.respond(&Order::Page(INPUTS.id(1, "edit")));
    let order = reply
        .iter()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|o| o["cards"].is_string())
        .unwrap();
    let (revision, _) = order["cards"].as_str().unwrap().split_once('/').unwrap();
    let move_card = Order::Choose {
        page: INPUTS.id(1, "edit"),
        row: "cards".into(),
        choice: Choice::Text(format!("{revision}/app.scoreboard,inputs,store")),
    };
    assert!(Answer::read(&hub.respond(&move_card)).why.is_none());
    assert!(Answer::read(&hub.respond(&move_card)).why.is_some());
    let saved = Library::load(&data.0).unwrap();
    assert!(
        saved
            .pins
            .as_ref()
            .unwrap()
            .contains(&"app.scoreboard".to_string())
    );
    app.version = 2;
    offer(&shelf.0, &app);
    let hub = Hub::open(&data.0, &shelf.0).unwrap();
    let stale = action(&hub, "detail.scoreboard", "update");
    app.version = 3;
    offer(&shelf.0, &app);
    let mut hub = Hub::open(&data.0, &shelf.0).unwrap();
    assert!(Answer::read(&hub.respond(&stale)).why.is_some());
    assert_eq!(Library::load(&data.0).unwrap(), saved);
    select(&mut hub, "detail.scoreboard", "update");
    assert_eq!(Library::load(&data.0).unwrap().apps[0].app, app);
    app.version = 1;
    offer(&shelf.0, &app);
    let mut hub = Hub::open(&data.0, &shelf.0).unwrap();
    assert!(
        !hub.page("detail.scoreboard", INPUTS)
            .unwrap()
            .rows
            .iter()
            .any(|row| row.id == "update")
    );
    select(&mut hub, "detail.scoreboard", "disable");
    assert!(hub.page("run.scoreboard.0.0.0", INPUTS).is_none());
    let saved = Library::load(&data.0).unwrap();
    assert!(
        !saved
            .pins
            .unwrap()
            .iter()
            .any(|id| id.contains("scoreboard"))
    );
    select(&mut hub, "remove.scoreboard", "remove");
    let saved = Library::load(&data.0).unwrap();
    assert!(saved.apps.is_empty());
    assert!(
        !fs::read_to_string(data.0.join("library.json"))
            .unwrap()
            .contains("scoreboard")
    );
}

#[test]
fn failed_commit_or_interrupted_write_never_publishes_the_stage() {
    let data = Scratch::new("stage");
    let mut hub = Hub::open(&data.0, &catalog()).unwrap();
    select(&mut hub, "detail.scoreboard", "install");
    let kept = Library::load(&data.0).unwrap();
    let stage = data.0.join("library.new");
    fs::write(&stage, b"partial data").unwrap();
    let install = action(&hub, "detail.lanternbay", "install");
    assert!(Answer::read(&hub.respond(&install)).why.is_some());
    assert!(hub.page("run.lanternbay.0.0.0", INPUTS).is_none());
    assert_eq!(Library::load(&data.0).unwrap(), kept);
    assert!(!stage.exists());
    let file = data.0.join("library.json");
    fs::write(&file, b"bad state").unwrap();
    assert!(Hub::open(&data.0, &catalog()).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"bad state");
}

#[test]
fn full_library_leaves_room_for_management_but_not_another_install() {
    let data = Scratch::new("full");
    let apps = (0..MAX_APPS)
        .map(|i| {
            let mut app = example();
            app.id = format!("demo{i}");
            Installed { app, enabled: true }
        })
        .collect();
    let mut saved = Library {
        apps,
        ..Library::default()
    };
    saved.save(&data.0).unwrap();
    let hub = Hub::open(&data.0, &catalog()).unwrap();
    assert!(hub.page("edit", INPUTS).unwrap().rows.len() <= 24);
    assert!(
        !hub.page("detail.scoreboard", INPUTS).unwrap().rows[0]
            .obstacle
            .is_empty()
    );
    assert!(hub.page("remove.demo0", INPUTS).is_some());
    saved.apps.push(Installed {
        app: example(),
        enabled: true,
    });
    assert!(saved.save(&data.0).is_err());
    assert_eq!(Library::load(&data.0).unwrap().apps.len(), MAX_APPS);
}
