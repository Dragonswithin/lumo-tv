// SPDX-License-Identifier: GPL-2.0-or-later
//! From the open file of a drive to an installed app, with a throwaway key.
use super::*;
use crate::tests::Trial;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

const HOME: &str = "https://home.example.test";

fn owner(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}

fn key(owner: &Ed25519KeyPair) -> [u8; clean::KEY] {
    owner.public_key().as_ref().try_into().unwrap()
}

fn sign(owner: &Ed25519KeyPair, text: &str, body: &[u8]) -> Vec<u8> {
    let mut field = text.as_bytes().to_vec();
    field.resize(usb::TEXT, 0);
    let signature = owner.sign(&[&KIND[..], &field].concat());
    [&KIND[..], signature.as_ref(), &field, body].concat()
}

fn text(body: &[u8]) -> String {
    format!("bytes {}\nsha256 {}\n", body.len(), hash(body))
}

/// An app with one page, and more fields in its description.
fn app(id: &str, page: &str, more: &[(&str, Value)]) -> Vec<u8> {
    let entry = json!([["index.html", page.len(), false, hash(page.as_bytes())]]);
    let mut about = json!({"format": 1, "id": id, "title": "Test", "files": entry});
    for (name, value) in more {
        about[name] = value.clone();
    }
    format!("{about}\n{page}").into_bytes()
}

fn put(store: &Store<'_>, body: &[u8]) -> Outcome {
    store.put(body, &hash(body)).unwrap()
}

fn page(trial: &Trial, folder: &str) -> String {
    let app = trial.dir.join(APPS).join(folder);
    fs::read_to_string(app.join("assets/index.html")).unwrap()
}

