// SPDX-License-Identifier: GPL-2.0-or-later
use dual::Publisher;

// Match the publisher's two heights. The raw and compressed updates
// represent identical bands, including a hole and an opaque black pixel.
fn strips(previous: &Frame, compact: bool, serial: u32) -> Frame {
    let mut data = if compact { b"LWO2" } else { b"LWO1" }.to_vec();
    data.extend([180, 0, 104, 1]);
    let mut literals = Vec::new();
    for y in 0..540 {
        let bg = if y < 180 {
            [32, 64, 128, 128]
        } else {
            [64, 128, 32, 128]
        };
        let special = y == 0 || y == 539;
        let replacement = [0, 0, 0, 0, 0, 0, 0, 255];
        if compact {
            data.extend(if special { [13, 0, 2, 0] } else { [0; 4] });
            data.extend(bg);
            if special {
                literals.extend(replacement);
            }
        } else {
            let start = data.len();
            data.extend(bg.repeat(1920));
            if special {
                data[start + 13 * 4..start + 15 * 4].copy_from_slice(&replacement);
            }
        }
    }
    data.extend(literals);
    next(previous, &data).numbered(serial)
}

fn verify_strips(file: &File, slot: u32) {
    for y in [0, 1079] {
        assert_eq!(pixel(file, slot, 13, y), 0);
        assert_eq!(pixel(file, slot, 14, y), 0xff000000);
    }
    for (y, color) in [
        (0, 0x80ff8040),
        (179, 0x80ff8040),
        (180, 0),
        (719, 0),
        (720, 0x8040ff80),
        (1079, 0x8040ff80),
    ] {
        for x in [0, 12, 15, 1919] {
            assert_eq!(pixel(file, slot, x, y), color);
        }
    }
}

fn former_strips(file: &File, slot: u32, expected: u32) {
    let mut bytes = [0; 1920 * 4];
    for y in (0..180).chain(720..1080) {
        file.read_exact_at(&mut bytes, u64::from(slot - MEMORY + y * 1920 * 4))
            .unwrap();
        assert!(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .all(|&p| u32::from_le_bytes(p) == expected),
            "row {y}"
        );
    }
}

struct Panel {
    layer: Layer,
    canvas: Canvas,
    source: Publisher,
    d: Display,
}

impl Panel {
    fn show(&mut self, frame: &Frame) -> bool {
        let movie = frame.video().is_some();
        let (shown, _) = self
            .d
            .graphics
            .update(VISIT, Some(frame), self.d.now, |slot| {
                self.layer.route(slot, movie, &mut self.canvas, self.d.now)
            })
            .unwrap();
        let held = self.d.graphics.held_movie();
        self.layer
            .refresh(Some(&self.source), Some(frame), held, &mut self.canvas)
            .unwrap();
        shown
    }

    fn submit(&mut self, frame: &Frame) {
        assert!(!self.show(frame));
        let j = self.d.jobs.try_recv().unwrap();
        assert_eq!(&j.target, frame);
        assert!(j.target.app_controls().is_none());
    }

    fn flip(&mut self, frame: &Frame, slot: u8) {
        let ack = self.d.offer(slot, true);
        assert!(self.show(frame));
        assert_eq!(ack.try_recv(), Ok(Release::Shown));
        self.d.done();
        assert!(self.show(frame));
        self.d.idle();
        assert_eq!(self.d.graphics.status.video_serial, frame.serial());
        assert_eq!(self.d.graphics.status.redraws, 0);
    }

    fn paint(&mut self, replacement: &Frame, held: &Frame) -> u32 {
        let projected = self.source.receive(replacement.clone()).unwrap();
        assert_eq!(&projected, held);
        assert_eq!(projected.serial(), held.serial());
        let before = self.d.graphics.status.video;
        assert!(self.show(&projected));
        self.d.idle();
        assert_eq!(self.d.graphics.status.video, before);
        assert_eq!(self.d.graphics.status.video_serial, held.serial());
        exchange(2)
    }
}

