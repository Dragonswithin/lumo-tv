// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;

fn touch(ticket: u64) -> Json {
    json!({"order":"library-job","ticket":ticket.to_string(),"visit":FIRST,"touch":true})
}

fn expect(tv: &mut Tv, owner: u64, order: &str, visit: &str) {
    let lines = tv.library_updates(owner);
    assert_eq!(lines.len(), 1);
    assert_eq!(
        serde_json::from_str::<Json>(&lines[0]).unwrap(),
        json!({"order":order,"visit":visit})
    );
    assert!(tv.library_updates(owner).is_empty());
    assert!(tv.player_order().is_none());
}

#[test]
fn library_cursor_outlives_a_reply_but_ends_after_thirty_idle_seconds() {
    let now = Instant::now();
    let mut tv = setup(now);
    let owner = tv.player_visit().unwrap();
    let t = tv.library_ticket().unwrap();
    let get = touch(t);
    assert!(!crate::tv::only_asks(&get.to_string()));
    assert_eq!(check(&mut tv, &get, now)["STATE"], "READY");
    assert!(tv.library_updates(owner).is_empty());
    check(&mut tv, &search(t, FIRST, 1), now);
    let ask = next(&mut tv);
    finish(&mut tv, ask, &json!({"STATE":"PAGE"}), now);
    assert!(tv.library_updates(owner).is_empty());
    for i in 1..=8 {
        let at = now + Duration::from_secs(5 * i);
        tv.pass(at);
        assert_eq!(check(&mut tv, &get, at)["STATE"], "READY");
        expect(&mut tv, owner, "library-touch", FIRST);
        if i == 8 {
            assert_eq!(check(&mut tv, &poll(t, FIRST, 1), at)["STATE"], "STALE");
        }
    }
    let end = now + Duration::from_secs(70);
    assert!(tv.next().is_some_and(|at| at <= end));
    tv.pass(end - Duration::from_nanos(1));
    assert!(tv.library_updates(owner).is_empty());
    tv.pass(end);
    expect(&mut tv, owner, "library-end", FIRST);
    check(&mut tv, &get, end);
    assert!(tv.library_updates(owner).is_empty());
}

#[test]
fn library_cursor_cancel_clears_an_inflight_read_without_ending_a_replacement() {
    let now = Instant::now();
    let mut tv = setup(now);
    let t = tv.library_ticket().unwrap();
    check(&mut tv, &search(t, FIRST, 1), now);
    let ask = next(&mut tv);
    check(&mut tv, &search(t, FIRST, 2), now);
    expect(&mut tv, t, "library-touch", FIRST);
    check(&mut tv, &touch(t), now);
    let cancel = json!({"order":"library-job","ticket":t.to_string(),"visit":FIRST});
    check(&mut tv, &cancel, now);
    expect(&mut tv, t, "library-end", FIRST);
    check(&mut tv, &cancel, now);
    finish(&mut tv, ask, &json!({"STATE":"PAGE"}), now);
    assert_eq!(check(&mut tv, &poll(t, FIRST, 2), now)["STATE"], "STALE");
    assert!(tv.library_updates(t).is_empty());
    assert!(tv.asks().is_empty());
}

#[test]
fn library_cursor_lock_or_source_change_releases_each_active_reader_once() {
    let now = Instant::now();
    for lock in [false, true] {
        let mut tv = setup(now);
        let t = tv.library_ticket().unwrap();
        for visit in [FIRST, SECOND] {
            check(&mut tv, &search(t, visit, 1), now);
        }
        if lock {
            tv.set_pin(Some("4711")).unwrap();
            tv.settings.lock_app("player", true);
            tv.pass(now);
        } else {
            tv.player_news(t, News::LibraryChanged, now);
        }
        let lines = tv.library_updates(t);
        assert_eq!(lines.len(), 2);
        for (line, visit) in lines.iter().zip([FIRST, SECOND]) {
            assert_eq!(
                serde_json::from_str::<Json>(line).unwrap(),
                json!({"order":"library-end","visit":visit})
            );
        }
        assert!(tv.library_updates(t).is_empty());
        assert!(tv.asks().is_empty());
    }
}
