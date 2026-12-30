// SPDX-License-Identifier: GPL-2.0-or-later
//! What is set, what a file keeps of it, and the picture modes.
use super::general::{AUTO_POWER_OFF, CURRENT_INPUT, FULL_COLOR, HIDE_INPUT, SLEEP_TIMER, VOLUME};
use super::modes::Refused;
use super::picture::{
    ASPECT_RATIO, AUTOMATIC_MODE, BACKLIGHT, COLOR_SPACE, COLOR_TEMPERATURE, GAME_LOW_LATENCY,
    GAMMA, HORIZONTAL_POSITION, HORIZONTAL_SIZE, PICTURE_MODE, TINT, VERTICAL_POSITION,
    VERTICAL_SIZE,
};
use super::sound::{AUDIO_MODE, BAND_3K_HZ, BAND_100_HZ, CEC, SPEAKERS};
use super::time::TIME_ZONE;
use super::*;
use crate::controller::Talk;
use crate::fit::{Aspect, Fit};
use crate::look::tuner::{self, Tuner};
use crate::look::{ColorTemperature, Level, Mode, Range};

fn hdmi(number: u8) -> Input {
    Input::hdmi(number).unwrap()
}

fn choose(settings: &mut Settings, input: Input, name: &str) {
    let modes = settings.choices(&PICTURE_MODE, input);
    let place = modes.iter().position(|mode| mode == name).expect("a mode");
    settings.set(&PICTURE_MODE, input, place as i16);
}

#[test]
fn a_value_belongs_to_its_input_and_its_mode() {
    let mut settings = Settings::default();
    settings.set(&BACKLIGHT, hdmi(1), 33);
    choose(&mut settings, hdmi(1), "Game");
    assert_eq!(settings.look(hdmi(1)), Look::GAME);
    settings.set(&BACKLIGHT, hdmi(1), 44);
    choose(&mut settings, hdmi(1), "Standard*");
    assert_eq!(settings.value(&BACKLIGHT, hdmi(1)), 33);
    assert_eq!(settings.look(hdmi(2)), Look::STANDARD);
    let text = "hdmi1.Game.backlight = 44\nhdmi1.Standard.backlight = 33\n\
                hdmi1.picture_mode = Standard\n";
    assert_eq!(settings.text(), text);
}

#[test]
fn the_size_and_the_place_of_a_picture_are_told_apart_in_the_file() {
    let mut settings = Settings::default();
    for (setting, value) in [
        (&ASPECT_RATIO, 3),
        (&HORIZONTAL_SIZE, 1),
        (&VERTICAL_SIZE, -2),
        (&HORIZONTAL_POSITION, 3),
        (&VERTICAL_POSITION, -4),
    ] {
        settings.set(setting, hdmi(2), value);
    }
    let fit = Fit {
        aspect: Aspect::Zoom,
        wider: 1,
        higher: -2,
        right: 3,
        up: -4,
    };
    assert_eq!(settings.look(hdmi(2)).fit, fit);
    assert_eq!(settings.look(hdmi(1)).fit, Fit::USUAL);
    let text = "hdmi2.aspect_ratio = Zoom\nhdmi2.picture_position/horizontal = 3\n\
                hdmi2.picture_position/vertical = -4\nhdmi2.picture_size/horizontal = 1\n\
                hdmi2.picture_size/vertical = -2\n";
    assert_eq!(settings.text(), text);
    assert_eq!(Settings::read(text), settings);
}

#[test]
fn the_color_space_belongs_to_the_device_and_not_to_a_mode() {
    let mut settings = Settings::default();
    settings.set(&COLOR_SPACE, hdmi(3), 2);
    choose(&mut settings, hdmi(3), "Vivid");
    assert_eq!(settings.look(hdmi(3)).range, Range::Full);
    settings.reset_mode(hdmi(3));
    assert_eq!(settings.look(hdmi(3)).range, Range::Full);
    let text = "hdmi3.color_space = RGB\nhdmi3.picture_mode = Vivid\n";
    assert_eq!(settings.text(), text);
}

