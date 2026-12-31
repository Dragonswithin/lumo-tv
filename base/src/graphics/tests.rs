// SPDX-License-Identifier: GPL-2.0-or-later
//! Real presenter channels, with the worker and layer replaced by explicit
//! test steps. No renderer is spawned and no device is opened.
use super::*;
use lumo_line::web::{MAGIC, Message};
use std::io::{self, Read};

const VISIT: Option<u64> = Some(23);

fn page() -> Frame {
    Frame::read(MAGIC.as_slice().chain(io::repeat(0))).unwrap()
}

fn next(previous: &Frame, bytes: &[u8]) -> Frame {
    let Message::Picture(frame) = Message::following(bytes, Some(previous)).unwrap() else {
        panic!("expected frame");
    };
    frame
}

fn movie(previous: &Frame) -> Frame {
    next(previous, b"LWV1\x02\0\x02\0\0\0\x10\x20\x30\x40\x80\x80")
}

fn player(previous: &Frame, shade: u8) -> Frame {
    let mut bytes = b"LWO1\0\0\x01\0".to_vec();
    bytes.extend([0, 0, shade, shade].repeat(lumo_line::web::WIDTH));
    next(previous, &bytes)
}

#[test]
fn controls_overlay_the_movie_without_sending_a_fresh_page_or_spinning() {
    use crate::canvas::Canvas;
    use crate::view::{Hub, Scene, View, Volume, WebView};
    let previous = page();
    let film = movie(&previous);
    let mut scene = Scene {
        hub: Some(Box::new(Hub {
            player: None,
            photo: None,
            covers: Vec::new(),
            web: Some(WebView::Ready(film.clone())),
            ticket: 4,
            covered: false,
            film: false,
            pending: false,
            name: "apps".into(),
            depth: 1,
            page: Default::default(),
            focus: None,
            clock: String::new(),
            art: None,
        })),
        ..Scene::default()
    };
    let now = Instant::now();
    let mut canvas = Canvas::new();
    let mut view = View::new();
    view.draw(&mut canvas, &scene, now);
    scene.volume = Some(Volume {
        level: 32,
        muted: false,
    });
    scene.notice = Some("Test notice".into());
    assert!(view.draw(&mut canvas, &scene, now).unwrap() > now);
    assert_eq!(view.graphics(), Some(&film));
    let settled = now + Duration::from_secs(1);
    view.draw(&mut canvas, &scene, settled);
    let controls = view.controls.clone();
    assert!(controls.0[2..].iter().all(Option::is_none));
    for part in &controls.0[..2] {
        let part = part.as_ref().unwrap();
        let (x, y, w, h) = part.area;
        assert_eq!(part.pixels.len(), w * h);
        assert!(x + w <= 1920 && y + h <= 1080 && w * h < 1920 * 1080 / 4);
        assert!(part.pixels.contains(&0));
        assert!(part.pixels.iter().any(|p| p >> 24 > 0));
    }
    view.draw(&mut canvas, &scene, settled + Duration::from_millis(4));
    assert!(view.controls == controls);
    scene.pin = Some("1234".into());
    view.draw(&mut canvas, &scene, settled + Duration::from_millis(8));
    assert!(view.graphics().is_none());
    scene.pin = None;
    scene.hub.as_mut().unwrap().web = Some(WebView::Ready(next(&film, b"LWX1")));
    view.draw(&mut canvas, &scene, settled + Duration::from_secs(2));
    assert!(view.controls == Controls::default());
    assert!(view.graphics().is_none());
    assert!(film.same_page(&previous) && next(&film, b"LWX1").same_page(&previous));
    assert!(!transition(&previous, 0, 1).same_page(&previous));
}

#[test]
fn redrawing_a_paused_film_does_not_count_as_another_source_picture() {
    let mut d = Display::new();
    let film = movie(&page());
    for slot in 0..3 {
        d.graphics.controls.0[1] = (slot == 1).then(|| {
            Arc::new(Overlay {
                area: (12, 12, 1, 1),
                pixels: vec![0x80000080],
            })
        });
        d.show(Some(&film), &[]);
        let job = d.jobs.try_recv().unwrap();
        assert!(job.controls == d.graphics.controls);
        let reply = d.offer(slot, true);
        assert!(d.show(Some(&film), &[Slot::new(slot)]).0);
        assert_eq!(reply.try_recv(), Ok(Release::Shown));
        d.done();
        assert_eq!(d.show(Some(&film), &[]), (true, None));
        assert_eq!(d.graphics.status.redraws, u32::from(slot));
        assert_eq!(d.graphics.status.video, u32::from(slot) + 1);
    }
}

#[test]
fn paused_player_paints_coalesce_and_only_the_exact_frame_is_acknowledged() {
    let mut d = Display::new();
    let film = movie(&page());
    let first = player(&film, 1);
    let latest = player(&player(&first, 2), 3);
    assert!(!d.show(Some(&first), &[]).0);
    let job = d.jobs.try_recv().unwrap();
    assert!(job.motion.is_none());
    let reply = d.offer(0, true);
    assert!(!d.show(Some(&latest), &[Slot::new(0)]).0);
    assert_eq!(reply.try_recv(), Ok(Release::Shown));
    d.idle();
    d.done();
    assert!(!d.show(Some(&latest), &[]).0);
    let redraw = d.jobs.try_recv().unwrap();
    assert_eq!(redraw.target, latest);
    d.now = redraw.start + STALL;
    let reply = d.offer(1, true);
    assert!(d.show(Some(&latest), &[Slot::new(1)]).0);
    assert_eq!(reply.try_recv(), Ok(Release::Shown));
    d.done();
    assert_eq!(d.show(Some(&latest), &[]), (true, None));
    d.idle();

    // A trusted menu temporarily releases the scanned slot. Neither
    // returning to the player nor hiding its controls advances audio.
    assert_eq!(d.show(None, &[None]), (true, None));
    let clear = next(&latest, b"LWO1\0\0\0\0");
    let resumed = movie(&clear);
    for (frame, slot) in [(&latest, 2), (&clear, 0), (&resumed, 1)] {
        assert!(!d.show(Some(frame), &[]).0);
        assert_eq!(&d.jobs.try_recv().unwrap().target, frame);
        let reply = d.offer(slot, true);
        assert!(d.show(Some(frame), &[Slot::new(slot)]).0);
        assert_eq!(reply.try_recv(), Ok(Release::Shown));
        d.done();
        assert_eq!(d.show(Some(frame), &[]), (true, None));
    }
    assert_eq!(d.graphics.status.video, 5);
    assert_eq!(d.graphics.status.redraws, 3);
    assert_eq!(d.graphics.status.motion, 0);
    assert_eq!(d.graphics.status.cancelled, 0);
}

