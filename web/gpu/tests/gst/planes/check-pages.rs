// SPDX-License-Identifier: GPL-2.0-or-later
// The 1080p presenter and the real view with a regular-file display.
// Use the same renderer channel for every transition and movie.
struct Walk {
    screen: Screen,
    tv: Tv,
    worker: Display,
}

impl Walk {
    fn draw(&mut self) {
        self.screen.scene.hub = self.tv.hub_frame().map(Box::new);
        self.screen.show(self.worker.now, &mut self.tv);
    }

    fn show(&mut self, frame: &Frame) {
        self.tv.web_picture(VISIT.unwrap(), frame.clone());
        self.draw();
    }

    fn done(&mut self) {
        self.worker.done();
        self.draw();
    }

    fn page(&mut self, frame: &Frame, index: u8) {
        self.show(frame);
        let job = self.worker.jobs.try_recv().unwrap();
        assert!(job.motion.is_some() && job.target.video().is_none());
        let reply = self.worker.offer(index, true);
        self.draw();
        assert_eq!(reply.try_recv(), Ok(Release::Shown));
        assert_eq!(exchange(2), Slot::new(index).unwrap().address());
        self.done();
        assert!(calls().is_empty());
    }

    fn back_before_first_offer(&mut self, page: &Frame) -> Frame {
        let ticket = VISIT.unwrap();
        let progress = |w: &Self| w.tv.media_progress(ticket, "litefin").unwrap();
        let before = progress(self);
        assert_eq!(before, (2, 0));

        // The silent primer released this picture and drawing has begun.
        let first = movie(page).numbered(3);
        self.show(&first);
        let job = self.worker.jobs.try_recv().unwrap();
        assert!(job.target.video().is_some());
        self.tv.set_web_start_cancelled(ticket, true);
        let reply = self.worker.offer(1, true);
        self.draw();
        assert_eq!(reply.try_recv(), Ok(Release::Skipped));
        assert!(job.cancelled());
        assert!([MEMORY, MEMORY + FRAME].contains(&exchange(2)));
        self.done();

        // A queued sample or paint can still arrive on this same visit.
        // No fresh movie job, layer activation or fake display serial.
        self.tv.set_web_start_cancelled(ticket + 1, false);
        let queued = movie(&first).numbered(4);
        self.show(&queued);
        let paint = strips(&queued, true, 5);
        self.show(&paint);
        self.worker.idle();
        assert_eq!(progress(self), before);
        assert!(calls().is_empty());

        // One more paint was discarded by the reader. Only the actual
        // return page advances the serial, even while awaiting STOP.
        let returned = next(&paint, b"LWX1").numbered(7);
        self.show(&returned);
        assert!(!self.worker.jobs.try_recv().unwrap().presents());
        self.done();
        assert_eq!(progress(self), (7, 0));
        assert!(calls().is_empty());
        self.tv.set_web_start_cancelled(ticket, false);
        self.show(&queued);
        self.worker.idle();
        returned
    }

    fn first_movie(&mut self, index: u8) {
        let job = self.worker.jobs.try_recv().unwrap();
        assert!(job.motion.is_none() && job.target.video().is_some());
        assert!(calls().is_empty());
        let reply = self.worker.offer(index, true);
        self.draw();
        assert_eq!(reply.try_recv(), Ok(Release::Shown));
        let log = calls();
        assert_eq!(log.len(), 5);
        assert_eq!((log[0].0, log[1].0), (0x4670, 0x4631));
        let p = Slot::new(index).unwrap().address();
        assert_eq!(&log[1].1[..7], &[1, 0, p, 7680, 32, 1920, 1080]);
        assert_eq!(log[2], (0x4633, vec![1, p, 1, 1920, 1080, 32, 7680, p]));
        assert_eq!(log[3], (0x4632, vec![1, 1]));
        cpu_upper(&log[4]);
        assert_eq!(state(), "clear");
        self.done();
        assert!(calls().is_empty());
    }

    fn restored(&mut self) {
        let log = calls();
        assert_eq!(log.len(), 3);
        assert_eq!(log[0], (0x4632, vec![1, 0]));
        assert_eq!(log[1], (0x4670, vec![0; 64]));
        cpu_upper(&log[2]);
        assert_eq!(state(), "restored");
    }
}

