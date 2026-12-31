// SPDX-License-Identifier: GPL-2.0-or-later
//! The menu's pages about web apps have room for their words in every language.
use super::pages::Walk;
use super::*;
use crate::keys::Key;
use crate::language::{Language, check, speak, tell};
use crate::settings::Settings;
use crate::tv::package_tests::{about, package};
use crate::tv::{PackageEnd, Tv as RealTv};

/// Choose the row with this title.
fn open(tv: &mut RealTv, title: &str, now: Instant) {
    for _ in 0..40 {
        let page = tv.menu().unwrap().page(tv);
        let is_it = page.row().is_some_and(|row| row.title == tell(title));
        tv.press(if is_it { Key::Ok } else { Key::Down }, now);
        tv.release();
        if is_it {
            return;
        }
    }
    panic!("no row {title}");
}

#[test]
fn an_offer_and_an_installed_app_fit() {
    let now = Instant::now();
    let site = r#""online":true,"remember":"https://photos.example.org","experimental":true,"#;
    let offers = [
        ("litefin", site),
        ("weather", r#""online":true,"#),
        ("weather", ""),
        ("weather", "nonsense"),
    ];
    for language in Language::ALL {
        speak(language, || {
            for (id, more) in offers {
                let mut tv = RealTv::new(Settings::default(), now);
                tv.packages_found(Some(vec![package("weather", "10.11.12")]));
                tv.press(Key::Menu, now);
                tv.release();
                for title in ["System", "Apps"] {
                    open(&mut tv, title, now);
                }
                let mut walk = Walk::default();
                walk.go(&mut tv, now);
                assert_eq!(
                    walk.end().len(),
                    4,
                    "Apps, Web Apps, the app and the question"
                );

                for title in ["Web Apps", "Install From USB"] {
                    open(&mut tv, title, now);
                }
                let mut walk = Walk::default();
                walk.go(&mut tv, now);
                let (ticket, _) = tv.package_job().unwrap();
                let offer = format!("digest\n{}", about(id, "10.11.13", more));
                tv.package_done(ticket, &PackageEnd::Good(offer), now);
                walk.seen.clear();
                walk.go(&mut tv, now);
                walk.end();
            }
        });
        assert_eq!(check::missing(), Vec::<String>::new());
    }
}