#[test]
fn explicitly_hidden_controls_cancel_a_pending_draw_before_the_flip() {
    let mut d = Display::new();
    let first = movie(&page());
    d.show(Some(&first), &[]);
    assert_eq!(d.jobs.try_recv().unwrap().target, first);
    let ready = d.offer(0, true);
    assert!(d.show(Some(&first), &[Slot::new(0)]).0);
    assert_eq!(ready.try_recv(), Ok(Release::Shown));
    d.done();
    let stale = player(&first, 9);
    d.show(Some(&stale), &[]);
    let old = d.jobs.try_recv().unwrap();
    let hidden = next(&stale, b"LWO1\0\0\0\0");
    let late = d.offer(1, true);
    assert!(!d.show(Some(&hidden), &[]).0);
    assert!(old.cancelled());
    assert_eq!(late.try_recv(), Ok(Release::Skipped));
    d.done();
    assert!(!d.show(Some(&hidden), &[]).0);
    assert_eq!(d.jobs.try_recv().unwrap().target, hidden);
    let ready = d.offer(2, true);
    assert!(d.show(Some(&hidden), &[Slot::new(2)]).0);
    assert_eq!(ready.try_recv(), Ok(Release::Shown));
    assert_eq!(d.graphics.status.video, 2);
    assert_eq!(d.graphics.status.redraws, 1);
    assert_eq!(d.graphics.status.cancelled, 1);
}

struct Display {
    graphics: Graphics,
    jobs: Receiver<Job>,
    reports: SyncSender<Report>,
    now: Instant,
}

impl Display {
    fn new() -> Self {
        let (session, jobs, reports) = Session::pair();
        Self {
            graphics: Graphics {
                visit: VISIT,
                session: Some(session),
                ..Graphics::default()
            },
            jobs,
            reports,
            now: Instant::now(),
        }
    }

    fn show(
        &mut self,
        frame: Option<&Frame>,
        expected: &[Option<Slot>],
    ) -> (bool, Option<Instant>) {
        let mut calls = Vec::new();
        let result = self
            .graphics
            .update(VISIT, frame, self.now, |slot| {
                calls.push(slot);
                Ok(())
            })
            .unwrap();
        assert_eq!(calls, expected);
        result
    }

    fn offer(&self, slot: u8, complete: bool) -> Receiver<Release> {
        let (reply, receipt) = sync_channel(1);
        self.reports
            .try_send(Report::Offer(
                Slot::new(slot).unwrap(),
                complete,
                reply,
                None,
            ))
            .unwrap();
        receipt
    }
}

#[test]
fn only_local_frames_accept_extra_slots_and_a_paused_cursor_cannot_return() {
    let local = PlainFrame {
        serial: 9,
        width: 2,
        height: 2,
        visible: (1920, 1080),
        clockwise: 90,
        full_range: false,
        sd: false,
        pixels: vec![0; 6],
    }
    .into_frame(None)
    .unwrap();
    let cursor = Arc::new(Overlay {
        area: (12, 12, 1, 1),
        pixels: vec![0xffffffff],
    });
    let mut d = Display::new();
    d.graphics.controls.0.fill(Some(cursor.clone()));
    d.show(Some(&movie(&page())), &[]);
    let old = d.jobs.try_recv().unwrap();
    assert!(old.controls.0[..2].iter().all(Option::is_some));
    assert!(old.controls.0[2..].iter().all(Option::is_none));
    let mut d = Display::new();
    d.graphics.controls.0[2] = Some(cursor.clone());
    d.show(Some(&local), &[]);
    let first = d.jobs.try_recv().unwrap();
    assert!(first.controls.0[2].is_some());
    let shown = d.offer(0, true);
    d.show(Some(&local), &[Slot::new(0)]);
    assert_eq!(shown.try_recv(), Ok(Release::Shown));
    d.done();
    d.graphics.controls.0[3] = Some(cursor);
    d.show(Some(&local), &[]);
    let redraw = d.jobs.try_recv().unwrap();
    assert!(redraw.controls.0[3].is_some());
    d.graphics.controls.0[3] = None;
    let late = d.offer(1, true);
    d.show(Some(&local), &[]);
    assert_eq!(late.try_recv(), Ok(Release::Skipped));
    assert!(redraw.cancelled());
    d.done();
    d.show(Some(&local), &[]);
    d.idle();
}

