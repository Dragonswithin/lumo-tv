// SPDX-License-Identifier: GPL-2.0-or-later
// Included only for the movie-only window after host.rs.
#[test]
fn qualified_without_a_page_upload() {
    let mut d = Display::new();
    assert_eq!(d.show(None, &[None]), (true, None));
    assert_eq!(d.graphics.status.phase, Some("starting"));
    d.reports.try_send(Report::Qualified).unwrap();
    assert_eq!(d.show(None, &[None]), (true, None));
    assert_eq!(d.graphics.status.phase, Some("ready"));
    d.idle();
    assert_eq!(d.graphics.status.video, 0);
    assert_eq!(d.graphics.status.motion, 0);
    // A second announcement cannot extend a visit or acknowledge a picture.
    d.reports.try_send(Report::Qualified).unwrap();
    assert_eq!(d.show(None, &[None]), (true, None));
    assert_eq!(d.graphics.status.phase, Some("unavailable"));
    assert!(d.graphics.session.is_none());
}
