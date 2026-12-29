// SPDX-License-Identifier: GPL-2.0-or-later
fn show(
    d: &mut Display,
    layer: &mut Layer,
    canvas: &mut Canvas,
    visit: Option<u64>,
    frame: Option<&Frame>,
) -> bool {
    let film = frame.is_some_and(|f| f.video().is_some());
    let answer = d
        .graphics
        .update(visit, frame, d.now, |slot| {
            layer.route(slot, film, canvas, d.now)
        })
        .unwrap();
    layer.refresh(d.now, canvas).unwrap();
    answer.0
}

fn pause(
    d: &mut Display,
    layer: &mut Layer,
    canvas: &mut Canvas,
    film: &Frame,
    file: &File,
    mut slot: u32,
) {
    let mut previous = 0;
    for n in [1, 1, 2, 0, 1, 2] {
        card(n);
        d.now += Duration::from_millis(100);
        assert!(show(d, layer, canvas, VISIT, Some(film)));
        if previous == n {
            assert!(calls().is_empty());
        } else {
            let new = exchange(2);
            assert_ne!(new, slot);
            slot = new;
        }
        previous = n;
        assert_eq!(state(), n.to_string());
        let sample = |x: u32, y: u32| pixel(file, slot, x * 6, y * 6);
        assert_eq!(sample(120, 136), [0, 0xff6040e0, 0xff20c0c0][n as usize]);
        assert_eq!(sample(200, 136), [0, 0x80e06020, 0x8020c060][n as usize]);
        for (x, y) in [
            (16, 16),
            (304, 16),
            (16, 164),
            (304, 164),
            (48, 90),
            (272, 90),
            (90, 131),
            (120, 140),
            (87, 135),
            (232, 135),
            (160, 136),
        ] {
            assert_eq!(sample(x, y), 0);
        }
        for x in (64..257).step_by(24) {
            assert_eq!(sample(x, 32), 0);
        }
        d.idle();
        assert_eq!(d.graphics.status.video, 2);
        assert_eq!(d.graphics.status.video_serial, film.serial());
        assert_eq!(d.graphics.status.redraws, 0);
    }
}

#[test]
fn independent_video_and_upper_with_handback() {
    assert_eq!(DEVICE, concat!(env!("TMPDIR"), "/audioguest/display"));
    let file = File::options()
        .create_new(true)
        .write(true)
        .read(true)
        .open(DEVICE)
        .unwrap();
    file.set_len(2 * u64::from(FRAME)).unwrap();
    let path = format!("{DIR}/card");
    // A symlink to an otherwise valid command must also fail closed.
    fs::write(format!("{DIR}/other"), "0").unwrap();
    std::os::unix::fs::symlink("other", &path).unwrap();
    assert!(!dual::enabled());
    fs::remove_file(&path).unwrap();
    for invalid in ["", "1", "00", "0\n0", "0 "] {
        fs::write(&path, invalid).unwrap();
        assert!(!dual::enabled());
    }
    card(0);
    assert!(dual::enabled());
    assert_eq!(state(), "idle");
    let mut layer = Layer::open().unwrap();
    let mut canvas = Canvas::new();
    canvas.paint(Area::SCREEN, |_, _| INK);
    layer.update(&mut canvas).unwrap();
    layer.update(&mut canvas).unwrap();
    calls();
    for end in ["exit", "renderer-loss", "menu", "cleanup", "invalid"] {
        card(0);
        let mut d = Display::new();
        let mut frame = page();
        let mut upper = 0;
        for slot in 0..3 {
            frame = movie(&frame).numbered(10 + u32::from(slot));
            assert!(!show(&mut d, &mut layer, &mut canvas, VISIT, Some(&frame)));
            assert_eq!(frame, d.jobs.try_recv().unwrap().target);
            let receipt = d.offer(slot, true);
            assert!(show(&mut d, &mut layer, &mut canvas, VISIT, Some(&frame)));
            assert_eq!(receipt.try_recv(), Ok(Release::Shown));
            d.done();
            assert!(show(&mut d, &mut layer, &mut canvas, VISIT, Some(&frame)));
            d.idle();
            let address = Slot::new(slot).unwrap().address();
            if slot == 0 {
                let log = calls();
                assert_eq!(
                    log.iter().map(|e| e.0).collect::<Vec<_>>(),
                    [0x4670, 0x4631, 0x4633, 0x4632, 0x4633]
                );
                assert_eq!(&log[2].1[..2], &[1, address]);
                assert_eq!(log[3].1, [1, 1]);
                assert_eq!(log[4].1[0], 2);
                upper = log[4].1[1];
                assert_eq!(pixel(&file, upper, 720, 816), 0);
                assert_eq!(state(), "0");
            } else {
                assert_eq!(exchange(1), address);
            }
            if slot == 1 {
                pause(&mut d, &mut layer, &mut canvas, &frame, &file, upper);
            }
        }
        assert_eq!(state(), "2");
        assert_eq!(d.graphics.status.video, 3);
        assert_eq!(d.graphics.status.video_serial, 12);
        assert_eq!(d.graphics.status.redraws, 0);
        match end {
            "exit" => assert!(show(&mut d, &mut layer, &mut canvas, None, None)),
            "menu" => assert!(show(&mut d, &mut layer, &mut canvas, VISIT, None)),
            "renderer-loss" => {
                // Disconnect the producer while the last frame is held.
                d.reports = sync_channel(1).0;
                assert!(!show(&mut d, &mut layer, &mut canvas, VISIT, Some(&frame)));
                assert_eq!(d.graphics.status.phase, Some("unavailable"));
            }
            "cleanup" => layer.cleanup(&mut canvas),
            "invalid" => {
                card(9);
                assert!(
                    layer
                        .refresh(d.now + Duration::from_secs(1), &mut canvas)
                        .is_err()
                );
                assert!(!layer.dual_available());
            }
            _ => unreachable!(),
        }
        assert_eq!(
            state(),
            if end == "invalid" {
                "failed"
            } else {
                "restored"
            }
        );
        let log = calls();
        assert_eq!(log.len(), 3);
        assert_eq!(log[0], (0x4632, vec![1, 0]));
        assert_eq!(log[1], (0x4670, vec![0; 64]));
        assert_eq!((log[2].0, log[2].1[0]), (0x4633, 2));
        let cpu = log[2].1[1];
        assert_eq!(pixel(&file, cpu, 720, 816), INK);
        assert_eq!(pixel(&file, cpu, 1200, 816), INK);
        // An unrelated partial paint must also restore the other CPU slot.
        canvas.paint(Area::new(4, 7, 3, 9), |_, _| 0xffabc123);
        layer.update(&mut canvas).unwrap();
        let next = exchange(2);
        assert_eq!(pixel(&file, next, 4, 7), 0xffabc123);
        assert_eq!(pixel(&file, next, 720, 816), INK);
        assert_eq!(pixel(&file, next, 1200, 816), INK);
    }
}
