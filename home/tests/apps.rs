// SPDX-License-Identifier: GPL-2.0-or-later
//! Checks which app a phone opens on a synthetic TV, and when Lumo refuses.
//! Every address here is invented. The TV's list of apps comes from `synthetic.rs`,
//! or from files that a test writes.
#[path = "../synthetic.rs"]
mod synthetic;

use lumo_home::apps::List;
use lumo_home::remote::{APP, LAUNCH};
use lumo_home::smartcast::answer;
use lumo_home::status::Refusal;
use lumo_home::tv::{Reading, Tv};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use synthetic::{INPUTS, Synthetic};

const TERMS: &str = "tv_settings/cast/tos_accepted";

/// A TV that shows its apps, and whose owner has accepted the terms.
fn tv() -> Synthetic {
    let mut tv = Synthetic::new();
    tv.select("cast");
    tv.set(TERMS, "TRUE".into());
    tv
}

fn app(kind: u64, name: &str, address: Option<&str>) -> Value {
    json!({"NAME_SPACE": kind, "APP_ID": name, "MESSAGE": address})
}

fn asked(tv: &mut impl Tv, method: &str, path: &str, body: &str) -> (u16, Value) {
    let reply = answer(tv, true, method, path, body.as_bytes()).expect("an answer");
    assert_eq!(reply.body["URI"], path);
    (reply.code, reply.body)
}

fn opened(tv: &mut impl Tv, app: &Value) -> String {
    let body = json!({"VALUE": app}).to_string();
    let (code, reply) = asked(tv, "PUT", LAUNCH, &body);
    assert_eq!(code, 200);
    reply["STATUS"]["RESULT"].as_str().unwrap().to_owned()
}

fn shown(tv: &mut impl Tv) -> Value {
    let (_, reply) = asked(tv, "GET", APP, "");
    assert_eq!(reply["STATUS"]["RESULT"], "SUCCESS", "{reply}");
    assert_eq!(reply["ITEM"]["TYPE"], "T_APP_V1");
    reply["ITEM"]["VALUE"].clone()
}

/// The TV gets the pause first, then the app.
fn started(app: Value) -> Vec<(String, String, Value)> {
    vec![
        ("system/acr/state".into(), "T_VALUE_V1".into(), 0.into()),
        ("app/launch".into(), "T_APP_V1".into(), app),
    ]
}

#[test]
fn the_selected_input_decides_what_is_on_the_screen() {
    let mut tv = tv();
    assert_eq!(shown(&mut tv), Value::Null);
    let film = app(4, "10", Some("https://films.example/tv?from=menu"));
    tv.set("app/current", film.clone());
    assert_eq!(shown(&mut tv), film);
    // VIZIO's free channels are apps too, but have an input of their own.
    tv.select("watchfree");
    assert_eq!(shown(&mut tv), film);
    // For a moment the TV goes on naming the app after a change to HDMI.
    tv.select("hdmi2");
    assert_eq!(shown(&mut tv), app(8, "hdmi2", None));
    tv.set("app/current", app(0, "", None));
    tv.select("usb");
    assert_eq!(shown(&mut tv), app(8, "usb", None));
    tv.select("cast");
    assert_eq!(shown(&mut tv), Value::Null);
    tv.values.insert("app/current".into(), Err(Refusal::BUSY));
    let refused = |tv: &mut Synthetic, result| {
        let (_, reply) = asked(tv, "GET", APP, "");
        assert_eq!(reply["STATUS"]["RESULT"], result);
        assert_eq!(reply.get("ITEM"), None);
    };
    refused(&mut tv, "BUSY");
    tv.select("no input");
    refused(&mut tv, "FAILURE");
}

#[test]
fn an_app_opens_with_the_address_that_the_tv_knows() {
    let films = "https://films.example/tv?from=menu";
    for (wanted, opens) in [
        (app(4, "10", None), app(4, "10", Some(films))),
        // The number of an older browser stands for the same app.
        (app(2, "10", None), app(4, "10", Some(films))),
        (app(2, "10", Some("")), app(4, "10", Some(films))),
        // A place within the app stays. An address on a server that it has left does not.
        (
            app(2, "10", Some("https://films.example/tv#/watch/7")),
            app(4, "10", Some("https://films.example/tv#/watch/7")),
        ),
        (
            app(2, "10", Some("https://old.example/tv")),
            app(4, "10", Some(films)),
        ),
        // The TV does not know this one, but the phone does.
        (
            app(2, "11", Some("http://series.example/tv")),
            app(4, "11", Some("http://series.example/tv")),
        ),
        // The words for the Cast receiver mean nothing to the page that replaced its app.
        (
            app(0, "ABCD1234", Some("{\"CAST_NAMESPACE\":\"x\"}")),
            app(4, "62", Some("https://news.example/")),
        ),
        (
            app(5, "1", None),
            app(5, "1", Some("https://videos.example/tv")),
        ),
        (app(3, "4", None), app(3, "4", None)),
    ] {
        let mut tv = tv();
        assert_eq!(opened(&mut tv, &wanted), "SUCCESS", "{wanted}");
        assert_eq!(tv.writes, started(opens), "{wanted}");
    }
}