#[test]
fn a_usual_value_needs_no_line() {
    let mut settings = Settings::default();
    settings.set(&TINT, hdmi(1), -5);
    assert_eq!(settings.mode_title(hdmi(1)), "Standard*");
    assert_eq!(settings.mode_title(hdmi(2)), "Standard");
    settings.set(&TINT, hdmi(1), 0);
    assert!(!settings.is_changed_mode(hdmi(1)));
    settings.set(&VOLUME, hdmi(1), 20);
    assert_eq!(settings.text(), "");
}

#[test]
fn the_socket_for_a_computer_is_quick_in_every_usual_mode() {
    let is_quick = |settings: &Settings, number| settings.look(hdmi(number)).low_latency;
    let mut settings = Settings::default();
    for name in ["Standard", "Calibrated", "Calibrated Dark", "Vivid"] {
        for number in 1..=5 {
            choose(&mut settings, hdmi(number), name);
            assert_eq!(is_quick(&settings, number), number == 5, "{name}, {number}");
        }
    }
    // It can be turned off, and that stays.
    settings.set(&GAME_LOW_LATENCY, hdmi(5), 0);
    let mut settings = Settings::read(&settings.text());
    assert!(!is_quick(&settings, 5) && settings.is_changed_mode(hdmi(5)));
    settings.reset_mode(hdmi(5));
    assert!(is_quick(&settings, 5));
    // A saved mode is the same everywhere.
    settings.save_mode(hdmi(5), "Work").unwrap();
    choose(&mut settings, hdmi(1), "Work");
    assert!(is_quick(&settings, 5) && is_quick(&settings, 1));
    settings.set(&GAME_LOW_LATENCY, hdmi(1), 0);
    assert!(!is_quick(&settings, 5) && !is_quick(&settings, 1));
}

#[test]
fn a_reset_leaves_the_other_modes_and_inputs_alone() {
    let mut settings = Settings::default();
    settings.set(&BACKLIGHT, hdmi(1), 10);
    settings.set(&BACKLIGHT, hdmi(2), 20);
    // This name is the beginning of another one.
    choose(&mut settings, hdmi(1), "Calibrated Dark");
    settings.set(&BACKLIGHT, hdmi(1), 31);
    choose(&mut settings, hdmi(1), "Calibrated");
    settings.set(&BACKLIGHT, hdmi(1), 40);
    settings.reset_mode(hdmi(1));
    assert_eq!(settings.look(hdmi(1)), Look::CALIBRATED);
    let modes = settings.choices(&PICTURE_MODE, hdmi(1));
    let expected = ["Standard*", "Calibrated", "Calibrated Dark*"];
    assert_eq!(modes[..3], expected);
    assert_eq!(settings.value(&BACKLIGHT, hdmi(2)), 20);
}

/// The backlight of both kinds of pictures.
fn lights(settings: &Settings, input: Input) -> [u8; 2] {
    let looks = settings.looks(input);
    [looks.usual.backlight, looks.hdr.backlight]
}

#[test]
fn an_hdr_picture_has_values_of_its_own_in_the_same_mode() {
    let mut settings = Settings::default();
    choose(&mut settings, hdmi(1), "Calibrated Dark");
    settings.set(&BACKLIGHT, hdmi(1), 20);
    settings.for_hdr(true);
    assert_eq!(settings.mode_title(hdmi(1)), "Calibrated Dark");
    assert_eq!(settings.value(&BACKLIGHT, hdmi(1)), 50);
    settings.set(&BACKLIGHT, hdmi(1), 80);
    assert_eq!(settings.mode_title(hdmi(1)), "Calibrated Dark*");
    assert_eq!(lights(&settings, hdmi(1)), [20, 80]);
    // The file has both. Which ones count is up to the next picture.
    let read = Settings::read(&settings.text());
    assert_eq!(lights(&read, hdmi(1)), [20, 80]);
    assert!(!read.are_for_hdr());
    // A reset is about the values that a person sees at the moment.
    settings.reset_mode(hdmi(1));
    assert_eq!(lights(&settings, hdmi(1)), [20, 50]);
    // The mode itself and the size of the picture are the same for both.
    choose(&mut settings, hdmi(1), "Game");
    settings.set(&ASPECT_RATIO, hdmi(1), 1);
    settings.for_hdr(false);
    assert_eq!(settings.mode_title(hdmi(1)), "Game");
    let looks = settings.looks(hdmi(1));
    assert_eq!(
        (looks.usual.mode, looks.usual.fit),
        (Mode::Game, looks.hdr.fit)
    );
}

