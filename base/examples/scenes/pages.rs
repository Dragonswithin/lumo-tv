// SPDX-License-Identifier: GPL-2.0-or-later
//! Pages of a menu for the examples, with rows of every kind. They only look like
//! settings: nothing here changes anything.
use lumo_base::view::{Page, Row, Value};

type Rows = Vec<(&'static str, Value, &'static str)>;

fn level(value: i16, lowest: i16, highest: i16) -> Value {
    Value::Level {
        value,
        lowest,
        highest,
    }
}

fn choice(name: &str, place: usize, count: usize) -> Value {
    let name = name.into();
    Value::Choice { name, place, count }
}

fn page(name: &str) -> Value {
    Value::Page(name.into())
}

fn settings() -> Rows {
    vec![
        (
            "Picture",
            page("Calibrated"),
            "Brightness, colors and movement, for each input.",
        ),
        (
            "Sound",
            page("TV speakers"),
            "Where the sound comes out, and how it sounds.",
        ),
        (
            "Inputs",
            page(""),
            "Names for your devices, and what the TV tells them.",
        ),
        (
            "Network",
            page("Not connected"),
            "Wi-Fi or a cable. The TV also works without.",
        ),
        (
            "Sleep timer",
            choice("Off", 0, 6),
            "The TV turns itself off after this time.",
        ),
        ("System", page(""), "Updates, language and what this TV is."),
    ]
}

fn picture() -> Rows {
    let latency = "This does nothing now, because Low latency is on. It needs time that a game does not have.";
    vec![
        (
            "Picture mode",
            page("Calibrated"),
            "A set of values for all rows below. Calibrated shows films as they were made.",
        ),
        (
            "Backlight",
            level(70, 0, 100),
            "How bright the lamps behind the picture are. A bright room needs more light.",
        ),
        (
            "Brightness",
            level(50, 0, 100),
            "How bright the dark parts are. Too much of it turns black into gray.",
        ),
        (
            "Contrast",
            level(50, 0, 100),
            "How bright the bright parts are.",
        ),
        (
            "Color",
            level(63, 0, 100),
            "How strong the colors are. At 0 the picture is black and white.",
        ),
        (
            "Tint",
            level(-6, -32, 32),
            "Moves the colors toward red or green. Skin looks natural close to 0.",
        ),
        (
            "Sharpness",
            level(25, 0, 100),
            "Makes edges stand out. Too much of it draws lines that are not in the picture.",
        ),
        (
            "White",
            choice("Cool", 0, 3),
            "Whether white is a little blue or a little warm.",
        ),
        (
            "Room light",
            choice("Low", 1, 4),
            "How much a dark room lowers the backlight.",
        ),
        (
            "Local dimming",
            Value::Switch(true),
            "Lamps behind dark parts of the picture get darker one by one.",
        ),
        (
            "Smooth film",
            level(0, 0, 10),
            "Adds pictures in between, so that films move more smoothly.",
        ),
        ("Sharp motion", level(5, 0, 10), latency),
        (
            "Motion clarity",
            Value::Switch(false),
            "Dark pauses between the pictures make fast movement sharper.",
        ),
        (
            "Noise reduction",
            choice("Medium", 2, 4),
            "Removes grain. It also removes some fine detail.",
        ),
        (
            "Low latency",
            Value::Switch(true),
            "The picture follows a game controller sooner.",
        ),
        (
            "Measured",
            Value::Fact("1920 x 1080, 60 Hz".into()),
            "What the device sends right now.",
        ),
        (
            "Reset picture",
            Value::Action,
            "Brings back the values of this picture mode for HDMI-1.",
        ),
    ]
}

fn modes() -> Rows {
    let names = [
        ("Standard", "For daylight. Bright, with cool white."),
        ("Calibrated", "Shows films as they were made."),
        (
            "Calibrated dark",
            "The same for a dark room, with less light.",
        ),
        ("Vivid", "Strong colors and smooth movement."),
        ("Game", "Follows the controller as fast as it can."),
        (
            "Computer",
            "Keeps the color of every single pixel, for sharp text.",
        ),
    ];
    let row = |(name, help)| {
        (
            name,
            Value::Pick {
                chosen: name == "Calibrated",
                note: String::new(),
            },
            help,
        )
    };
    names.into_iter().map(row).collect()
}

