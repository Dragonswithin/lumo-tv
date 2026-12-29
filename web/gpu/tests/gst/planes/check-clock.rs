// SPDX-License-Identifier: GPL-2.0-or-later
// Included in the clocked publisher fixture's tv::hub::web::tests only.
#[test]
fn only_the_visible_movie_on_the_checked_signal_can_authorize_sound() {
    use crate::graphics::Status;
    use crate::input::Input;
    use crate::signal::Signal;
    use lumo_line::web::Message;

    let now = Instant::now();
    let mut t = tv(now, None);
    let app = env!("MOVIE_APP");
    let other = match app {
        "litefin" => "film-lab",
        "film-lab" => "litefin",
        _ => panic!("unexpected movie fixture"),
    };
    let now_playing = |t: &Tv| t.media_progress(7, app);
    t.input = Input::HDMI_1;
    let signal = Signal {
        width: 1920,
        height: 1080,
        interlaced: false,
        rate: 60,
        hdr: None,
    };
    t.signal = Some(signal);
    t.hub.as_mut().unwrap().web = Some(Visit::open(7, &format!("web.{app}"), now));
    let still = frame();
    t.web_picture(7, still.clone());
    let video = b"LWV1\x02\0\x02\0\0\0\x10\x20\x30\x40\x80\x80";
    let Message::Picture(first) = Message::following(video.as_slice(), Some(&still)).unwrap()
    else {
        unreachable!()
    };
    t.web_picture(7, first.clone());
    let paint = b"LWO2\x01\0\0\0\0\0\0\0\0\0\0\x80";
    let Message::Picture(controls) = Message::following(paint.as_slice(), Some(&first)).unwrap()
    else {
        unreachable!()
    };
    t.web_picture(7, controls);
    assert_eq!(now_playing(&t), None);
    let mut status = Status {
        visit: Some(7),
        phase: Some("ready"),
        ..Default::default()
    };
    t.web_graphics(status);
    assert_eq!(now_playing(&t), Some((0, 0)));
    status.video = 1;
    status.video_serial = 2;
    t.web_graphics(status);
    assert_eq!(now_playing(&t), Some((2, 1)));
    assert_eq!(t.media_progress(8, app), None);
    assert_eq!(t.media_progress(7, other), None);
    t.signal = Some(Signal { rate: 50, ..signal });
    assert_eq!(now_playing(&t), None);
    t.signal = None;
    assert_eq!(now_playing(&t), None);
    t.signal = Some(signal);
    t.input = Input::CAST;
    assert_eq!(now_playing(&t), None);
    t.input = Input::HDMI_1;
    assert_eq!(now_playing(&t), Some((2, 1)));
    t.hub.as_mut().unwrap().visible = false;
    assert_eq!(now_playing(&t), None);
}
