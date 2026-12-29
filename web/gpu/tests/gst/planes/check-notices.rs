// SPDX-License-Identifier: GPL-2.0-or-later
// Included beside the presenter tests in both clocked host fixtures.
use crate::screen::Screen;
use crate::tv::Tv;
use crate::view::Volume;

fn picture(file: &File, slot: u32) -> Vec<u8> {
    let mut bytes = vec![0; FRAME as usize];
    file.read_exact_at(&mut bytes, u64::from(slot - MEMORY))
        .unwrap();
    bytes
}

fn check_art(file: &File, slot: u32, original: &[u8], tv: &Controls) {
    let mut want = original.to_vec();
    for image in tv.0.iter().flatten() {
        let (left, top, width, _) = image.area;
        for (index, &ink) in image.pixels.iter().enumerate() {
            let offset = 4 * ((top + index / width) * 1920 + left + index % width);
            let pixel = &mut want[offset..offset + 4];
            let old = u32::from_le_bytes((&*pixel).try_into().unwrap());
            pixel.copy_from_slice(&crate::color::laid(old, ink, 255).to_le_bytes());
        }
    }
    assert!(picture(file, slot) == want, "stale or missing upper pixels");
}

fn bands(last: &Frame, blue: u8) -> Frame {
    // The nonaligned literal span ends inside a volume row. A solid
    // background on the right tests both sides of the clipped edge.
    let (mut wire, width) = match std::env::var("NOTICE_ART").unwrap().as_str() {
        "raw" => (b"LWO1\xb4\0\x68\x01".to_vec(), 1920),
        "span" => (b"LWO2\xb4\0\x68\x01".to_vec(), 450),
        "flat" => (b"LWO2\xb4\0\x68\x01".to_vec(), 0),
        _ => panic!("unexpected fixture"),
    };
    if width < 1920 {
        let left: u16 = if width == 0 { 0 } else { 1381 };
        for _ in 0..540 {
            wire.extend(left.to_le_bytes());
            wire.extend((width as u16).to_le_bytes());
            wire.extend([blue, 64, 128, 128]);
        }
    }
    for y in 0..540 {
        for x in 0..width {
            wire.extend([blue, 64, 128 - ((x + 17 * y) % 63) as u8, 128]);
        }
    }
    next(last, &wire)
}