fn names(trial: &Trial) -> Vec<String> {
    let entries = fs::read_dir(trial.dir.join(APPS)).unwrap();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn with_engine(test: impl FnOnce(&Trial, &Store<'_>)) {
    let trial = Trial::new();
    let store = trial.store();
    store.install(trial.body.as_slice()).unwrap();
    test(&trial, &store);
}

#[test]
fn only_a_whole_app_of_the_owner_is_read() {
    let (owner, body) = (owner(1), app("test", "one", &[]));
    let good = sign(&owner, &text(&body), &body);
    let reads = |file: &[u8]| read(file, &key(&owner));
    assert_eq!(reads(&good).unwrap(), body);
    assert_eq!(reads(&[&good[..], b"rest"].concat()).unwrap(), body);
    assert_eq!(
        read(&good[..], &key(&super::tests::owner(2))),
        Err(Outcome::NotOwners)
    );
    for length in [0, 255, 256, good.len() - 1] {
        assert_eq!(reads(&good[..length]), Err(Outcome::NotOwners));
    }
    let mut damaged = good.clone();
    *damaged.last_mut().unwrap() ^= 1;
    assert_eq!(reads(&damaged), Err(Outcome::NotOwners));
    for text in ["", "bytes 4\n", &text(&body).to_uppercase()] {
        assert_eq!(reads(&sign(&owner, text, &body)), Err(Outcome::NotOwners));
    }
    // The owner has signed these, and this version can't take them.
    let later = app("test", "one", &[("from_later", json!(true))]);
    let large = format!("bytes {}\nsha256 {}\n", 14 << 20, hash(&body));
    let site = json!("https://tv.example.test/live");
    let service = |more: &[(&str, serde_json::Value)]| {
        let body = app("test", "one", &[&[("opens", site.clone())], more].concat());
        sign(&owner, &text(&body), &body)
    };
    let online = ("online", json!(true));
    assert!(reads(&service(std::slice::from_ref(&online))).is_ok());
    for file in [
        service(&[]),
        service(&[online.clone(), ("remember", json!(HOME))]),
        service(&[online, ("opens", json!("http://tv.example.test/live"))]),
        sign(&owner, &text(&later), &later),
        sign(&owner, &large, &body),
    ] {
        assert_eq!(reads(&file), Err(Outcome::OtherVersion));
    }
}

#[test]
fn an_update_keeps_the_switch_and_the_sign_in_for_the_same_server() {
    with_engine(|trial, store| {
        let version = |number: &str, server: &str| {
            let more = [
                ("online", json!(true)),
                ("remember", json!(server)),
                ("publisher", json!("Somebody")),
                ("version", json!(number)),
            ];
            app("litefin", number, &more)
        };
        assert_eq!(put(store, &version("1.0", HOME)), Outcome::Installed);
        assert_eq!(put(store, &version("1.0", HOME)), Outcome::SameVersion);
        let login = trial.dir.join(APPS).join("litefin/login");
        fs::write(&login, "session").unwrap();
        fs::set_permissions(&login, fs::Permissions::from_mode(0o600)).unwrap();

        assert_eq!(put(store, &version("1.1", HOME)), Outcome::Installed);
        assert_eq!(page(trial, "litefin"), "1.1");
        assert_eq!(fs::read_to_string(&login).unwrap(), "session");
        let status = store.status().unwrap();
        assert_eq!(status["apps"][0]["version"], "1.1");
        assert_eq!(status["apps"][0]["publisher"], "Somebody");

        store.toggle(Some("litefin"), false).unwrap();
        let other = version("1.2", "https://other.example.test");
        assert_eq!(put(store, &other), Outcome::Installed);
        assert_eq!(names(trial), [".off-litefin"]);
        assert_eq!(page(trial, ".off-litefin"), "1.2");
        assert!(!web::apps(&trial.dir).unwrap()[0].saved_login);
        store.check().unwrap();
    });
}

#[test]
fn a_damaged_app_is_replaced_by_the_same_version() {
    with_engine(|trial, store| {
        let body = app("test", "one", &[]);
        put(store, &body);
        let file = trial.dir.join(APPS).join("test/assets/index.html");
        fs::write(file, "two").unwrap();
        assert_eq!(put(store, &body), Outcome::Installed);
        assert_eq!(page(trial, "test"), "one");
        store.check().unwrap();
    });
}

#[test]
fn a_power_cut_during_an_update_loses_no_app() {
    with_engine(|trial, store| {
        let (one, two) = (app("te-st", "one", &[]), app("te-st", "two", &[]));
        put(store, &one);
        let apps = trial.dir.join(APPS);
        let part = |kind| {
            let mark = format!(".web-update-te-st-{}-{}-{kind}", hash(&one), hash(&two));
            apps.join(mark)
        };
        // Between the two renames.
        fs::rename(apps.join("te-st"), part("old")).unwrap();
        fs::create_dir(part("new")).unwrap();
        settle(&apps).unwrap();
        assert_eq!(names(trial), ["te-st"]);
        assert_eq!(page(trial, "te-st"), "one");
        // After both.
        fs::create_dir(part("old")).unwrap();
        assert_eq!(put(store, &two), Outcome::Installed);
        assert_eq!(names(trial), ["te-st"]);
        assert_eq!(page(trial, "te-st"), "two");
    });
}

/// `pack.py` and `drive.sh` with a throwaway key, as the owner of a TV uses them.
#[test]
fn the_tv_takes_what_the_owners_tools_make() {
    with_engine(|trial, store| {
        let place = trial.dir.join("tools");
        let folder = |name: &str| {
            let folder = place.join(name);
            fs::create_dir_all(&folder).unwrap();
            folder
        };
        let (site, owner, drive) = (folder("site"), folder("owner"), folder("drive"));
        fs::write(site.join("index.html"), "from the tool").unwrap();
        let run = |command: &mut Command| {
            let done = command.output().unwrap();
            (done.status.success(), done.stdout)
        };
        let pem = owner.join("owner.pem");
        let mut openssl = Command::new("openssl");
        assert!(
            run(openssl
                .args(["genpkey", "-algorithm", "ed25519", "-out"])
                .arg(&pem))
            .0
        );
        let mut openssl = Command::new("openssl");
        openssl.args(["pkey", "-pubout", "-outform", "DER", "-in"]);
        let public = run(openssl.arg(&pem)).1;
        let key = public.last_chunk().unwrap();

        let tool = |name: &str| format!("{}/{name}", env!("CARGO_MANIFEST_DIR"));
        let make = |name: &str, about: &[&str]| {
            let package = place.join(name);
            let mut pack = Command::new("python3");
            pack.arg("-B").arg(tool("pack.py")).args(about).arg(&site);
            assert!(run(pack.args(["test", "Test"]).arg(&package)).0);
            let mut sign = Command::new("bash");
            sign.arg(tool("drive.sh")).args([&package, &drive]);
            run(sign.env("OWNER", &owner)).0
        };
        assert!(!make("nameless", &["--version", "1.0"]));
        let about = [
            "--publisher",
            "Somebody",
            "--version",
            "1.0",
            "--experimental",
            "--online",
            "--opens",
            "https://tv.example.test/live",
        ];
        assert!(make("whole", &about));
        assert_eq!(fs::read_dir(&drive).unwrap().count(), 1);
        let body = read(fs::File::open(drive.join(FILE)).unwrap(), key).unwrap();
        assert_eq!(put(store, &body), Outcome::Installed);
        assert_eq!(page(trial, "test"), "from the tool");
        let status = store.status().unwrap();
        assert_eq!(status["apps"][0]["experimental"], true);
        assert_eq!(status["apps"][0]["opens"], "https://tv.example.test/live");
    });
}