#[test]
fn a_refused_app_leaves_the_tv_alone() {
    let long = format!("https://films.example/{}", "x".repeat(2048));
    for (wanted, result) in [
        (app(4, "12", None), "APP_NOT_FOUND"),
        (app(5, "9", None), "APP_NOT_FOUND"),
        (app(1, "3", None), "NOT_SUPPORTED"),
        (app(0, "E8C28D3C", None), "NOT_SUPPORTED"),
        (app(7, "1", None), "NOT_SUPPORTED"),
        (app(9, "1", None), "NOT_SUPPORTED"),
        // VIZIO's own page sends it what is being watched. Lumo has not asked the owner.
        (
            app(4, "3014", Some("http://127.0.0.1/tv")),
            "APP_NOT_AUTHORIZED",
        ),
        (
            app(2, "3014", Some("http://127.0.0.1/tv")),
            "APP_NOT_AUTHORIZED",
        ),
        (app(4, "", None), "INVALID_PARAMETER"),
        (
            app(3, "4", Some("https://films.example/")),
            "INVALID_PARAMETER",
        ),
        (
            app(4, "17", Some("file:///data/page.html")),
            "INVALID_PARAMETER",
        ),
        (app(4, "17", Some("https:///nowhere")), "INVALID_PARAMETER"),
        (
            app(4, "17", Some("https://films.example/a b")),
            "INVALID_PARAMETER",
        ),
        (
            app(4, "17", Some("https://films.example/`x`")),
            "INVALID_PARAMETER",
        ),
        (
            app(4, "17", Some("https://films.example/\n")),
            "INVALID_PARAMETER",
        ),
        (app(4, "17", Some(&long)), "INVALID_PARAMETER"),
        // The name of an app also reaches the TV.
        (app(3, "1;2", None), "INVALID_PARAMETER"),
        (
            app(4, "../17", Some("https://films.example/")),
            "INVALID_PARAMETER",
        ),
        (app(3, &"1".repeat(33), None), "INVALID_PARAMETER"),
        (json!({"NAME_SPACE": 4}), "INVALID_PARAMETER"),
        (json!({"APP_ID": "10"}), "INVALID_PARAMETER"),
        (
            json!({"NAME_SPACE": "4", "APP_ID": "10"}),
            "INVALID_PARAMETER",
        ),
        (json!({"NAME_SPACE": 4, "APP_ID": 10}), "INVALID_PARAMETER"),
        (Value::Null, "INVALID_PARAMETER"),
    ] {
        let mut tv = tv();
        assert_eq!(opened(&mut tv, &wanted), result, "{wanted}");
        assert_eq!(tv.writes, []);
    }
    let mut tv = tv();
    for body in ["{}", "[]", "null", "7"] {
        let (code, reply) = asked(&mut tv, "PUT", LAUNCH, body);
        assert_eq!(
            (code, &reply["STATUS"]["RESULT"]),
            (200, &"INVALID_PARAMETER".into())
        );
    }
    assert_eq!(asked(&mut tv, "PUT", LAUNCH, "nothing").0, 400);
    for (method, path, result) in [
        ("GET", LAUNCH, "NOT_SUPPORTED"),
        ("PUT", APP, "READ_ONLY_ERROR"),
        ("DELETE", APP, "NOT_SUPPORTED"),
    ] {
        let (_, reply) = asked(&mut tv, method, path, "{}");
        assert_eq!(reply["STATUS"]["RESULT"], result);
    }
    assert_eq!(tv.writes, []);
}

#[test]
fn nothing_opens_without_the_terms_or_during_an_update() {
    for (path, value, result) in [
        (TERMS, json!("FALSE"), "APP_NOT_AUTHORIZED"),
        (TERMS, json!(""), "APP_NOT_AUTHORIZED"),
        (TERMS, json!(1), "APP_NOT_AUTHORIZED"),
        ("uli/is_updating", json!(1), "BLOCKED"),
    ] {
        let mut tv = tv();
        tv.set(path, value);
        assert_eq!(opened(&mut tv, &app(4, "10", None)), result);
        assert_eq!(tv.writes, []);
    }
    let mut tv = tv();
    tv.values.remove(TERMS);
    assert_eq!(opened(&mut tv, &app(4, "10", None)), "URI_NOT_FOUND");
    assert_eq!(tv.writes, []);
}