/// A picture with this many lines and this rate.
fn arrives(settings: &mut Settings, height: u16, rate: u16) {
    settings.for_picture(Some(Signal {
        width: 1920,
        height,
        interlaced: false,
        rate,
        hdr: None,
    }));
}

/// The mode of each socket for a picture that arrives, and whether Lumo has chosen it.
fn modes_for(settings: &mut Settings, height: u16, rate: u16) -> [(String, bool); 5] {
    arrives(settings, height, rate);
    Input::ALL.map(|input| {
        let is_automatic = settings.value(&AUTOMATIC_MODE, input) != 0;
        (settings.mode_title(input), is_automatic)
    })
}

/// The file of a new one is empty, and that of one after a reset, see `reset`.
#[test]
fn lumo_chooses_the_mode_of_every_socket_of_a_new_tv() {
    let mut settings = Settings::read("");
    for (height, rate, name) in [
        (1080, 60, "Standard"),
        (1080, 24, "Calibrated"),
        (1080, 120, "Game"),
        (1200, 60, "Computer"),
    ] {
        let modes = modes_for(&mut settings, height, rate);
        assert_eq!(modes, [name; 5].map(|name| (name.into(), true)));
    }
    assert!(!settings.is_changed(&AUTOMATIC_MODE, hdmi(1)));
    assert_eq!(settings.text(), "", "nobody has chosen anything");
}

#[test]
fn a_mode_that_somebody_chose_before_lumo_could_stays() {
    // On HDMI-1 somebody only changed a value.
    let file = "hdmi1.Standard.backlight = 44\nhdmi2.picture_mode = Vivid\n\
                hdmi3.picture_mode = Standard\nhdmi4.picture_mode = mode1\n\
                hdmi5.picture_mode = Computer\nmode1.from = Calibrated Dark\n\
                mode1.name = Night\n";
    let mut settings = Settings::read(file);
    for (height, rate, first) in [
        (1080, 60, "Standard*"),
        (1080, 24, "Calibrated"),
        (1080, 120, "Game"),
    ] {
        let modes = modes_for(&mut settings, height, rate);
        let [one, others @ ..] = modes.each_ref().map(|(name, on)| (name.as_str(), *on));
        assert_eq!(one, (first, true));
        let chosen = ["Vivid", "Standard", "Night", "Computer"];
        assert_eq!(others, chosen.map(|name| (name, false)), "{height} {rate}");
    }
    assert_eq!(settings.text(), file);
}

#[test]
fn lumo_chooses_a_mode_until_a_person_does() {
    let mut settings = Settings::default();
    // A change counts for the mode of that moment, and is back with the next film.
    arrives(&mut settings, 1080, 24);
    settings.set(&BACKLIGHT, hdmi(1), 44);
    arrives(&mut settings, 1080, 60);
    assert_eq!(settings.value(&BACKLIGHT, hdmi(1)), 70);
    arrives(&mut settings, 1080, 24);
    assert_eq!(settings.value(&BACKLIGHT, hdmi(1)), 44);
    assert_eq!(settings.mode_title(hdmi(1)), "Calibrated*");
    // Whoever turns it off keeps what is on the screen, and whoever chooses turns it off.
    settings.set(&AUTOMATIC_MODE, hdmi(1), 0);
    assert!(settings.is_changed(&AUTOMATIC_MODE, hdmi(1)));
    assert_eq!(settings.chosen_for(hdmi(1)), None);
    arrives(&mut settings, 1080, 60);
    assert_eq!(settings.mode_title(hdmi(1)), "Calibrated*");
    settings.set(&AUTOMATIC_MODE, hdmi(1), 1);
    assert_eq!(settings.mode_title(hdmi(1)), "Standard");
    assert!(settings.text().contains("hdmi1.picture_mode = Automatic\n"));
    choose(&mut settings, hdmi(1), "Standard");
    arrives(&mut settings, 1080, 120);
    assert_eq!(settings.mode_title(hdmi(1)), "Standard");
    assert_eq!(settings.value(&AUTOMATIC_MODE, hdmi(1)), 0);
    assert_eq!(settings.mode_title(hdmi(2)), "Game", "each input by itself");
}

