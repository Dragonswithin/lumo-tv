// SPDX-License-Identifier: GPL-2.0-or-later
// Included only in tv::hub::web::tests of the publisher host regression.
#[test]
fn planes_movie_serial_is_independent_of_controls() {
    use crate::graphics::Status;
    use lumo_line::web::Message;
    let picture = |prior: &Frame, data: &[u8]| {
        let Message::Picture(f) = Message::following(data, Some(prior)).unwrap() else {
            panic!("expected frame")
        };
        f
    };
    let now = Instant::now();
    let mut t = tv(now, None);
    t.hub.as_mut().unwrap().web = Some(Visit::open(7, "web.litefin", now));
    let source = frame();
    t.web_picture(7, source.clone());
    let video = b"LWV1\x02\0\x02\0\0\0\x10\x20\x30\x40\x80\x80";
    let overlay = b"LWO2\x01\0\0\0\0\0\0\0\0\0\0\x80";
    let first = picture(&source, video);
    t.web_picture(7, first.clone());
    let paint = picture(&first, overlay);
    t.web_picture(8, paint.clone());
    t.web_picture(7, paint.clone());
    let scene = t.hub_frame().unwrap();
    let Some(WebView::Ready(movie)) = &scene.web else {
        panic!("expected movie")
    };
    assert_eq!(movie.serial(), 2);
    assert!(movie.app_controls().is_none());
    t.hub
        .as_mut()
        .unwrap()
        .web
        .as_mut()
        .unwrap()
        .presented(scene.web.as_ref());
    assert_eq!(t.cue_shown(7), 0);
    assert_eq!(t.cue_progress(7), None);
    let mut status = Status {
        visit: Some(7),
        phase: Some("ready"),
        video: 1,
        video_serial: 2,
        ..Default::default()
    };
    t.web_graphics(status);
    let hide = picture(&paint, b"LWO1\0\0\0\0");
    t.web_picture(7, hide.clone());
    t.web_graphics(status);
    assert_eq!(t.cue_shown(7), 2);
    assert_eq!(t.cue_progress(7), Some(1));
    let mut seek = picture(&hide, video);
    seek.begin_segment().unwrap();
    t.web_picture(7, seek.clone());
    t.web_picture(7, picture(&seek, overlay));
    assert_eq!(t.cue_shown(7), 2);
    status.video = 2;
    status.video_serial = 5;
    t.web_graphics(status);
    assert_eq!(t.cue_shown(7), 5);
    assert_eq!(t.cue_progress(7), Some(2));
    // Inject a stale control picture directly, bypassing the earlier
    // PCM reader check. The visit must stop instead of reusing its sample.
    t.web_picture(7, paint);
    assert!(t.publisher().is_none());
    assert_eq!(t.cue_progress(7), None);
}