#[test]
fn local_costs_separate_upload_draw_and_only_completed_exchanges() {
    let mut d = Display::new();
    let sample = |serial, previous| {
        PlainFrame {
            serial,
            width: 2,
            height: 2,
            visible: (720, 1280),
            clockwise: 0,
            full_range: false,
            sd: true,
            pixels: vec![0; 6],
        }
        .into_frame(previous)
        .unwrap()
    };
    let first = sample(51, None);
    let second = sample(52, Some(&first));
    let third = sample(53, Some(&second));
    for (index, frame) in [(0, &first), (1, &second)] {
        assert!(!d.show(Some(frame), &[]).0);
        let job = d.jobs.try_recv().unwrap();
        let (reply, receipt) = sync_channel(1);
        let slot = Slot::new(index).unwrap();
        let timing = Draw {
            upload: Some(Duration::from_micros(9100)),
            draw: Duration::from_micros(12300),
            ready: Instant::now(),
        };
        d.reports
            .try_send(Report::Offer(slot, true, reply, Some(timing)))
            .unwrap();
        if index == 1 {
            d.now = job.start + STALL;
            // Keep the first slot while waiting for a newer sample.
            d.show(Some(&third), &[]);
            assert_eq!(receipt.try_recv(), Ok(Release::Skipped));
        } else {
            assert!(d.show(Some(frame), &[Some(slot)]).0);
            assert_eq!(receipt.try_recv(), Ok(Release::Shown));
            d.done();
            d.show(Some(frame), &[]);
        }
    }
    let s = d.graphics.status;
    assert_eq!(s.video_serial, 51);
    assert_eq!(s.cancelled, 1);
    assert_eq!(s.plain.upload.total, 18200);
    assert_eq!(s.plain.draw.total, 24600);
    assert_eq!(s.plain.wait.count, 2);
    assert_eq!(s.plain.exchange.count, 1);
    assert_eq!(s.plain.overdue, 1);

    d.done();
    d.show(Some(&third), &[]);
    d.now = d.jobs.try_recv().unwrap().deadline;
    assert!(!d.show(Some(&third), &[None]).0);
    let failed = d.graphics.status;
    assert_eq!(failed.phase, Some("unavailable"));
    assert_eq!(failed.plain.overdue, 1);
    assert_eq!(failed.plain.timed_out, 1);
    assert_eq!(failed.plain.exchange.count, 1);
}

#[test]
fn a_late_video_frame_loses_its_slot_when_the_visit_ends() {
    let mut d = Display::new();
    let film = movie(&page());
    assert!(!d.show(Some(&film), &[]).0);
    let reply = d.offer(0, true);
    let mut calls = Vec::new();
    let result = d
        .graphics
        .update(None, None, d.now, |slot| {
            calls.push(slot);
            Ok(())
        })
        .unwrap();
    assert_eq!(result, (true, None));
    assert_eq!(calls, [None]);
    assert!(d.graphics.session.is_none());
    assert_eq!(reply.try_recv(), Err(TryRecvError::Disconnected));
    assert!(d.reports.try_send(Report::Done).is_err());
    let queued = d.jobs.try_recv().unwrap();
    assert!(queued.cancelled() && queued.target.same_clip(&film));
    assert!(d.graphics.status.phase.is_none());
    assert!(matches!(d.jobs.try_recv(), Err(TryRecvError::Disconnected)));
}

#[test]
fn a_movie_cannot_be_acknowledged_on_the_cpu_even_on_the_first_draw() {
    // With no wake callback this presenter can never spawn a renderer.
    let mut graphics = Graphics::default();
    let first = player(&movie(&page()), 10);
    let restored = next(&first, b"LWX1");
    for (frame, shown) in [(&first, false), (&first, false), (&restored, true)] {
        let mut calls = Vec::new();
        let result = graphics
            .update(VISIT, Some(frame), Instant::now(), |slot| {
                calls.push(slot);
                Ok(())
            })
            .unwrap();
        assert_eq!(calls, [None]);
        assert_eq!(result, (shown, None));
        assert!(graphics.session.is_none());
    }
}

#[test]
fn failed_visit_exchange_cancels_the_old_movie_and_retries_without_stale_progress() {
    let mut d = Display::new();
    let start = page();
    let film = movie(&start);
    d.show(Some(&film), &[]);
    assert_eq!(d.jobs.try_recv().unwrap().target, film);
    let ready = d.offer(0, true);
    assert!(d.show(Some(&film), &[Slot::new(0)]).0);
    assert_eq!(ready.try_recv(), Ok(Release::Shown));
    d.done();
    d.show(Some(&player(&film, 50)), &[]);
    let pending = d.jobs.try_recv().unwrap();
    let late = d.offer(1, true);
    assert_eq!(d.graphics.status.video, 1);

    let visit = Some(24);
    let mut calls = Vec::new();
    let result = d.graphics.update(visit, Some(&start), d.now, |slot| {
        calls.push(slot);
        Err(Error::other("cannot restore menu yet"))
    });
    assert!(result.is_err());
    assert_eq!(calls, [None]);
    assert!(pending.cancelled());
    assert_eq!(late.try_recv(), Err(TryRecvError::Disconnected));
    assert!(d.graphics.session.is_none());
    assert_eq!(d.graphics.visit, VISIT);
    assert_eq!(d.graphics.status.phase, None);
    assert_eq!(d.graphics.status.video, 0);

    // Video arrived during the retry interval. Successful restoration
    // updates the visit, but only a renderer can show that new sample.
    let new_film = movie(&start);
    let result = d
        .graphics
        .update(visit, Some(&new_film), d.now, |slot| {
            calls.push(slot);
            Ok(())
        })
        .unwrap();
    assert_eq!(calls, [None, None]);
    assert_eq!(result, (false, None));
    assert_eq!(d.graphics.visit, visit);
    assert_eq!(d.graphics.status.video, 0);
}

fn transition(previous: &Frame, distance: i16, shade: u8) -> Frame {
    let mut data = b"LWM1".to_vec();
    for n in [30, 40, 2, 2, distance, 0] {
        data.extend_from_slice(&n.to_le_bytes());
    }
    data.extend_from_slice(b"LWR1");
    for n in [30i16, 40, 2, 2] {
        data.extend_from_slice(&n.to_le_bytes());
    }
    data.extend([shade; 16]);
    next(previous, &data)
}

fn artwork(previous: &Frame, first: bool, x: u8) -> Frame {
    let mut data = if first {
        let mut header = b"LWM1".to_vec();
        for n in [0i16, 0, 1920, 1080, 0, 0] {
            header.extend_from_slice(&n.to_le_bytes());
        }
        header
    } else {
        b"LWF1".to_vec()
    };
    data.extend_from_slice(b"LWR1");
    data.extend([x, 0, 0, 0, 1, 0, 1, 0, x, x, x, 255]);
    next(previous, &data)
}

impl Display {
    fn playing(first: &Frame, slot: u8) -> Self {
        let mut d = Self::new();
        assert!(!d.show(Some(first), &[]).0);
        assert_eq!(&d.jobs.try_recv().unwrap().target, first);
        let reply = d.offer(slot, true);
        assert!(d.show(Some(first), &[Slot::new(slot)]).0);
        assert_eq!(reply.try_recv(), Ok(Release::Shown));
        d.done();
        assert_eq!(d.show(Some(first), &[]), (true, None));
        d
    }