#[test]
fn a_mode_that_lumo_chooses_follows_the_light_of_the_room() {
    let mut settings = Settings::default();
    let level = |settings: &Settings| settings.look(hdmi(1)).auto_brightness;
    for (height, rate, own) in [(1080, 24, Level::Off), (1080, 120, Level::Off)] {
        arrives(&mut settings, height, rate);
        assert_eq!(level(&settings), Level::Medium);
        settings.set(&AUTOMATIC_MODE, hdmi(1), 0);
        assert_eq!(level(&settings), own);
        settings.set(&AUTOMATIC_MODE, hdmi(1), 1);
    }
    // This one has little light by itself.
    arrives(&mut settings, 1200, 60);
    assert_eq!(settings.look(hdmi(1)), Look::COMPUTER);
}

#[test]
fn the_looks_have_a_mode_for_every_picture_that_can_come() {
    let mut settings = Settings::default();
    let film = Signal {
        width: 3840,
        height: 2160,
        interlaced: false,
        rate: 24,
        hdr: None,
    };
    let bright = Signal {
        hdr: Some(crate::signal::Hdr::Hdr10),
        ..film
    };
    let mode = |settings: &Settings, signal| settings.looks(hdmi(1)).of(signal, 100).mode;
    assert_eq!(mode(&settings, film), Mode::Calibrated);
    assert_eq!(mode(&settings, Signal { rate: 120, ..film }), Mode::Game);
    let look = settings.looks(hdmi(1)).of(bright, 100);
    assert_eq!(look, Mode::Calibrated.hdr_look());
    // They do not depend on the picture before it.
    let before = settings.looks(hdmi(1));
    arrives(&mut settings, 1080, 120);
    assert_eq!(settings.looks(hdmi(1)), before);
    choose(&mut settings, hdmi(1), "Vivid");
    assert_eq!(settings.looks(hdmi(1)), Mode::Vivid.looks());
    assert_eq!(mode(&settings, film), Mode::Vivid);
}

#[test]
fn a_saved_mode_takes_the_values_for_both_kinds_of_pictures() {
    for hdr in [false, true] {
        let mut settings = Settings::default();
        settings.set(&BACKLIGHT, hdmi(1), 20);
        settings.for_hdr(true);
        settings.set(&BACKLIGHT, hdmi(1), 80);
        settings.for_hdr(hdr);
        settings.save_mode(hdmi(1), "Night").unwrap();
        assert_eq!(settings.are_for_hdr(), hdr);
        choose(&mut settings, hdmi(3), "Night");
        assert_eq!(lights(&settings, hdmi(3)), [20, 80]);
        settings.delete_mode(hdmi(3));
        assert!(!settings.text().contains("mode1."), "{}", settings.text());
    }
}

#[test]
fn a_saved_mode_is_the_same_for_every_input() {
    let mut settings = Settings::default();
    choose(&mut settings, hdmi(1), "Calibrated Dark");
    settings.set(&BACKLIGHT, hdmi(1), 20);
    assert_eq!(settings.save_mode(hdmi(1), " Late = Night "), Ok(()));
    assert_eq!(settings.mode_title(hdmi(1)), "Late = Night");
    let modes = settings.choices(&PICTURE_MODE, hdmi(1));
    assert_eq!(modes[2], "Calibrated Dark*", "the old mode stays changed");
    choose(&mut settings, hdmi(5), "Late = Night");
    settings.set(&GAMMA, hdmi(5), 0);
    let look = settings.look(hdmi(1));
    assert_eq!((look.backlight, look.mode), (20, Mode::CalibratedDark));
    assert_eq!(settings.look(hdmi(5)), look);
    assert_eq!(Settings::read(&settings.text()), settings);
    // It is never a changed one, so a reset has nothing to do.
    settings.reset_mode(hdmi(1));
    assert!(!settings.is_changed_mode(hdmi(1)));
    assert_eq!(settings.look(hdmi(1)), look);
}