#[test]
fn an_app_that_is_already_open_goes_on() {
    let films = Some("https://films.example/tv?from=menu");
    let page = |place| app(4, "17", Some(place));
    let (one, two) = ("https://one.example/", "https://two.example/");
    for (now, wanted, starts) in [
        (app(4, "10", films), app(4, "10", None), false),
        (app(4, "10", films), app(2, "10", None), false),
        (app(4, "10", films), app(4, "62", None), true),
        // Pages of the phone's own have the same number. Only the address tells them apart.
        (page(one), page(one), false),
        (page(one), page(two), true),
    ] {
        let mut tv = tv();
        tv.set("app/current", now.clone());
        assert_eq!(opened(&mut tv, &wanted), "SUCCESS");
        assert_eq!(!tv.writes.is_empty(), starts, "{now} {wanted}");
        // On another input the app is not on the screen, whatever the TV says.
        tv.writes.clear();
        tv.select("hdmi1");
        assert_eq!(opened(&mut tv, &wanted), "SUCCESS");
        assert_eq!(tv.writes.len(), 2);
        // Nor does a TV that cannot tell keep the app from opening.
        tv.values.insert("app/current".into(), Err(Refusal::BUSY));
        assert_eq!(opened(&mut tv, &wanted), "SUCCESS");
        assert_eq!(tv.writes.len(), 4);
    }
}

#[test]
fn an_input_is_an_app_of_its_own_kind() {
    let mut tv = tv();
    tv.set(TERMS, "FALSE".into());
    let mut rows = tv.values[INPUTS].clone().unwrap().value;
    rows[2]["VISIBLE"] = false.into();
    rows[3]["ENABLED"] = false.into();
    tv.set(INPUTS, rows);
    for (name, result) in [
        ("hdmi3", "BLOCKED"),
        ("hdmi4", "BLOCKED"),
        ("hdmi9", "APP_NOT_FOUND"),
        ("HDMI-2", "APP_NOT_FOUND"),
    ] {
        assert_eq!(opened(&mut tv, &app(8, name, None)), result);
    }
    assert_eq!(tv.writes, []);
    assert_eq!(opened(&mut tv, &app(8, "hdmi2", None)), "SUCCESS");
    let path = "system/input/current_input".to_owned();
    let change = (path, "T_STRING_V1".to_owned(), json!("hdmi2"));
    assert_eq!(tv.writes, [change]);
}

/// The synthetic TV with a list of apps in files.
struct Filed(Synthetic, PathBuf);

impl Tv for Filed {
    fn read(&mut self, path: &str) -> Result<Reading, Refusal> {
        self.0.read(path)
    }

    fn write(&mut self, path: &str, kind: &str, value: &Value) -> Result<(), Refusal> {
        self.0.write(path, kind, value)
    }

    fn press(&mut self, _: &Value) -> Result<(), Refusal> {
        unreachable!("no keys here")
    }

    fn apps(&mut self) -> List {
        List::read(&self.1)
    }
}

/// The TV downloads a newer list while it runs. A half-written one must not count.
#[test]
fn the_downloaded_list_comes_first_unless_it_is_damaged() {
    let folder = std::env::temp_dir().join(format!("lumo-apps-{}", std::process::id()));
    let places = ["data/tv/save", "system/misc"].map(|place| folder.join(place));
    for place in &places {
        fs::create_dir_all(place).unwrap();
    }
    let list =
        |address: &str| json!({"ChromiumHtmlAppUris": {"10": address}, "Version": 3}).to_string();
    let [new, old] = places.map(|place| place.join("sc-config.json"));
    let opens = || {
        let mut tv = Filed(tv(), folder.clone());
        opened(&mut tv, &app(4, "10", None));
        let start = tv.0.writes.pop();
        start.map(|(_, _, app)| app["MESSAGE"].clone())
    };
    assert_eq!(opens(), None);
    fs::write(&old, list("https://old.example/")).unwrap();
    assert_eq!(opens(), Some("https://old.example/".into()));
    fs::write(&new, list("https://new.example/")).unwrap();
    assert_eq!(opens(), Some("https://new.example/".into()));
    fs::write(&new, &list("https://new.example/")[..20]).unwrap();
    assert_eq!(opens(), Some("https://old.example/".into()));
    fs::remove_dir_all(&folder).unwrap();
}
