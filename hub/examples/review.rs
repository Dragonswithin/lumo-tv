// SPDX-License-Identifier: GPL-2.0-or-later
//! Headless comparison of real base and Hub frames with synthetic inputs.
//! No persistent lab state or graphical front end. Each file is one raw
//! 1920 x 1080 ARGB surface, little endian. Compare the host and ARM runs.
#[path = "../tests/common/mod.rs"]
mod common;

use common::Room;
use lumo_base::format::{Format, Heard};
use lumo_base::settings::general::{HUB, NETWORK, PHONE_CONTROL, PLAYER};
use lumo_base::{canvas::Canvas, view::View};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn main() {
    let folder = PathBuf::from(std::env::args_os().nth(1).expect("new output directory"));
    fs::create_dir(&folder).unwrap();
    let mut tv = Room::new("review");
    let mut canvas = Canvas::new();
    let mut view = View::new();
    tv.input("HDMI-5");
    tv.tv.picture(
        Some(lumo_base::signal::Signal {
            width: 1920,
            height: 1080,
            interlaced: false,
            rate: 120,
            hdr: None,
        }),
        tv.now,
    );
    tv.tv.hears(Some(Heard {
        format: Format::Stereo,
        leaves: Format::Stereo,
    }));
    tv.now += Duration::from_secs(8);
    tv.show();
    let mut total = 0;
    let frames = [
        ("menu", "menu"),
        ("inputs", "back input up"),
        ("watch", "ok"),
        ("devices-focus", "right"),
        ("settings-focus", "down"),
        ("store-focus", "up left"),
        ("store-first", "ok"),
        ("store-next", "down"),
        ("store", "down"),
        ("package", "ok"),
        ("installed", "ok"),
        ("score-start", "ok"),
        ("score-one", "ok"),
        ("score-two", "ok"),
        ("score-focus", "down"),
        ("scoreboard", "ok"),
        ("apps", "exit"),
        ("devices", "right right ok"),
        ("tools", "back down ok"),
        ("settings", "down down ok"),
        ("pairing", "back down down ok"),
        ("assistant", "down"),
        ("favorites-focus", "back up up up up"),
        ("edit", "ok"),
        ("edit-moving", "ok down"),
        ("edit-saved", "ok"),
        ("guide", "back down down down ok"),
        ("watch-no-signal", "exit home"),
        ("watch-long", "right right ok down down down down"),
        ("current-input", "down"),
        ("input-focus", "back"),
        ("exit", "exit"),
        ("home", "home"),
    ];
    for (name, keys) in frames {
        if name == "home" {
            // Use a real local install and the same optional Player card
            // as the TV. Opening the page never contacts a media server.
            tv.keys("down ok ok up up ok down ok");
            tv.tv.found(vec![&NETWORK, &PHONE_CONTROL, &HUB, &PLAYER]);
            tv.keys("exit");
        }
        if name == "watch-long" {
            tv.send(json!({"order":"set","path":"devices/hdmi5/name_input","value":"Cinéma et jeux du salon"}));
            tv.show();
        }
        tv.keys(keys);
        let frame = tv.frame();
        let begin = Instant::now();
        for n in 0..10 {
            let next = view.draw_with(
                &mut canvas,
                &frame,
                tv.tv.keyboard(),
                tv.now + Duration::from_millis(100 * n),
            );
            if next.is_none() {
                break;
            }
        }
        let elapsed = begin.elapsed();
        let pixels = canvas.take_changes().size();
        tv.now += Duration::from_secs(1);
        let idle = view.draw(&mut canvas, &frame, tv.now);
        assert!(idle.is_none() && canvas.take_changes().size() == 0);
        total += 1;
        let raw: Vec<u8> = canvas
            .pixels()
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        fs::write(folder.join(format!("{name}.argb")), raw).unwrap();
        println!(
            "{name:14}  {pixels:8} changed pixels  {} us",
            elapsed.as_micros()
        );
        match name {
            "watch" => tv.at("watch", "store"),
            "devices-focus" => tv.at("watch", "inputs"),
            "settings-focus" => tv.at("watch", "settings"),
            "store-focus" => tv.at("watch", "store"),
            "favorites-focus" => tv.at("tools", "edit"),
            "store-first" => tv.at("store", "lanternbay"),
            "store-next" => tv.at("store", "quickcount"),
            "package" => tv.at("detail.scoreboard", "install"),
            "score-one" => tv.at("run.scoreboard.0.1.0", "button0"),
            "score-focus" => tv.at("run.scoreboard.0.2.0", "button1"),
            "scoreboard" => tv.at("run.scoreboard.0.2.1", "button1"),
            "assistant" => tv.at("assistant", "add"),
            "edit-moving" | "edit-saved" => tv.at("edit", "app.scoreboard"),
            "guide" => tv.at("guide", "open"),
            "watch-no-signal" => {
                tv.at("watch", "store");
                assert!(tv.tv.signal().is_none() && tv.tv.sound().is_none());
                assert!(frame.hub.as_ref().unwrap().page.about.is_empty());
            }
            "current-input" => tv.at("devices", "lumohub"),
            "input-focus" => tv.at("watch", "inputs"),
            "watch-long" => {
                tv.at("devices", "hdmi5");
                assert_eq!(
                    frame.hub.as_ref().unwrap().page.about,
                    "Cinéma et jeux du salon"
                );
            }
            "exit" => tv.at("watch", "store"),
            "home" => {
                tv.at("watch", "tv.player");
                let home = &frame.hub.as_ref().unwrap().page;
                let ids: Vec<_> = home.rows.iter().map(|row| row.id.as_str()).collect();
                assert_eq!(
                    ids,
                    ["tv.player", "app.scoreboard", "store", "inputs", "settings"]
                );
            }
            _ => {}
        }
    }
    assert_eq!(tv.orders.len(), 2, "only the selections of HDMI-5 and Hub");
    tv.input("HDMI-5");
    tv.socket(5);
    println!(
        "{total} frames, idle redraws 0, library {} bytes",
        tv.files.0.join("library.json").metadata().unwrap().len()
    );
}