#[test]
fn a_deleted_mode_gives_way_to_the_one_it_came_from() {
    let mut settings = Settings::default();
    choose(&mut settings, hdmi(4), "Computer");
    settings.save_mode(hdmi(4), "Work").unwrap();
    choose(&mut settings, hdmi(2), "Work");
    choose(&mut settings, hdmi(3), "Vivid");
    settings.save_mode(hdmi(3), "Party").unwrap();
    settings.delete_mode(hdmi(2));
    let titles = [2, 3, 4].map(|number| settings.mode_title(hdmi(number)));
    assert_eq!(titles, ["Computer", "Party", "Computer"]);
    assert_eq!(settings.choices(&PICTURE_MODE, hdmi(1))[6..], ["Party"]);
    settings.delete_mode(hdmi(2));
    assert_eq!(
        settings.mode_title(hdmi(2)),
        "Computer",
        "a usual one stays"
    );
    // The next one gets the free number and nothing of the old values.
    settings.save_mode(hdmi(1), "New").unwrap();
    assert_eq!(settings.look(hdmi(1)), Look::STANDARD);
}

#[test]
fn a_mode_needs_a_name_of_its_own() {
    let mut settings = Settings::default();
    for (name, refused) in [
        ("", Refused::NoName),
        (" * ", Refused::NoName),
        ("vivid", Refused::Taken),
        ("Standard*", Refused::Taken),
    ] {
        assert_eq!(settings.save_mode(hdmi(1), name), Err(refused), "{name}");
    }
    for number in 0..20 {
        settings
            .save_mode(hdmi(1), &format!("Mode {number}"))
            .unwrap();
    }
    assert_eq!(settings.save_mode(hdmi(1), "MODE 3"), Err(Refused::Taken));
    assert_eq!(settings.save_mode(hdmi(1), "More"), Err(Refused::Full));
    let modes = settings.choices(&PICTURE_MODE, hdmi(1));
    assert_eq!(
        (modes.len(), &*modes[15], &*modes[25]),
        (26, "Mode 9", "Mode 19")
    );
}

#[test]
fn damaged_lines_give_the_usual_values_and_unknown_ones_stay() {
    let text = "volume = 300\ncurrent_input = HDMI-3\nnonsense\nhdmi1.picture_mode = Cinema\n\
                of a newer version = kept\nhdmi1.Standard.active_led_zones = maybe\n\
                hdmi2.Standard.backlight = -1\nhdmi3.picture_mode = mode7\nmode8.name = Odd\n\
                hdmi4.picture_mode = mode8\nmode9.from = Vivid\nauto_power_off_timer = Off\n";
    let mut settings = Settings::read(text);
    assert_eq!(settings.value(&VOLUME, hdmi(1)), 20);
    assert_eq!(settings.value(&CURRENT_INPUT, hdmi(1)), 2);
    assert_eq!(settings.time(&AUTO_POWER_OFF), None);
    for number in 1..=5 {
        let usual = Look {
            low_latency: number == 5,
            ..Look::STANDARD
        };
        assert_eq!(settings.look(hdmi(number)), usual);
    }
    assert_eq!(settings.mode_title(hdmi(3)), "Standard");
    assert_eq!(settings.mode_title(hdmi(4)), "Odd");
    settings.set(&VOLUME, hdmi(1), 300);
    assert_eq!(settings.value(&VOLUME, hdmi(1)), 100);
    assert!(settings.text().contains("of a newer version = kept\n"));
    assert_eq!(Settings::read(&settings.text()), settings);
}

#[test]
fn a_timer_means_what_it_says() {
    let mut settings = Settings::default();
    for (value, minutes) in [(0, None), (1, Some(30)), (5, Some(180))] {
        settings.set(&SLEEP_TIMER, hdmi(1), value);
        let time = minutes.map(|minutes: u64| Duration::from_secs(60 * minutes));
        assert_eq!(settings.time(&SLEEP_TIMER), time);
    }
}

