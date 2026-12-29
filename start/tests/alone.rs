// SPDX-License-Identifier: GPL-2.0-or-later
//! The releases of a TV that has nothing but Lumo, in the world of `support`: how they come, start,
//! stay and go. What happens if something ends one of these steps is in `cut`.
use lumo_start::{clean, releases};
use std::fs;
use std::process::Command;

mod support;

#[test]
fn a_tv_with_nothing_but_lumo_has_one_release() {
    let Some(tv) = support::inside("a_tv_with_nothing_but_lumo_has_one_release") else {
        return;
    };
    let system = &tv.system;
    let first = [b"\x7fELF", &clean::MARK[..], &[7; clean::KEY]].concat();

    // Nothing starts before there is a release.
    assert!(tv.start().is_err() && clean::put_first(system, &first).is_err());
    let one = tv.archive("1", "A");
    let two = tv.archive("2", "A");
    let other = tv.archive("2", "B");
    let a = releases::version_in(&one).unwrap();
    let b = releases::version_in(&two).unwrap();
    releases::replace(system, &one).unwrap();
    assert_eq!(tv.folder(), format!("current r-{a} "));
    clean::put_first(system, &first).unwrap();
    clean::take_first_back(system).unwrap();
    assert_eq!(fs::read(system.join(clean::FIRST)).unwrap(), b"first\n");
    clean::put_first(system, &first).unwrap();
    clean::put_first(system, &first).unwrap();
    assert_eq!(tv.start().unwrap(), "1");
    assert!(fs::write(system.join("x"), "").is_err());
    assert!(fs::write(system.join("original/x"), "").is_err());

    // Repacking the same software for somebody else's set is a valid
    // archive but cannot replace the running owner's access or radio.
    tv.below(|system| {
        assert!(releases::version_in(&other).is_ok());
        assert!(releases::offer(system, &other, &system.join(format!("lumo/r-{a}"))).is_err());
        assert!(!releases::has_next(system));
        Ok(())
    })
    .unwrap();
    assert_eq!(tv.start().unwrap(), "1");

    // A new one that nobody keeps runs once.
    tv.below(|system| releases::offer(system, &two, &system.join(format!("lumo/r-{a}"))))
        .unwrap();
    assert!(releases::has_next(system));
    assert_eq!(tv.start().unwrap(), "2");
    assert!(!releases::has_next(&system.join("original")));
    assert_eq!(tv.start().unwrap(), "1");

    // It leaves no trace once another one comes, or each try would take more of the partition.
    let other = tv.archive("4", "A");
    tv.below(|system| {
        let running = system.join(format!("lumo/r-{a}"));
        let release = releases::offer(system, &other, &running)?;
        assert!(!system.join(format!("lumo/r-{b}")).exists());
        assert!(running.exists() && releases::is_kept(system, &running));
        assert_eq!(releases::next(system), Some(release));
        Ok(())
    })
    .unwrap();
    assert_eq!(tv.start().unwrap(), "4");
    assert_eq!(tv.start().unwrap(), "1");

    // One that somebody keeps is the only one afterwards.
    tv.below(|system| releases::offer(system, &two, &system.join(format!("lumo/r-{a}"))))
        .unwrap();
    assert_eq!(tv.start().unwrap(), "2");
    let running = tv
        .below(|system| Ok(system.join(format!("lumo/r-{b}"))))
        .unwrap();
    releases::settle(system, &running).unwrap();
    assert_eq!(tv.folder(), format!("current first-before r-{b} "));

    // What is no whole release changes nothing.
    let good = tv.archive("3", "A");
    let mut unsafe_name = good.clone();
    let index = unsafe_name
        .windows(17)
        .position(|s| s == b"tree/etc/version\0")
        .unwrap()
        + 512;
    unsafe_name[index..index + 3].copy_from_slice(b"../");
    for bad in [&good[..2048], b"", &unsafe_name] {
        assert!(releases::replace(system, bad).is_err());
        assert_eq!(tv.folder(), format!("current first-before r-{b} "));
    }

    // Restore mode can bring the release again that is there and damaged.
    let change = |rights| {
        let options = format!("remount,{rights}");
        let mut mount = Command::new("mount");
        mount
            .args(["--options-source", "disable", "-o", &options])
            .arg(system);
        assert!(mount.status().unwrap().success());
    };
    change("rw");
    fs::remove_file(running.join("bin/run_plfapp.sh")).unwrap();
    fs::create_dir(system.join("lumo/new.part")).unwrap();
    fs::write(system.join("rest"), "").unwrap();
    change("ro");
    assert!(tv.start().is_err());
    for expected in [format!("r-{b}-2"), format!("r-{b}")] {
        releases::replace(system, &two).unwrap();
        assert_eq!(tv.folder(), format!("current first-before {expected} "));
    }
    assert_eq!(tv.start().unwrap(), "2");

    // Both the running update reader and the persistent restore
    // reader saw the new program and its licence on the same drive.
    assert_eq!(
        fs::read(system.join("bin/lumo-player-2")).unwrap(),
        b"player\n"
    );
    assert_eq!(
        fs::read(system.join("etc/licenses/Codec2-LICENSE")).unwrap(),
        b"licence\n"
    );

    // The rest goes by the list.
    tv.below(|system| {
        let part = clean::system(system, &running)?;
        change("rw");
        part.clean()?;
        change("ro");
        Ok(())
    })
    .unwrap();
    assert_eq!(tv.folder(), format!("current r-{b} "));
    assert_eq!(fs::read_dir(system).unwrap().count(), 2);
    assert_eq!(tv.start().unwrap(), "2");
}