#[test]
fn native_notices_over_movie() {
    let app = env!("MOVIE_APP");
    let publisher = env!("MOVIE_ART") == "strips";
    let file = File::options()
        .create_new(true)
        .write(true)
        .read(true)
        .open(DEVICE)
        .unwrap();
    file.set_len(2 * u64::from(FRAME)).unwrap();
    card(0);
    assert!(dual::enabled());
    let mut screen = Screen::open(|| {}).unwrap();
    let mut d = Display::new();
    std::mem::swap(&mut screen.graphics, &mut d.graphics);
    let ticket = VISIT.unwrap();
    let mut tv = Tv::notice_fixture(ticket, app);
    let page = page();
    let first = movie(&page);
    tv.web_picture(ticket, page);
    tv.web_picture(ticket, first.clone());
    let painted = if publisher {
        let art = bands(&first, 32);
        tv.web_picture(ticket, art.clone());
        art
    } else {
        card(2);
        first.clone()
    };
    screen.scene.hub = tv.hub_frame().map(Box::new);
    calls();
    let at = |ms| d.now + Duration::from_millis(ms);
    screen.show(at(0), &mut tv);
    assert_eq!(d.jobs.try_recv().unwrap().target.serial(), 2);
    let ready = d.offer(0, true);
    screen.show(at(20), &mut tv);
    assert_eq!(ready.try_recv(), Ok(Release::Shown));
    d.done();
    screen.show(at(40), &mut tv);
    let mut upper = calls().last().unwrap().1[1];
    let original = picture(&file, upper);
    assert!(original.iter().any(|&c| c != 0));

    // A held movie must remain independent through opening, changing,
    // muting, dismissal and a separate notice. Verify both menu slots.
    let normal = Some(Volume {
        level: 33,
        muted: false,
    });
    let mute = Some(Volume {
        level: 33,
        muted: true,
    });
    let adjusting = (0..22).map(|step| {
        let level = 33 + (step / 3) as u8;
        let volume = Volume {
            level,
            muted: false,
        };
        (60 + step * 20, Some(volume), None)
    });
    let closing = (0..9).map(|step| (600 + step * 20, None, None));
    let mut exchanges = 0;
    for (ms, volume, notice) in adjusting
        .chain([(520, mute, None), (540, mute, None), (580, mute, None)])
        .chain(closing)
        .chain([
            (800, None, None),
            (900, None, Some("A notice")),
            (1000, normal, Some("A notice")),
            (1080, normal, Some("A longer notice")),
            (1120, normal, Some("A notice")),
            (1160, None, Some("A notice")),
            (1240, None, None),
            (1340, None, None),
            (1440, None, None),
            (1540, None, None),
        ])
    {
        let visible = upper;
        let held = picture(&file, visible);
        let before = screen.view.controls.clone();
        screen.scene.volume = volume;
        screen.scene.notice = notice.map(str::to_owned);
        screen.show(at(ms), &mut tv);
        if before != screen.view.controls {
            let other = exchange(2);
            assert_ne!(upper, other);
            upper = other;
            exchanges += 1;
        } else {
            assert!(calls().is_empty());
        }
        assert!(held == picture(&file, visible), "rewrote the held slot");
        if ms == 60 {
            // The first notice has to populate a cold slot in both runs.
            crate::frames::notice_meter::take();
            exchanges = 0;
        } else if ms == 800 {
            let [rows, pixels, literals, calls, bytes] = crate::frames::notice_meter::take();
            eprintln!("notice-work {exchanges} {rows} {pixels} {literals} {calls} {bytes}");
        }
        if matches!(ms, 260 | 580 | 1120) {
            assert!(picture(&file, upper) != original);
        }
        if matches!(ms, 800 | 1540) {
            assert!(screen.view.controls == Controls::default());
        }
        check_art(&file, upper, &original, &screen.view.controls);
        d.idle();
        assert!(screen.graphics.showing_movie(&first));
        assert_eq!(tv.media_progress(ticket, app), Some((2, 1)));
        assert_eq!(screen.graphics.status.redraws, 0);
        assert_eq!(screen.graphics.status.cancelled, 0);
    }

    // Only the current sample's app artwork can accompany the notice
    // while a new movie draw and a replacement paint are pending.
    let second = movie(&painted);
    tv.web_picture(ticket, second.clone());
    screen.scene.hub = tv.hub_frame().map(Box::new);
    screen.show(at(1600), &mut tv);
    let job = d.jobs.try_recv().unwrap();
    assert!(job.controls == Controls::default());
    assert!(calls().is_empty());
    if publisher {
        tv.web_picture(ticket, bands(&second, 96));
        screen.scene.hub = tv.hub_frame().map(Box::new);
    }
    screen.scene.volume = normal;
    screen.show(at(1620), &mut tv);
    check_art(&file, exchange(2), &original, &screen.view.controls);
    assert!(!job.cancelled());
    let ready = d.offer(1, true);
    screen.show(at(1624), &mut tv);
    assert_eq!(ready.try_recv(), Ok(Release::Shown));
    let flips = calls();
    assert_eq!(flips[0].0, 0x4633);
    assert_eq!(flips[0].1[0], 1);
    assert_eq!(flips.len(), 1 + usize::from(publisher));
    if publisher {
        assert_eq!(flips[1].1[0], 2);
        assert_eq!(pixel(&file, flips[1].1[1], 0, 0), 0x80ff80bf);
    }
    d.done();
    screen.show(at(1640), &mut tv);
    assert_eq!(
        tv.media_progress(ticket, app),
        Some((if publisher { 4 } else { 3 }, 2))
    );
    assert_eq!(screen.graphics.status.redraws, 0);
    d.idle();

    // Both slots have now been used by a movie with active artwork.
    // Losing the layer invalidates their coverage, even if reactivation
    // puts the very same paused sample and title back on screen.
    calls();
    screen.scene.volume = None;
    screen.show(at(1660), &mut tv);
    screen.show(at(1900), &mut tv);
    let mut background = original;
    if publisher {
        // Only blue changed in the replacement, from 32 to 96 at alpha 128.
        for pixel in background.chunks_exact_mut(4) {
            if pixel[3] != 0 {
                pixel[0] = 191;
            }
        }
    }
    assert!(background == picture(&file, calls().last().unwrap().1[1]));
    assert!(screen.view.controls == Controls::default());
    screen.scene.pin = Some("1234".into());
    screen.show(at(1920), &mut tv);
    assert_eq!(state(), "restored");
    assert_eq!(calls()[0], (0x4632, vec![1, 0]));
    screen.scene.pin = None;
    screen.show(at(1940), &mut tv);
    screen.show(at(2200), &mut tv);
    assert_eq!(
        d.jobs.try_recv().unwrap().target.serial(),
        job.target.serial()
    );
    let ready = d.offer(2, true);
    screen.show(at(2220), &mut tv);
    assert_eq!(ready.try_recv(), Ok(Release::Shown));
    d.done();
    screen.show(at(2240), &mut tv);
    assert!(background == picture(&file, calls().last().unwrap().1[1]));
    screen.scene.volume = mute;
    screen.show(at(2260), &mut tv);
    check_art(&file, exchange(2), &background, &screen.view.controls);

    // Turn the card or app controls off during mute. The old background
    // must disappear on *both* slots, including on the next TV-only draw.
    if publisher {
        tv.web_picture(ticket, next(&second, b"LWO1\0\0\0\0"));
        screen.scene.hub = tv.hub_frame().map(Box::new);
    } else {
        card(0);
    }
    background.fill(0);
    screen.show(at(2460), &mut tv);
    check_art(&file, exchange(2), &background, &screen.view.controls);
    screen.scene.volume = normal;
    screen.show(at(2480), &mut tv);
    check_art(&file, exchange(2), &background, &screen.view.controls);
    d.idle();
}