fn cpu_upper(call: &crate::mock::Call) {
    assert_eq!((call.0, call.1[0]), (0x4633, 2));
    assert!([MEMORY, MEMORY + FRAME].contains(&call.1[1]));
}

#[test]
fn page_movie_page_handoff() {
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
    let ticket = VISIT.unwrap();
    let mut w = Walk {
        screen: Screen::open(|| {}).unwrap(),
        tv: Tv::notice_fixture(ticket, "litefin"),
        worker: Display::new(),
    };
    std::mem::swap(&mut w.screen.graphics, &mut w.worker.graphics);
    w.worker.reports.try_send(Report::Qualified).unwrap();
    let start = page();
    w.show(&start);
    assert!(!w.worker.jobs.try_recv().unwrap().presents());
    w.done();
    calls();

    let moved = transition(&start, 1, 9);
    w.page(&moved, 0);
    let returned = w.back_before_first_offer(&moved);
    let film = movie(&returned);
    w.show(&film);
    assert_eq!(w.tv.media_progress(ticket, "litefin").unwrap().1, 0);
    w.first_movie(1);
    assert_eq!(w.tv.media_progress(ticket, "litefin"), Some((8, 1)));
    let overlay = strips(&film, true, 9);
    w.show(&overlay);
    let upper = exchange(2);
    assert!([MEMORY, MEMORY + FRAME].contains(&upper));
    verify_strips(&file, upper);
    assert_eq!(w.tv.media_progress(ticket, "litefin"), Some((8, 1)));
    w.worker.idle();

    // A page cannot take the upper slot while the lower movie is live.
    let screen = &mut w.screen;
    let bad = screen
        .layer
        .route(Slot::new(2), false, &mut screen.canvas, w.worker.now);
    assert!(bad.is_err() && calls().is_empty());
    assert_eq!(state(), "strips");
    let back = next(&overlay, b"LWX1");
    w.show(&back);
    w.restored();
    assert!(!w.worker.jobs.try_recv().unwrap().presents());
    w.done();
    let again = transition(&back, -1, 15);
    w.page(&again, 2);

    // A late page offer after Play has no authority over either layer.
    let fading = transition(&again, 1, 21);
    w.show(&fading);
    let job = w.worker.jobs.try_recv().unwrap();
    assert!(job.motion.is_some());
    let reply = w.worker.offer(0, false);
    let playing = movie(&fading);
    w.show(&playing);
    assert!(job.cancelled());
    assert_eq!(reply.try_recv(), Ok(Release::Skipped));
    assert!([MEMORY, MEMORY + FRAME].contains(&exchange(2)));
    assert_eq!(state(), "restored");
    assert_eq!(w.screen.graphics.status.video, 1);
    w.done();
    w.first_movie(1);

    // A late film offer cannot show as a page after Back.
    let slow = movie(&playing);
    w.show(&slow);
    let job = w.worker.jobs.try_recv().unwrap();
    let reply = w.worker.offer(2, true);
    let end = next(&slow, b"LWX1");
    w.show(&end);
    assert!(job.cancelled());
    assert_eq!(reply.try_recv(), Ok(Release::Skipped));
    w.restored();
    assert_eq!(w.screen.graphics.status.video, 2);
    assert_eq!(w.screen.graphics.status.motion, 2);
    w.done();
    assert!(!w.worker.jobs.try_recv().unwrap().presents());
    w.done();

    // Reoffering the page slot still being scanned drops the producer.
    let focus = transition(&end, 1, 20);
    w.page(&focus, 0);
    w.show(&movie(&focus));
    assert!(w.worker.jobs.try_recv().unwrap().target.video().is_some());
    let reply = w.worker.offer(0, true);
    w.draw();
    assert_eq!(reply.try_recv(), Err(TryRecvError::Disconnected));
    assert!([MEMORY, MEMORY + FRAME].contains(&exchange(2)));
    assert_eq!(w.screen.graphics.status.phase, Some("unavailable"));
    assert_eq!(w.tv.media_progress(ticket, "litefin"), None);
    assert!(w.screen.graphics.session.is_none());
}