#[test]
fn upper_only_paints_never_cross_a_seek_or_acknowledge_the_movie() {
    assert_eq!(DEVICE, concat!(env!("TMPDIR"), "/audioguest/display"));
    let file = File::options()
        .create_new(true)
        .write(true)
        .read(true)
        .open(DEVICE)
        .unwrap();
    file.set_len(2 * u64::from(FRAME)).unwrap();
    card(0);
    assert!(dual::enabled());
    assert_eq!(state(), "idle");
    let mut p = Panel {
        layer: Layer::open().unwrap(),
        canvas: Canvas::new(),
        source: Publisher::default(),
        d: Display::new(),
    };
    p.canvas.paint(Area::SCREEN, |_, _| INK);
    p.layer.update(&mut p.canvas).unwrap();
    p.layer.update(&mut p.canvas).unwrap();
    calls();
    let first = movie(&page()).numbered(2);
    let lower = p.source.receive(first.clone()).unwrap();
    p.submit(&lower);
    let raw = strips(&first, false, 3);
    let early = p.source.receive(raw.clone()).unwrap();
    assert_eq!(early.serial(), 2);
    assert!(!p.show(&early));
    assert_eq!(p.d.graphics.status.video_serial, 0);
    assert!(calls().is_empty());
    p.flip(&early, 0);
    let log = calls();
    assert_eq!(log[2].1[0], 1);
    let upper = log.last().unwrap();
    assert_eq!((upper.0, upper.1[0]), (0x4633, 2));
    verify_strips(&file, upper.1[1]);
    assert_eq!(state(), "strips");
    assert!(p.source.receive(first).is_err());

    let packed = strips(&raw, true, 4);
    verify_strips(&file, p.paint(&packed, &lower));
    let hidden = next(&packed, b"LWO1\0\0\0\0").numbered(5);
    former_strips(&file, p.paint(&hidden, &lower), 0);
    assert_eq!(state(), "clear");
    let shown = strips(&hidden, true, 6);
    verify_strips(&file, p.paint(&shown, &lower));

    let second = movie(&shown).numbered(7);
    let projected = p.source.receive(second.clone()).unwrap();
    assert!(projected.app_controls().is_none());
    p.submit(&projected);
    p.flip(&projected, 1);
    assert_eq!(exchange(1), Slot::new(1).unwrap().address());

    // The new segment inherits an Arc to old strips. Clear it before
    // the first new flip, then require an explicit update for this clip.
    let mut seek = movie(&second).numbered(8);
    seek.begin_segment().unwrap();
    let after = p.source.receive(seek.clone()).unwrap();
    p.submit(&after);
    former_strips(&file, exchange(2), 0);
    assert_eq!(p.d.graphics.status.video_serial, 7);
    p.flip(&after, 2);
    assert_eq!(exchange(1), Slot::new(2).unwrap().address());
    assert_eq!(state(), "clear");
    let latest = strips(&seek, true, 9);
    verify_strips(&file, p.paint(&latest, &after));
    assert_eq!(p.d.graphics.status.video, 3);
    assert!(p.source.receive(raw).is_err());
    assert!(
        Message::following(
            b"LWO2\x01\0\0\0\0\0\0\0\x01\0\0\0".as_slice(),
            Some(&latest)
        )
        .is_err()
    );

    // Dismiss after a transparent replacement. Verify all pixels of
    // both former strips on the restored slot and after a partial draw.
    let clear = next(&latest, b"LWO1\0\0\0\0").numbered(10);
    former_strips(&file, p.paint(&clear, &after), 0);
    let page = p
        .source
        .receive(next(&clear, b"LWX1").numbered(11))
        .unwrap();
    assert!(p.show(&page));
    assert_eq!(state(), "restored");
    let restored = calls();
    assert_eq!(restored[0], (0x4632, vec![1, 0]));
    former_strips(&file, restored[2].1[1], INK);
    p.canvas.paint(Area::new(9, 540, 3, 3), |_, _| 0xff223344);
    p.layer.update(&mut p.canvas).unwrap();
    former_strips(&file, exchange(2), INK);

    // Reopen and lose the renderer while its strips are still visible.
    p.d = Display::new();
    let resume = p.source.receive(movie(&page).numbered(12)).unwrap();
    p.submit(&resume);
    p.flip(&resume, 0);
    calls();
    verify_strips(&file, p.paint(&strips(&resume, true, 13), &resume));
    p.d.reports = sync_channel(1).0;
    assert!(!p.show(&resume));
    assert_eq!(p.d.graphics.status.phase, Some("unavailable"));
    assert_eq!(state(), "restored");
    let log = calls();
    assert_eq!(log[0], (0x4632, vec![1, 0]));
    assert_eq!(log[1], (0x4670, vec![0; 64]));
    assert_eq!((log[2].0, log[2].1[0]), (0x4633, 2));
    former_strips(&file, log[2].1[1], INK);
    p.canvas.paint(Area::new(9, 540, 3, 3), |_, _| 0xff445566);
    p.layer.update(&mut p.canvas).unwrap();
    let other = exchange(2);
    assert_eq!(pixel(&file, other, 9, 540), 0xff445566);
    former_strips(&file, other, INK);
}