#[test]
fn an_input_can_have_a_name_and_hide() {
    let mut settings = Settings::default();
    settings.name_input(hdmi(1), "  Play = Station\n5  ");
    assert_eq!(settings.input_name(hdmi(1)), Some("Play = Station5"));
    let settings_again = Settings::read(&settings.text());
    assert_eq!(settings_again, settings);
    settings.name_input(hdmi(1), &"ä".repeat(99));
    let letters = settings
        .input_name(hdmi(1))
        .map(|name| name.chars().count());
    assert_eq!(letters, Some(LONGEST_NAME));
    for nothing in [" ", "HDMI-1"] {
        settings.name_input(hdmi(1), nothing);
        assert_eq!(
            (settings.input_name(hdmi(1)), &*settings.text()),
            (None, "")
        );
    }
    settings.set(&HIDE_INPUT, hdmi(2), 1);
    assert_eq!(settings.text(), "hdmi2.hide_input = Hidden\n");
}

#[test]
fn the_words_are_those_of_the_interface() {
    let mut settings = Settings::default();
    for (setting, value, word) in [
        (&COLOR_TEMPERATURE, 0, "Normal"),
        (&COLOR_TEMPERATURE, 1, "Cool"),
        (&GAME_LOW_LATENCY, 1, "On"),
        (&PICTURE_MODE, 2, "Calibrated Dark"),
        (&TINT, -32, "-32"),
        (&SLEEP_TIMER, 1, "30 minutes"),
    ] {
        assert_eq!(settings.word(setting, hdmi(1), value), word);
    }
    // White has another order in the converter than here.
    for (value, white) in [
        (0, ColorTemperature::Normal),
        (1, ColorTemperature::Cool),
        (2, ColorTemperature::Computer),
    ] {
        settings.set(&COLOR_TEMPERATURE, hdmi(1), value);
        assert_eq!(settings.look(hdmi(1)).color_temperature, white);
    }
}

#[test]
fn every_setting_holds_each_of_its_values() {
    let mut names = Vec::new();
    for setting in all() {
        names.push(setting.name());
        assert!(!setting.title.is_empty() && setting.title.len() <= 24);
        assert!(setting.help.is_empty() || setting.help.ends_with('.'));
        let (lowest, highest) = Settings::default().limits(setting);
        for value in lowest..=highest {
            let mut settings = Settings::default();
            settings.set(setting, hdmi(4), value);
            let mut settings = Settings::read(&settings.text());
            assert_eq!(settings.value(setting, hdmi(4)), value, "{setting:?}");
            let look = settings.look(hdmi(4));
            if let Usual::Look(get, _) = setting.usual {
                assert_eq!(get(&look), value, "{setting:?}");
            }
            if let Usual::Tone(get, _) = setting.usual {
                assert_eq!(get(&settings.tone()), value, "{setting:?}");
            }
            settings.reset_mode(hdmi(4));
            let mode = setting.scope == Scope::Mode;
            assert!(!mode || settings.text().is_empty(), "{setting:?}");
        }
    }
    let count = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), count, "two settings with the same name");
}

/// Put a number into a tuner, at the place that the network interface has for it.
fn tune(tuner: &mut Tuner, path: &str, value: i8) {
    let mut parts = path.rsplit('/');
    let color = parts.next().unwrap();
    let known = ["red", "green", "blue", "cyan", "magenta", "yellow"];
    let color = known.iter().position(|known| *known == color).unwrap();
    match parts.next().unwrap() {
        "header" => tuner.shown[color] = value != 0,
        "gain" => tuner.gain[color] = value,
        "offset" => tuner.offset[color] = value,
        "hue" => tuner.hue[color] = value,
        "saturation" => tuner.saturation[color] = value,
        "brightness" => tuner.brightness[color] = value,
        row => {
            let percent: u8 = row.strip_suffix("_ire").unwrap().parse().unwrap();
            let point = tuner::POINTS.iter().position(|known| *known == percent);
            tuner.points[point.unwrap()][color] = value;
        }
    }
}

#[test]
fn every_tuned_color_goes_to_its_own_place() {
    let mut count = 0;
    for setting in calibration::all() {
        let value = if matches!(setting.kind, Kind::Switch) {
            0
        } else {
            7
        };
        let mut settings = Settings::default();
        settings.set(setting, hdmi(1), value.into());
        let mut expected = Tuner::NEUTRAL;
        tune(&mut expected, setting.path, value);
        assert_ne!(expected, Tuner::NEUTRAL);
        assert_eq!(settings.look(hdmi(1)).tuner, expected, "{setting:?}");
        count += 1;
    }
    assert_eq!(count, 60);
}