    fn prepared() -> (Self, Frame) {
        let mut d = Display::new();
        let start = page();
        let (shown, wake) = d.show(Some(&start), &[None]);
        assert!(shown && wake.is_some());
        let upload = d.jobs.try_recv().unwrap();
        assert!(!upload.presents());
        assert_eq!(upload.target, start);
        d.done();
        assert_eq!(d.show(Some(&start), &[None]), (true, None));
        (d, start)
    }

    fn done(&self) {
        self.reports.try_send(Report::Done).unwrap();
    }

    fn idle(&self) {
        assert!(matches!(self.jobs.try_recv(), Err(TryRecvError::Empty)));
    }
}

#[test]
fn one_free_slot_can_draw_during_exchange_but_never_present_before_it_returns() {
    let first = movie(&page()).numbered(12);
    let second = movie(&first).numbered(15);
    let latest = movie(&second).numbered(16);
    for (held, fail) in [(0, false), (1, false), (2, false), (0, true)] {
        let offered = Slot::new((held + 1) % 3).unwrap();
        let free = Slot::new((held + 2) % 3).unwrap();
        let mut d = Display::playing(&first, held);
        assert_eq!(d.graphics.status.visit, VISIT);
        assert_eq!(d.graphics.status.video_serial, 12);
        d.show(Some(&second), &[]);
        let prior = d.jobs.try_recv().unwrap();
        assert_eq!(prior.target, second);
        assert!(!d.show(Some(&latest), &[]).0);
        d.idle();

        let reply = d.offer((held + 1) % 3, true);
        let mut reserved = None;
        let (send, next_reply) = sync_channel(1);
        let mut calls = Vec::new();
        let result = d
            .graphics
            .update(VISIT, Some(&latest), d.now, |place| {
                calls.push(place);
                if let Some(slot) = place {
                    assert_eq!(slot, offered);
                    // The worker has permission to draw the next sample,
                    // while this layer exchange is still in progress.
                    assert_eq!(reply.try_recv(), Ok(Release::Advance));
                    let job = d.jobs.try_recv().unwrap();
                    assert_eq!(job.target, latest);
                    assert!(!job.cancelled() && job.motion.is_none());
                    reserved = Some(job);
                    assert!(matches!(d.jobs.try_recv(), Err(TryRecvError::Empty)));
                    // Even if that draw finishes now, the worker cannot
                    // wrap onto the scanned slot without another reply.
                    d.reports
                        .try_send(Report::Offer(free, true, send.clone(), None))
                        .unwrap();
                    assert_eq!(next_reply.try_recv(), Err(TryRecvError::Empty));
                    if fail {
                        return Err(Error::other("exchange failed after reserving a slot"));
                    }
                }
                Ok(())
            })
            .unwrap();
        drop(send);
        let job = reserved.unwrap();
        assert!(!result.0);
        if fail {
            assert_eq!(calls, [Some(offered), None]);
            assert!(job.cancelled());
            assert_eq!(next_reply.try_recv(), Err(TryRecvError::Disconnected));
            assert!(d.graphics.session.is_none());
            assert_eq!(d.graphics.status.phase, Some("unavailable"));
            assert_eq!(d.graphics.status.video, 1);
            assert_eq!(d.graphics.status.video_serial, 12);
            continue;
        }
        assert_eq!(calls, [Some(offered)]);
        assert_eq!(result.1, Some(job.deadline));
        assert_eq!(next_reply.try_recv(), Err(TryRecvError::Empty));
        let s = d.graphics.session.as_ref().unwrap();
        assert_eq!(s.slot, Some(offered));
        assert_eq!(s.surface.as_ref(), Some(&second));
        assert_eq!(s.visible.as_ref(), Some(&second));
        assert_eq!(s.busy.as_ref().unwrap().target, latest);
        assert_eq!(d.graphics.status.video, 2);
        assert_eq!(d.graphics.status.video_serial, 15);
        d.idle();
        // No Done for the earlier sample. This offer belongs to the
        // reserved job and alone can acknowledge the requested frame.
        assert!(d.show(Some(&latest), &[Some(free)]).0);
        assert_eq!(next_reply.try_recv(), Ok(Release::Shown));
        d.done();
        assert_eq!(d.show(Some(&latest), &[]), (true, None));
        assert_eq!(d.graphics.status.video, 3);
        assert_eq!(d.graphics.status.video_serial, 16);
        assert_eq!(d.graphics.status.redraws, 0);
        d.idle();
    }
}

#[test]
fn a_timely_movie_offer_after_a_skip_must_exchange_before_wrapping() {
    let first = movie(&page());
    let mut d = Display::playing(&first, 0);
    let slow = movie(&first);
    let fast = movie(&slow);
    d.show(Some(&slow), &[]);
    let waiting = d.jobs.try_recv().unwrap();
    d.now = waiting.start + STALL;
    let late = d.offer(1, true);
    assert!(!d.show(Some(&fast), &[]).0);
    assert_eq!(late.try_recv(), Ok(Release::Skipped));
    d.done();
    d.show(Some(&fast), &[]);
    let fresh = d.jobs.try_recv().unwrap();
    assert_eq!(fresh.target, fast);
    assert_eq!(fresh.start, d.now);
    let latest = movie(&fast);
    let reply = d.offer(2, true);
    let result = d
        .graphics
        .update(VISIT, Some(&latest), d.now, |place| {
            assert_eq!(place, Slot::new(2));
            assert_eq!(reply.try_recv(), Err(TryRecvError::Empty));
            assert!(matches!(d.jobs.try_recv(), Err(TryRecvError::Empty)));
            Ok(())
        })
        .unwrap();
    assert!(!result.0);
    assert_eq!(reply.try_recv(), Ok(Release::Shown));
    d.idle();
    d.done();
    d.show(Some(&latest), &[]);
    assert_eq!(d.jobs.try_recv().unwrap().target, latest);
}