fn networks() -> Rows {
    const NAMES: [&str; 30] = [
        "Weidenweg 7",
        "Weidenweg 7 (5 GHz)",
        "FRITZ!Box 7590 AX",
        "Café Größenwahn",
        "Vodafone-A1B2",
        "Muster GmbH Gäste",
        "iPhone",
        "o2-WLAN64",
        "TP-Link_4F20",
        "Magenta-3KD9",
        "The LAN Before Time",
        "NETGEAR72",
        "Praxis Dr. Å. Öström",
        "HUAWEI-B535",
        "Linksys00042",
        "WLAN-552013",
        "Familie Müller",
        "DIRECT-4c-HP Drucker",
        "Pretty Fly for a Wi-Fi",
        "eduroam",
        "Freifunk",
        "EasyBox-101",
        "Hotel zur Post",
        "Unitymedia_B4",
        "Werkstatt",
        "Garten",
        "Kabel-Gast",
        "devolo-88f",
        "KD-WLAN-Hotspot+",
        "Ein sehr langer Name mit 32 Z",
    ];
    let row = |name| {
        (
            name,
            Value::Pick {
                chosen: name == "FRITZ!Box 7590 AX",
                note: String::new(),
            },
            "Strong signal. This network has a password.",
        )
    };
    NAMES.into_iter().map(row).collect()
}

/// Words as long as they get in other languages.
fn german() -> Rows {
    let long = "Verringert die Hintergrundbeleuchtung in dunklen Räumen. Ein sehr heller Raum braucht mehr Licht, damit dunkle Bildbereiche noch gut erkennbar bleiben und nicht zulaufen.";
    vec![
        ("Bildmodus", page("Kalibriert dunkel"), long),
        ("Hintergrundbeleuchtung", level(70, 0, 100), long),
        (
            "Automatische Helligkeitsanpassung",
            choice("Niedrig", 1, 4),
            long,
        ),
        ("Rauschunterdrückung", choice("Automatisch", 2, 4), long),
        ("Bewegungsglättung für Filme", level(-4, -10, 10), long),
        ("Geringe Eingabeverzögerung", Value::Switch(true), long),
        (
            "Netzwerkverbindung",
            page("Nicht verbunden mit Weidenweg 7"),
            long,
        ),
        ("Bildeinstellungen zurücksetzen", Value::Action, long),
        (
            "Gemessenes Bildformat",
            Value::Fact("3840 x 2160, 60 Hz".into()),
            long,
        ),
    ]
}

/// The page with this name and focus, `None` for its title. `alone` leaves only the row
/// with the focus, and `value` gives it another value: a level, the place of a choice, or 0
/// and 1 for off and on.
pub fn find(name: &str, focus: Option<usize>, alone: bool, value: Option<i16>) -> Option<Page> {
    let (depth, title, about, rows) = match name {
        "settings" => (0, "Settings", "", settings()),
        "picture" => (1, "Picture", "HDMI-1 · PlayStation 5", picture()),
        "modes" => (2, "Picture mode", "HDMI-1 · PlayStation 5", modes()),
        "networks" => (2, "Wi-Fi", "30 networks", networks()),
        "german" => (
            1,
            "Bildeinstellungen für diesen Eingang",
            "HDMI-1 · PlayStation 5 im Wohnzimmer oben",
            german(),
        ),
        "empty" => (2, "Wi-Fi", "Looking for networks", vec![]),
        _ => return None,
    };
    let help = match focus {
        Some(row) => rows.get(row).map_or("", |row| row.2),
        None if depth > 0 => "Back to the page before.",
        None => "Closes the menu.",
    };
    let help = help.into();
    let mut rows: Vec<_> = rows
        .into_iter()
        .map(|(title, value, _)| Row {
            title: title.into(),
            value,
            works: title != "Sharp motion",
        })
        .collect();
    let row = focus.and_then(|row| rows.get_mut(row));
    if let (Some(new), Some(row)) = (value, row) {
        match &mut row.value {
            Value::Level { value, .. } => *value = new,
            Value::Choice { place, name, .. } => {
                *place = new as usize;
                *name = ["Off", "Low", "Medium", "High"][new as usize % 4].into();
            }
            Value::Switch(on) => *on = new != 0,
            _ => {}
        }
    }
    Some(Page {
        depth,
        title: title.into(),
        about: about.into(),
        clock: "7:25 AM".into(),
        rows,
        focus,
        help,
        alone,
    })
}