#[test]
fn a_reset_of_the_colors_leaves_the_rest_alone() {
    let mut settings = Settings::default();
    settings.set(&BACKLIGHT, hdmi(1), 10);
    settings.set(&calibration::COLORS[5][1], hdmi(1), 9);
    choose(&mut settings, hdmi(1), "Vivid");
    assert!(!settings.is_tuned(hdmi(1)));
    settings.set(&calibration::WHITE[0][0], hdmi(1), 5);
    settings.set(&calibration::POINTS[10][2], hdmi(1), -5);
    assert!(settings.is_tuned(hdmi(1)) && !settings.is_tuned(hdmi(2)));
    settings.save_mode(hdmi(1), "Mine").unwrap();
    settings.reset_tuner(hdmi(1));
    assert!(!settings.is_tuned(hdmi(1)));
    assert_eq!(settings.look(hdmi(1)), Look::VIVID);
    let text = "hdmi1.Standard.backlight = 10\n\
                hdmi1.Standard.color_tuner/color_tuner_table/saturation/yellow = 9\n\
                hdmi1.Vivid.color_tuner/11_point_balance/100_ire/blue = -5\n\
                hdmi1.Vivid.color_tuner/color_tuner_table/gain/red = 5\n\
                hdmi1.picture_mode = mode1\nmode1.from = Vivid\nmode1.name = Mine\n";
    assert_eq!(settings.text(), text);
}

#[test]
fn a_sound_bar_needs_both_settings() {
    let mut settings = Settings::default();
    assert_eq!(settings.sound_bar(), (Talk::Everybody, true));
    for (value, talk) in [(0, Talk::Nobody), (1, Talk::SoundBar), (2, Talk::Everybody)] {
        settings.set(&CEC, hdmi(1), value);
        assert_eq!(settings.sound_bar(), (talk, true));
    }
    // Auto, On and Off.
    for (value, wanted) in [(0, true), (1, false), (2, true)] {
        settings.set(&SPEAKERS, hdmi(1), value);
        assert_eq!(settings.sound_bar(), (Talk::Everybody, wanted));
    }
}

#[test]
fn a_changed_band_goes_into_a_mode_of_its_own() {
    let mut settings = Settings::default();
    let mode = |settings: &Settings| {
        settings.word(&AUDIO_MODE, hdmi(1), settings.value(&AUDIO_MODE, hdmi(1)))
    };
    assert_eq!(settings.tone(), Tone::STANDARD);
    settings.set(&AUDIO_MODE, hdmi(1), 1);
    assert_eq!(settings.tone().bands, [8, 3, 0, -1, 2]);
    // The same value again is no change.
    settings.set(&BAND_3K_HZ, hdmi(1), -1);
    assert_eq!(mode(&settings), "Dynamic");
    settings.set(&BAND_3K_HZ, hdmi(1), -3);
    assert_eq!(mode(&settings), "Custom");
    assert_eq!(settings.tone().bands, [8, 3, 0, -3, 2]);
    settings.set(&BAND_100_HZ, hdmi(1), 0);
    let text = "Custom.10k_hz = 2\nCustom.300_hz = 3\nCustom.3k_hz = -3\naudio_mode = Custom\n";
    assert_eq!(settings.text(), text);
    settings.set(&AUDIO_MODE, hdmi(1), 4);
    assert_eq!(settings.tone().bands, [0, 0, 0, 5, 10]);
    settings.set(&AUDIO_MODE, hdmi(1), 5);
    assert_eq!(settings.tone().bands, [0, 3, 0, -3, 2]);
    settings.set(&AUDIO_MODE, hdmi(1), 0);
    settings.set(&BAND_100_HZ, hdmi(1), 12);
    assert_eq!(settings.tone().bands, [12, 0, 0, 0, 0]);
}