#[test]
fn app_controls_tv_overlays_and_paused_redraws_require_an_ordinary_exchange() {
    let film = movie(&page());
    let sample = movie(&film);
    let later = movie(&sample);
    let app = player(&sample, 10);
    let clear = |f: &Frame| next(f, b"LWO1\0\0\0\0");
    let overlay = Controls([
        Some(Arc::new(Overlay {
            area: (0, 0, 1, 1),
            pixels: vec![0x80ff_ffff],
        })),
        None,
        None,
        None,
    ]);
    let none = Controls::default();
    // A clear without visible bands still repaints the same sample.
    // Compare decoded identities even when every Frame is distinct.
    for (held, drawing, requested, before, after) in [
        (&film, &clear(&film), &sample, &none, &none),
        (&film, &sample, &clear(&sample), &none, &none),
        (&film, &sample, &clear(&film), &none, &none),
        (&player(&film, 1), &sample, &later, &none, &none),
        (&film, &app, &movie(&app), &none, &none),
        (&film, &sample, &player(&later, 2), &none, &none),
        (&film, &sample, &later, &overlay, &none),
        (&film, &sample, &later, &none, &overlay),
    ] {
        let mut d = Display::playing(held, 0);
        d.graphics.controls = before.clone();
        d.show(Some(drawing), &[]);
        assert_eq!(&d.jobs.try_recv().unwrap().target, drawing);
        d.graphics.controls = after.clone();
        let reply = d.offer(1, true);
        assert!(!d.show(Some(requested), &[Slot::new(1)]).0);
        assert_eq!(reply.try_recv(), Ok(Release::Shown));
        d.idle();
    }
}

#[test]
fn artwork_waits_for_the_fade_without_acknowledging_an_older_picture() {
    let (mut d, start) = Display::prepared();
    let first = artwork(&start, true, 1);
    let second = artwork(&first, false, 2);
    let latest = artwork(&second, false, 3);
    assert!(!d.show(Some(&first), &[]).0);
    let job = d.jobs.try_recv().unwrap();
    assert!(job.motion.unwrap().full_fade());
    assert!(!d.show(Some(&second), &[]).0);
    let middle = d.offer(0, false);
    assert!(!d.show(Some(&latest), &[Slot::new(0)]).0);
    assert_eq!(middle.try_recv(), Ok(Release::Step));
    let end = d.offer(1, true);
    assert!(!d.show(Some(&latest), &[Slot::new(1)]).0);
    assert_eq!(end.try_recv(), Ok(Release::Shown));
    assert!(!job.cancelled());
    d.idle();

    d.done();
    assert!(d.show(Some(&latest), &[None]).0);
    let upload = d.jobs.try_recv().unwrap();
    assert_eq!(upload.target, latest);
    assert!(!upload.presents());
    // Two paints followed the GPU texture. Restore the complete page,
    // including the earlier artwork whose upload was skipped.
    assert_eq!(latest.damage_since(&first), (0, 0, 1920, 1080));
    assert_eq!(latest.row(2, 0, 2), [0xff020202, 0xff030303]);
    d.done();
    assert_eq!(d.show(Some(&latest), &[None]), (true, None));
    assert_eq!(d.graphics.status.cancelled, 0);
    assert_eq!(d.graphics.status.motion, 2);
    d.idle();
}

#[test]
fn a_skipped_predecessor_keeps_artwork_on_the_cpu() {
    let mut d = Display::new();
    let first = artwork(&page(), true, 1);
    let later = artwork(&first, false, 2);
    assert!(d.show(Some(&first), &[None]).0);
    let upload = d.jobs.try_recv().unwrap();
    assert!(!upload.presents() && !upload.matches(&later));
    assert!(d.show(Some(&later), &[None]).0);
    d.done();
    assert!(d.show(Some(&later), &[None]).0);
    let refresh = d.jobs.try_recv().unwrap();
    assert_eq!(refresh.target, later);
    assert!(!refresh.presents());
    assert_eq!(d.graphics.status.motion, 0);
}

#[test]
fn artwork_cannot_revive_a_cancelled_fade() {
    let (mut d, start) = Display::prepared();
    let first = artwork(&start, true, 1);
    let later = artwork(&first, false, 2);
    d.show(Some(&first), &[]);
    let mut job = d.jobs.try_recv().unwrap();
    assert!(job.matches(&later));
    let motion = job.motion.unwrap();
    job.motion = Some(Motion {
        area: (0, 0, 100, 100),
        ..motion
    });
    assert!(!job.matches(&later));
    job.motion = Some(motion);
    assert!(!job.matches(&artwork(&first, true, 3)));
    assert!(!job.matches(&movie(&later)));
    assert!(!job.matches(&next(&later, b"LWR1\0\0\0\0\x01\0\x01\0abcd")));

    d.show(None, &[None]);
    assert!(job.cancelled() && !job.matches(&later));
    let late = d.offer(0, true);
    assert!(d.show(Some(&later), &[None]).0);
    assert_eq!(late.try_recv(), Ok(Release::Skipped));
    d.done();
    assert!(d.show(Some(&later), &[None]).0);
    let refresh = d.jobs.try_recv().unwrap();
    assert_eq!(refresh.target, later);
    assert!(!refresh.presents());
}

#[test]
fn a_delayed_texture_completion_cannot_hold_back_new_artwork() {
    let (mut d, start) = Display::prepared();
    let first = artwork(&start, true, 1);
    d.show(Some(&first), &[]);
    let job = d.jobs.try_recv().unwrap();
    let end = d.offer(0, true);
    assert!(d.show(Some(&first), &[Slot::new(0)]).0);
    assert_eq!(end.try_recv(), Ok(Release::Shown));
    let newer = artwork(&first, false, 2);
    d.now = job.start + STALL;
    assert!(d.show(Some(&newer), &[None]).0);
    assert!(job.cancelled());
    d.done();
    assert!(d.show(Some(&newer), &[None]).0);
    assert_eq!(d.jobs.try_recv().unwrap().target, newer);
}

