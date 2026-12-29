// SPDX-License-Identifier: GPL-2.0-or-later
//! Headless comparison of real base and Hub frames with synthetic inputs.
//! No persistent lab state or graphical front end. Each file is one raw
//! 1920 x 1080 ARGB surface, little endian. Compare the host and ARM runs.
#[path = "../tests/common/mod.rs"]
mod common;

use common::Room;
use lumo_base::format::{Format, Heard};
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
    let (picture, sound) = (tv.tv.signal(), tv.tv.sound());
    let mut total = 0;
    let frames = [
        ("menu", "menu"),
        ("inputs", "back input up"),
        ("watch", "ok"),
        ("details-focus", "right"),
        ("guide-focus", "down"),
        ("store-focus", "left"),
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
        ("apps", "exit home down down ok"),
        ("devices", "back right ok"),
        ("tools", "back right ok"),
        ("signal", "ok"),
        ("pairing", "back down down ok"),
        ("assistant", "down"),
        ("favorites-focus", "back back right"),
        ("edit", "ok"),
        ("edit-scrolled", "down down down down down down down"),
        ("edit-title", "up up up up up up up up"),
        ("guide", "back left ok down ok"),
        ("watch-no-signal", "exit home"),
        ("watch-long", ""),
        (
            "watch-four",
            "down down right right right ok down down down down ok back",
        ),
        ("input-focus", "up"),
        ("exit", "down ok up up ok down ok exit"),
    ];
    for (name, keys) in frames {
        if name == "watch-no-signal" {
            tv.tv.picture(None, tv.now);
            tv.tv.hears(None);
        } else if name == "watch-long" {
            tv.tv.picture(picture, tv.now);
            tv.tv.hears(sound);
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
            "watch" => tv.at("watch", "return"),
            "details-focus" => tv.at("watch", "details"),
            "guide-focus" => tv.at("watch", "guide"),
            "store-focus" => tv.at("watch", "store"),
            "favorites-focus" => tv.at("watch", "edit"),
            "store-first" => tv.at("store", "lanternbay"),
            "store-next" => tv.at("store", "quickcount"),
            "package" => tv.at("detail.scoreboard", "install"),
            "score-one" => tv.at("run.scoreboard.0.1.0", "button0"),
            "score-focus" => tv.at("run.scoreboard.0.2.0", "button1"),
            "scoreboard" => tv.at("run.scoreboard.0.2.1", "button1"),
            "assistant" => tv.at("assistant", "add"),
            "edit-scrolled" => tv.at("edit", "signal"),
            "guide" => tv.at("guide", "open"),
            "watch-no-signal" => {
                tv.at("watch", "return");
                assert_eq!(
                    frame.hub.as_ref().unwrap().signal.as_deref(),
                    Some("No picture  ·  No sound")
                );
            }
            "watch-long" => {
                tv.at("watch", "return");
                assert_eq!(
                    frame.hub.as_ref().unwrap().page.about,
                    "Cinéma et jeux du salon"
                );
            }
            "watch-four" => tv.at("watch", "edit"),
            "input-focus" => tv.at("watch", "hdmi5"),
            "exit" => tv.socket(5),
            _ => {}
        }
    }
    assert_eq!(tv.orders.len(), 1, "only the initial selection of HDMI-5");
    println!(
        "{total} frames, idle redraws 0, library {} bytes",
        tv.files.0.join("library.json").metadata().unwrap().len()
    );
}