/// The title and the kind of every entry of the interface, by its path. The start of the
/// file says what its lines mean.
fn interface() -> BTreeMap<String, (&'static str, String)> {
    let text = include_str!("../../../home/src/settings/m60-d1.txt");
    let mut lists = BTreeMap::new();
    let mut entries = BTreeMap::new();
    let mut path = Vec::new();
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        if let Some((name, words)) = line.strip_prefix("list ").and_then(|l| l.split_once(" = ")) {
            lists.insert(name, words.split(" | ").next().unwrap());
        } else if let Some((name, rest)) = line.trim_start().split_once(" \"") {
            let (title, kind) = rest.split_once("\" ").unwrap();
            path.truncate((line.len() - line.trim_start().len()) / 2);
            path.push(name);
            let kind = match kind.strip_prefix("list ") {
                Some(kind) => lists[kind.split(' ').next().unwrap()].into(),
                None => kind.into(),
            };
            let title = title.split(" | ").next().unwrap();
            entries.insert(path.join("/"), (title, kind));
        }
    }
    entries
}

#[test]
fn every_setting_is_one_of_the_interface_with_its_words_and_limits() {
    let interface = interface();
    assert!(interface.len() > 250);
    let settings = Settings::default();
    let own = |setting: &&Setting| {
        ["lumo/", "cast/"]
            .iter()
            .any(|own| setting.path.starts_with(own))
    };
    assert_eq!(
        all().filter(own).map(|s| s.path).collect::<Vec<_>>(),
        [
            "lumo/network",
            "lumo/phone_control",
            "lumo/hub",
            "lumo/player",
            "lumo/bluetooth",
            "lumo/control_without_wifi",
            "lumo/*/automatic_mode",
            "cast/google_terms",
            "cast/show_casts",
            "cast/wake_for_casts",
            "cast/google_reports",
            "cast/remember_app_data",
            "lumo/desktop_internet",
            "lumo/desktop_home_network"
        ]
    );
    assert!(!interface.keys().any(|path| path.starts_with("lumo")));
    for setting in all().filter(|setting| !own(setting)) {
        for input in Input::ALL {
            let path = setting.path.replace('*', &folder(input));
            // Not every input has every setting there either. Full color is only there for HDMI-1
            // and HDMI-5, and in the menu for all sockets.
            let is_more = *setting == FULL_COLOR && (2..=4).contains(&input.number());
            assert_eq!(
                interface.contains_key(&path),
                setting.is_for(input) && !is_more,
                "{path}"
            );
            let Some((title, kind)) = interface.get(&path) else {
                continue;
            };
            // The interface has product names of its maker here. Lumo says what they do.
            let title = match path.as_str() {
                "picture/more_picture/active_led_zones" => "Local Dimming",
                "picture/more_picture/clear_action" => "Motion Clarity",
                _ => *title,
            };
            if path.contains("color_tuner/") {
                // The interface has them in tables and only names the color.
                assert!(setting.title.starts_with(title), "{path}");
            } else {
                // The interface writes KHz.
                let title = title.replace("KHz", "kHz");
                assert_eq!(setting.title, title, "{path}");
            }
            let words = settings.choices(setting, input).join("/");
            let (lowest, highest) = settings.limits(setting);
            let range = format!("{lowest}..{highest}");
            let kind: Vec<_> = kind.split(' ').collect();
            match kind[..] {
                // The interface shows the last one as soon as somebody has changed a band.
                ["open", ..] if *setting == AUDIO_MODE => {
                    assert_eq!(words, "Flat/Dynamic/Center/Bass Boost/Bright/Custom")
                }
                // Only the TV itself knows these words.
                ["open", ..] => {
                    assert!(words.starts_with("Standard/") || words.starts_with("Normal/"))
                }
                ["T_STRING_V1", ..] => assert_eq!(*setting, CURRENT_INPUT),
                // The interface has a word for each whole hour. That is wrong for half of the
                // year in many places, so Lumo has words of its own.
                _ if *setting == TIME_ZONE => assert!(words.starts_with("Not Set/")),
                ["scale", limits, ..] => assert_eq!(limits, range, "{path}"),
                [limits, ..] if words.is_empty() => assert_eq!(limits, range, "{path}"),
                _ => assert_eq!(
                    kind.join(" ").trim_end_matches(" disabled"),
                    words,
                    "{path}"
                ),
            }
        }
    }
}