#[test]
fn scrolling_and_fades_keep_the_surface_until_a_completed_frame() {
    for distance in [-2, 0, 2] {
        let (mut d, start) = Display::prepared();
        let target = transition(&start, distance, 1);
        let (shown, wake) = d.show(Some(&target), &[]);
        assert!(!shown && wake.is_some());
        let job = d.jobs.try_recv().unwrap();
        assert_eq!(job.motion.unwrap().delta, (distance.into(), 0));

        let intermediate = d.offer(0, false);
        let (shown, wake) = d
            .graphics
            .update(VISIT, Some(&target), d.now, |slot| {
                assert_eq!(slot, Slot::new(0));
                // The next buffer is free while the first exchange waits.
                assert_eq!(intermediate.try_recv(), Ok(Release::Step));
                Ok(())
            })
            .unwrap();
        assert!(!shown && wake.is_some());
        assert_eq!(intermediate.try_recv(), Err(TryRecvError::Disconnected));

        let finish = d.offer(1, true);
        assert!(d.show(Some(&target), &[Slot::new(1)]).0);
        assert_eq!(finish.try_recv(), Ok(Release::Shown));
        d.done();
        assert_eq!(d.show(Some(&target), &[]), (true, None));
        assert_eq!(d.graphics.status.motion, 2);
        assert_eq!(d.graphics.status.video, 0);
        d.idle();
    }
}

#[test]
fn a_transition_can_prepare_only_one_free_slot_during_a_layer_exchange() {
    for held in 0..3 {
        let (mut d, start) = Display::prepared();
        let target = transition(&start, 2, 1);
        d.show(Some(&target), &[]);
        let active = d.jobs.try_recv().unwrap();
        let first = d.offer(held, false);
        assert!(!d.show(Some(&target), &[Slot::new(held)]).0);
        assert_eq!(first.try_recv(), Ok(Release::Step));
        let next = (held + 1) % 3;
        let free = Slot::new((next + 1) % 3).unwrap();
        let offer = d.offer(next, false);
        let (send, endpoint) = sync_channel(1);
        d.graphics
            .update(VISIT, Some(&target), d.now, |slot| {
                assert_eq!(slot, Slot::new(next));
                assert_eq!(offer.try_recv(), Ok(Release::Step));
                d.reports
                    .try_send(Report::Offer(free, true, send.clone(), None))
                    .unwrap();
                assert_eq!(endpoint.try_recv(), Err(TryRecvError::Empty));
                Ok(())
            })
            .unwrap();
        assert!(!active.cancelled());
        assert_eq!(d.graphics.status.motion, 2);
        assert_eq!(endpoint.try_recv(), Err(TryRecvError::Empty));
        assert!(d.show(Some(&target), &[Some(free)]).0);
        assert_eq!(endpoint.try_recv(), Ok(Release::Shown));
        assert_eq!(d.graphics.status.motion, 3);
        d.done();
        assert_eq!(d.show(Some(&target), &[]), (true, None));
        d.idle();
    }
}

#[test]
fn a_slot_gap_does_not_let_a_transition_wrap_onto_the_display() {
    let (mut d, start) = Display::prepared();
    let target = transition(&start, 2, 1);
    d.show(Some(&target), &[]);
    let _active = d.jobs.try_recv().unwrap();
    let first = d.offer(0, false);
    d.show(Some(&target), &[Slot::new(0)]);
    assert_eq!(first.try_recv(), Ok(Release::Step));
    // Simulate a gap after the window check. The draw after slot 2
    // would overwrite slot 0 before the layer finishes exchanging it.
    let offered = d.offer(2, false);
    d.graphics
        .update(VISIT, Some(&target), d.now, |slot| {
            assert_eq!(slot, Slot::new(2));
            assert_eq!(offered.try_recv(), Err(TryRecvError::Empty));
            Ok(())
        })
        .unwrap();
    assert_eq!(offered.try_recv(), Ok(Release::Shown));
}

#[test]
fn an_incomplete_animation_cannot_leave_the_layer_on_an_intermediate_surface() {
    let (mut d, start) = Display::prepared();
    let target = transition(&start, 1, 1);
    d.show(Some(&target), &[]);
    let job = d.jobs.try_recv().unwrap();
    let first = d.offer(0, false);
    assert!(!d.show(Some(&target), &[Slot::new(0)]).0);
    assert_eq!(first.try_recv(), Ok(Release::Step));
    assert!(!job.cancelled());
    // A premature completion must immediately display the complete
    // endpoint on the retained canvas even with no other events pending.
    d.done();
    assert_eq!(d.show(Some(&target), &[None]), (true, None));
    assert!(d.graphics.session.is_none());
    assert_eq!(d.graphics.status.phase, Some("unavailable"));
}

#[test]
fn an_overlay_cancels_the_animation_even_if_the_page_returns_before_done() {
    let (mut d, start) = Display::prepared();
    let target = transition(&start, 1, 1);
    d.show(Some(&target), &[]);
    let job = d.jobs.try_recv().unwrap();
    let first = d.offer(0, false);
    d.show(Some(&target), &[Slot::new(0)]);
    assert_eq!(first.try_recv(), Ok(Release::Step));
    let (shown, wake) = d.show(None, &[None]);
    assert!(shown && wake.is_some() && job.cancelled());
    let late = d.offer(1, true);
    assert!(d.show(Some(&target), &[None]).0);
    assert_eq!(late.try_recv(), Ok(Release::Skipped));
    d.done();
    assert_eq!(d.show(Some(&target), &[None]), (true, None));
    d.idle();
}

#[test]
fn rapid_keys_skip_stale_transitions_and_keep_only_the_latest_endpoint() {
    let (mut d, start) = Display::prepared();
    let one = transition(&start, 1, 1);
    let two = transition(&one, 1, 2);
    let three = transition(&two, 1, 3);
    d.show(Some(&one), &[]);
    let first = d.jobs.try_recv().unwrap();
    let late = d.offer(0, false);
    assert!(d.show(Some(&two), &[None]).0);
    assert_eq!(late.try_recv(), Ok(Release::Skipped));
    assert!(first.cancelled());
    assert!(d.show(Some(&three), &[None]).0);
    d.idle();
    d.done();
    assert!(d.show(Some(&three), &[None]).0);
    let latest = d.jobs.try_recv().unwrap();
    assert_eq!(latest.target, three);
    assert!(latest.motion.is_none());
    d.done();
    assert_eq!(d.show(Some(&three), &[None]), (true, None));
    assert_eq!(d.graphics.status.cancelled, 1);
    assert_eq!(d.graphics.status.motion, 0);
    d.idle();
}

#[test]
fn video_drops_frames_within_a_clip_but_never_shows_one_after_stop_or_replay() {
    let mut d = Display::new();
    let first = movie(&page());
    let second = movie(&first);
    let third = movie(&second);
    let other = movie(&next(&third, b"LWX1"));
    for frame in [&first, &second, &third] {
        assert!(!d.show(Some(frame), &[]).0);
    }
    let initial = d.jobs.try_recv().unwrap();
    assert_eq!(initial.target, first);
    d.idle();
    let reply = d.offer(0, true);
    assert!(!d.show(Some(&third), &[Slot::new(0)]).0);
    assert_eq!(reply.try_recv(), Ok(Release::Shown));
    d.done();
    d.show(Some(&third), &[]);
    let last = d.jobs.try_recv().unwrap();
    assert_eq!(last.target, third);
    let late = d.offer(1, true);
    assert!(!d.show(Some(&other), &[None]).0);
    assert!(last.cancelled());
    assert_eq!(late.try_recv(), Ok(Release::Skipped));

    d.done();
    d.show(Some(&other), &[]);
    assert_eq!(d.jobs.try_recv().unwrap().target, other);
    let reply = d.offer(2, true);
    assert!(d.show(Some(&other), &[Slot::new(2)]).0);
    assert_eq!(reply.try_recv(), Ok(Release::Shown));
    d.done();
    assert_eq!(d.show(Some(&other), &[]), (true, None));
    assert_eq!(d.graphics.status.video, 2);
    assert_eq!(d.graphics.status.cancelled, 1);
    let restored = next(&other, b"LWX1");
    assert!(d.show(Some(&restored), &[None]).0);
    assert_eq!(d.jobs.try_recv().unwrap().target, restored);
}

#[test]
fn slow_motion_yields_to_the_page_and_only_a_dead_worker_is_retired() {
    let (mut d, start) = Display::prepared();
    let target = transition(&start, 1, 2);
    d.show(Some(&target), &[]);
    let job = d.jobs.try_recv().unwrap();
    d.now = job.start + STALL - Duration::from_nanos(1);
    assert!(!d.show(Some(&target), &[]).0);
    let late = d.offer(0, true);
    d.now = job.start + STALL;
    assert_eq!(d.show(Some(&target), &[None]), (true, Some(job.deadline)));
    assert!(job.cancelled() && d.graphics.session.is_some());
    assert_eq!(late.try_recv(), Ok(Release::Skipped));
    let late = d.offer(1, true);
    d.now = job.deadline;
    assert_eq!(d.show(Some(&target), &[None]), (true, None));
    assert!(d.graphics.session.is_none());
    assert_eq!(late.try_recv(), Err(TryRecvError::Disconnected));
    assert_eq!(d.show(Some(&movie(&target)), &[None]), (false, None));
}

#[test]
fn disconnected_worker_unsolicited_slot_and_lost_reply_release_the_layer() {
    let film = movie(&page());
    let mut d = Display::new();
    let unsolicited = d.offer(0, true);
    assert_eq!(d.show(Some(&film), &[None]), (false, None));
    assert_eq!(unsolicited.try_recv(), Err(TryRecvError::Disconnected));

    let mut d = Display::new();
    d.show(Some(&film), &[]);
    drop(d.offer(1, true));
    assert_eq!(d.show(Some(&film), &[Slot::new(1), None]), (false, None));
    assert!(d.graphics.session.is_none());

    let mut d = Display::new();
    d.show(Some(&film), &[]);
    drop(d.reports);
    let mut calls = Vec::new();
    let result = d
        .graphics
        .update(VISIT, Some(&film), d.now, |slot| {
            calls.push(slot);
            Ok(())
        })
        .unwrap();
    assert_eq!(calls, [None]);
    assert_eq!(result, (false, None));
    assert!(d.graphics.session.is_none());
}

#[test]
fn a_refused_swap_never_acknowledges_the_slot_or_the_video() {
    let mut d = Display::new();
    let film = movie(&page());
    d.show(Some(&film), &[]);
    let reply = d.offer(2, true);
    let mut calls = Vec::new();
    let result = d
        .graphics
        .update(VISIT, Some(&film), d.now, |slot| {
            calls.push(slot);
            if slot.is_some() {
                return Err(Error::other("swap refused"));
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(result, (false, None));
    assert_eq!(calls, [Slot::new(2), None]);
    assert_eq!(reply.try_recv(), Err(TryRecvError::Disconnected));
    assert!(d.graphics.session.is_none());
}

#[test]
fn a_stale_video_offer_cannot_replace_a_good_surface_or_flash_the_page() {
    let mut d = Display::new();
    let first = movie(&page());
    let stale = movie(&first);
    let latest = movie(&stale);
    d.show(Some(&first), &[]);
    assert_eq!(d.jobs.try_recv().unwrap().target, first);
    let first_reply = d.offer(0, true);
    assert!(d.show(Some(&first), &[Slot::new(0)]).0);
    assert_eq!(first_reply.try_recv(), Ok(Release::Shown));
    d.done();
    assert_eq!(d.show(Some(&first), &[]), (true, None));

    d.show(Some(&stale), &[]);
    let delayed = d.jobs.try_recv().unwrap();
    assert_eq!(delayed.target, stale);
    d.now = delayed.start + STALL + Duration::from_millis(1);
    assert!(d.now < delayed.deadline);
    // An even newer picture arrives while EGL is delayed. Keep the
    // currently scanned slot while discarding the late completion.
    assert!(!d.show(Some(&latest), &[]).0);
    let late = d.offer(1, true);
    assert!(!d.show(Some(&latest), &[]).0);
    assert!(delayed.cancelled());
    assert_eq!(late.try_recv(), Ok(Release::Skipped));
    assert_eq!(d.graphics.status.video, 1);
    d.idle();

    d.done();
    assert!(!d.show(Some(&latest), &[]).0);
    let still = d.jobs.try_recv().unwrap();
    assert_eq!(still.target, latest);
    // A paused source has nothing newer to offer. Its current frame
    // must be allowed to finish, even after an equally long delay.
    d.now = still.start + STALL + Duration::from_millis(1);
    let reply = d.offer(2, true);
    assert!(d.show(Some(&latest), &[Slot::new(2)]).0);
    assert_eq!(reply.try_recv(), Ok(Release::Shown));
    d.done();
    assert_eq!(d.show(Some(&latest), &[]), (true, None));
    assert_eq!(d.graphics.status.video, 2);
    d.idle();
}

#[test]
fn a_slow_movie_exchanges_the_scanned_slot_before_the_renderer_wraps() {
    let mut d = Display::new();
    let first = movie(&page());
    d.show(Some(&first), &[]);
    assert_eq!(d.jobs.try_recv().unwrap().target, first);
    let shown = d.offer(2, true);
    assert!(d.show(Some(&first), &[Slot::new(2)]).0);
    assert_eq!(shown.try_recv(), Ok(Release::Shown));
    d.done();
    let mut current = movie(&first);
    d.show(Some(&current), &[]);
    for slot in [0, 1] {
        let job = d.jobs.try_recv().unwrap();
        assert_eq!(job.target, current);
        d.now = job.start + STALL;
        current = movie(&current);
        let late = d.offer(slot, true);
        let mut swaps = Vec::new();
        let result = d
            .graphics
            .update(VISIT, Some(&current), d.now, |place| {
                // The producer may start drawing into the next buffer as
                // soon as it receives the acknowledgement.
                assert_eq!(late.try_recv(), Err(TryRecvError::Empty));
                swaps.push(place);
                Ok(())
            })
            .unwrap();
        assert!(!result.0);
        if slot == 0 {
            assert!(job.cancelled());
            assert!(swaps.is_empty());
        } else {
            assert!(!job.cancelled());
            assert_eq!(swaps, [Slot::new(slot)]);
        }
        assert_eq!(
            late.try_recv(),
            Ok(if slot == 1 {
                Release::Shown
            } else {
                Release::Skipped
            })
        );
        d.done();
        assert!(!d.show(Some(&current), &[]).0);
    }
    assert_eq!(d.jobs.try_recv().unwrap().target, current);
    let recovered = d.offer(2, true);
    assert!(d.show(Some(&current), &[Slot::new(2)]).0);
    assert_eq!(recovered.try_recv(), Ok(Release::Shown));
    d.done();
    assert_eq!(d.show(Some(&current), &[]), (true, None));
    assert_eq!(d.graphics.status.video, 3);
    assert_eq!(d.graphics.status.cancelled, 1);
    d.idle();
}

#[test]
fn continuous_input_cannot_starve_a_slow_renderer_or_revive_a_previous_clip() {
    let mut d = Display::new();
    let mut latest = movie(&page());
    d.show(Some(&latest), &[]);
    for i in 0..9 {
        let job = d.jobs.try_recv().unwrap();
        assert_eq!(job.target, latest);
        for tick in 1..=12 {
            d.now = job.start + Duration::from_millis(33 * tick);
            latest = movie(&latest);
            assert_eq!(d.show(Some(&latest), &[]), (false, Some(job.deadline)));
        }
        d.now = job.start + Duration::from_millis(400);
        let slot = i % 3;
        let completion = d.offer(slot, true);
        let shown = i % 2 == 0;
        if shown {
            assert!(!d.show(Some(&latest), &[Slot::new(slot)]).0);
        } else {
            assert!(!d.show(Some(&latest), &[]).0);
        }
        assert_eq!(
            completion.try_recv(),
            Ok(if shown {
                Release::Shown
            } else {
                Release::Skipped
            })
        );
        assert_eq!(job.cancelled(), !shown);
        d.done();
        d.show(Some(&latest), &[]);
    }
    assert_eq!(d.graphics.status.video, 5);
    assert_eq!(d.graphics.status.cancelled, 4);
    let old = d.jobs.try_recv().unwrap();
    let replay = movie(&next(&latest, b"LWX1"));
    d.now = old.start + STALL;
    let late = d.offer(0, true);
    d.show(Some(&replay), &[None]);
    assert!(old.cancelled());
    assert_eq!(late.try_recv(), Ok(Release::Skipped));
    d.done();
    d.show(Some(&replay), &[]);
    assert_eq!(d.jobs.try_recv().unwrap().target, replay);
}

#[test]
fn a_late_tv_overlay_cannot_return_after_dismissal() {
    for i in 0..2 {
        let mut d = Display::new();
        let film = movie(&page());
        let overlay = || {
            Arc::new(Overlay {
                area: (12, 12, 1, 1),
                pixels: vec![0x80000080],
            })
        };
        // Keep the other TV overlay throughout. Hiding either must be
        // detected even when the controls as a whole remain nonempty.
        d.graphics.controls.0[1 - i] = Some(overlay());
        d.show(Some(&film), &[]);
        d.jobs.try_recv().unwrap();
        let ready = d.offer(0, true);
        assert!(d.show(Some(&film), &[Slot::new(0)]).0);
        assert_eq!(ready.try_recv(), Ok(Release::Shown));
        d.done();

        d.graphics.controls.0[i] = Some(overlay());
        d.show(Some(&film), &[]);
        let pending = d.jobs.try_recv().unwrap();
        // Changing the animation must not starve a slow renderer.
        d.graphics.controls.0[i] = Some(overlay());
        d.show(Some(&film), &[]);
        assert!(!pending.cancelled());

        d.graphics.controls.0[i] = None;
        let late = d.offer(1, true);
        assert!(d.show(Some(&film), &[]).0);
        assert!(pending.cancelled());
        assert_eq!(late.try_recv(), Ok(Release::Skipped));
        d.done();
        assert_eq!(d.show(Some(&film), &[]), (true, None));
        assert_eq!(d.graphics.status.video, 1);
        assert_eq!(d.graphics.status.cancelled, 1);
        d.idle();
    }
}
