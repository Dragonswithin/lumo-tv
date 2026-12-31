// SPDX-License-Identifier: GPL-2.0-or-later
//! Channel and geometry tests, with no EGL library or screen required.
use super::*;
use crate::graphics::Release;
use lumo_line::graphics::{FRAME, OFFSET};
use std::sync::mpsc::TryRecvError;
use std::thread;

fn output(reports: SyncSender<Report>) -> Output {
    Output {
        reports,
        wake: std::sync::Arc::new(|| {}),
    }
}

#[test]
fn queued_reports_wake_the_tv_after_the_data_is_ready() {
    let (reports, incoming) = sync_channel(1);
    let (bell, wake) = sync_channel(1);
    let sender = Output {
        reports,
        wake: std::sync::Arc::new(move || bell.try_send(()).unwrap()),
    };
    sender.send(Report::Done).unwrap();
    wake.try_recv().unwrap();
    assert!(matches!(incoming.try_recv(), Ok(Report::Done)));
    drop(incoming);
    assert!(sender.send(Report::Done).is_err());
    assert!(wake.try_recv().is_err());
}

fn channels() -> (UnixStream, UnixStream) {
    let (local, peer) = UnixStream::pair().unwrap();
    for channel in [&local, &peer] {
        channel.set_read_timeout(Some(LIMIT)).unwrap();
        channel.set_write_timeout(Some(LIMIT)).unwrap();
    }
    (local, peer)
}

#[test]
fn four_swaps_must_refresh_every_slot_in_order_and_at_the_right_pitch() {
    for (slots, corrupt, accepted) in [
        ([2, 0, 1, 2], None, 4),
        ([1, 2, 0, 1], None, 4),
        ([0, 1, 2, 0], Some(3), 3),
        ([1, 2, 0, 1], Some(0), 0),
        ([0, 1, 1, 2], None, 2),
        ([0, 2, 1, 0], None, 1),
        ([3, 0, 1, 2], None, 0),
    ] {
        let (mut peer, socket) = channels();
        let (mut wire, mut drawer) = channels();
        peer.write_all(&slots).unwrap();
        let mut flips = Flips {
            socket,
            previous: None,
        };
        let mut calls = 0;
        let ok = flips.qualify(&mut wire, |at| {
            let pass = calls / 4;
            let quadrant = calls % 4;
            let start = OFFSET + u32::from(slots[pass]) * FRAME;
            let column = [480, 1440, 480, 1440][quadrant];
            let row = [270, 270, 810, 810][quadrant];
            assert_eq!(u64::from(start + 4 * (column + 1920 * row)), at);
            calls += 1;
            let index = if corrupt == Some(pass) {
                (pass + 1) % 4
            } else {
                pass
            };
            Ok([0xffff0000, 0xff00ff00, 0xff0000ff, 0xffffffff][(index + quadrant) % 4])
        });
        assert_eq!(ok.is_ok(), accepted == 4);
        flips.socket.shutdown(std::net::Shutdown::Write).unwrap();
        let mut replies = vec![];
        peer.read_to_end(&mut replies).unwrap();
        assert_eq!(replies, vec![0; accepted]);
        drop(wire);
        replies.clear();
        drawer.read_to_end(&mut replies).unwrap();
        assert_eq!(replies, vec![b'Q'; accepted]);
    }
}

#[test]
fn a_swap_does_not_authorize_a_second_draw_before_inspection() {
    let (mut adapter, socket) = channels();
    let (mut wire, mut drawer) = channels();
    let mut flips = Flips {
        socket,
        previous: None,
    };
    // A driver may queue the next swap while its callback waits on
    // another thread. Model both readers with all callbacks queued.
    adapter.write_all(&[2, 0, 1, 2]).unwrap();
    adapter.set_nonblocking(true).unwrap();
    drawer.set_nonblocking(true).unwrap();
    let mut count = 0;
    flips
        .qualify(&mut wire, |_| {
            let pass = count / 4;
            if pass > 0 && count % 4 == 0 {
                assert_eq!(byte(&mut adapter)?, 0);
                assert_eq!(byte(&mut drawer)?, b'Q');
            }
            for stream in [&mut adapter, &mut drawer] {
                assert_eq!(byte(stream).unwrap_err().kind(), io::ErrorKind::WouldBlock);
            }
            let color = [0xffff0000, 0xff00ff00, 0xff0000ff, 0xffffffff][(pass + count) % 4];
            count += 1;
            Ok(color)
        })
        .unwrap();
    assert_eq!(count, 16);
    assert_eq!(byte(&mut adapter).unwrap(), 0);
    assert_eq!(byte(&mut drawer).unwrap(), b'Q');
}

#[test]
fn graphics_ready_and_flip_can_arrive_in_either_order() {
    for early in [false, true] {
        let (mut wire, mut peer) = channels();
        let (mut adapter, socket) = channels();
        let mut flips = Flips {
            socket,
            previous: None,
        };
        let (output, reports) = sync_channel(1);
        let sender = self::output(output);
        let task = thread::spawn(move || present(&mut wire, &mut flips, &sender, true, None));
        if early {
            peer.write_all(b"K").unwrap();
        }
        adapter.write_all(&[2]).unwrap();
        let Report::Offer(slot, last, receipt, None) = reports.recv_timeout(LIMIT).unwrap() else {
            panic!("missing slot")
        };
        assert!(last && slot == Slot::new(2).unwrap());
        adapter.set_nonblocking(true).unwrap();
        assert_eq!(
            byte(&mut adapter).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        adapter.set_nonblocking(false).unwrap();
        receipt.send(Release::Shown).unwrap();
        assert_eq!(byte(&mut adapter).unwrap(), 0);
        if !early {
            peer.write_all(b"K").unwrap();
        }
        assert_eq!(task.join().unwrap().unwrap(), Release::Shown);
    }
}

#[test]
fn the_remainder_of_the_damage_is_uploaded_exactly_once() {
    let boxes = (0..4)
        .flat_map(|x| {
            (0..4).flat_map(move |y| {
                (1..=4 - x).flat_map(move |w| (1..=4 - y).map(move |h| (x, y, w, h)))
            })
        })
        .collect::<Vec<_>>();
    for &dirty in &boxes {
        for &moving in &boxes {
            let parts = outside(dirty, moving);
            assert!(parts.len() <= 4);
            for x in 0..4 {
                for y in 0..4 {
                    let contains =
                        |&(l, t, w, h): &Bounds| (l..l + w).contains(&x) && (t..t + h).contains(&y);
                    let count = parts.iter().copied().filter(contains).count();
                    assert_eq!(count, usize::from(contains(&dirty) && !contains(&moving)));
                }
            }
        }
    }
}

#[test]
fn a_partial_upload_preserves_little_endian_rows_across_bands_and_batches() {
    let (mut wire, mut peer) = channels();
    let byte_count = WIDTH * HEIGHT * 4;
    let mut image = vec![0; 4 + byte_count];
    image[..4].copy_from_slice(lumo_line::web::MAGIC);
    for (i, pixel) in image[4..].as_chunks_mut::<4>().0.iter_mut().enumerate() {
        pixel.copy_from_slice(&((i as u32) | 0xff00_0000).to_le_bytes());
    }
    let frame = Frame::read(&image[..]).unwrap();
    let part = (3, 15, 1917, 137);
    let task = thread::spawn(move || upload(&mut wire, &frame, 2, part, (-400, 0)));
    let mut bytes = [0; 32];
    peer.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes[..4], *b"LGP1");
    let words = bytes[4..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&w| i32::from_le_bytes(w))
        .collect::<Vec<_>>();
    assert_eq!(words, [2, 3, 15, 1917, 137, -400, 0]);
    let mut row = vec![0; part.2 * 4];
    for y in part.1..part.1 + part.3 {
        peer.read_exact(&mut row).unwrap();
        let start = 4 + 4 * (WIDTH * y + part.0);
        assert_eq!(row, image[start..start + row.len()]);
    }
    peer.write_all(b"K").unwrap();
    task.join().unwrap().unwrap();
}

#[test]
fn progress_is_monotone_and_bounded_even_when_frames_are_missed() {
    let mut previous = 0;
    for ms in 0..=200 {
        let value = progress(Duration::from_millis(ms));
        assert!((previous..=ONE).contains(&value));
        assert_eq!(value == ONE, ms >= 150);
        previous = value;
    }
    assert_eq!(progress(Duration::MAX), ONE);
}

#[test]
fn an_idle_renderer_must_be_silent_on_both_channels() {
    for stray_flip in [false, true] {
        let (wire, mut peer) = channels();
        let (socket, mut adapter) = channels();
        let flips = Flips {
            socket,
            previous: None,
        };
        connected(&wire, &flips).unwrap();
        if stray_flip {
            adapter.write_all(&[1]).unwrap();
        } else {
            peer.write_all(b"K").unwrap();
        }
        assert!(connected(&wire, &flips).is_err());
    }
}

#[test]
fn an_idle_renderer_disconnect_ends_the_worker_without_another_job() {
    for lost_adapter in [false, true] {
        let (mut wire, mut peer) = channels();
        let (socket, adapter) = channels();
        let mut flips = Flips {
            socket,
            previous: None,
        };
        let (jobs, input) = sync_channel(1);
        let (output, reports) = sync_channel(1);
        peer.write_all(b"R").unwrap();
        let task =
            thread::spawn(move || serve(&mut wire, &mut flips, input, self::output(output), false));
        // The other half of the protocol stays open. A paused movie
        // might never send another job to expose the lost connection.
        if lost_adapter {
            adapter.shutdown(std::net::Shutdown::Write).unwrap();
        } else {
            peer.shutdown(std::net::Shutdown::Write).unwrap();
        }
        let disconnected = reports.recv_timeout(LIMIT * 2);
        // Always release the job queue before joining, even if a future
        // change makes serve block on new jobs again.
        drop(jobs);
        let result = task.join().unwrap();
        assert!(matches!(disconnected, Err(RecvTimeoutError::Disconnected)));
        assert!(result.is_err());
    }
}

#[test]
fn decoded_frames_keep_their_matrix_range_planes_and_aspect_on_the_wire() {
    use lumo_line::web::{MAGIC, Message};
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    let (mut wire, mut peer) = channels();
    let (socket, mut adapter) = channels();
    let mut flips = Flips {
        socket,
        previous: None,
    };
    let (jobs, input) = sync_channel::<Job>(1);
    let (output, reports) = sync_channel(1);
    let mut previous = Frame::read(MAGIC.as_slice().chain(io::repeat(0))).unwrap();
    peer.write_all(b"R").unwrap();
    let task =
        thread::spawn(move || serve(&mut wire, &mut flips, input, self::output(output), false));
    // The same samples have different meanings in each range and matrix.
    // All eight luma samples precede two Cb and then two Cr samples.
    let planes = [16, 40, 80, 100, 120, 160, 200, 235, 17, 128, 96, 240];
    for (full, sd, operation, index) in [(0, 1, 6, 0), (0, 0, 7, 1), (1, 1, 8, 2), (1, 0, 9, 0)] {
        let mut bytes = b"LWV1\x04\0\x02\0".to_vec();
        bytes.extend([full, sd]);
        bytes.extend(planes);
        let Message::Picture(frame) = Message::following(&bytes[..], Some(&previous)).unwrap()
        else {
            panic!("expected a decoded picture")
        };
        let start = Instant::now();
        let job = || Job {
            target: frame.clone(),
            controls: Controls::default(),
            motion: None,
            cancel: Default::default(),
            start,
            deadline: start + LIMIT,
        };
        // A cancelled upload cannot prime the renderer for a repeat or
        // consume a slot. The same target must still send its planes.
        let stale = job();
        stale.cancel.store(true, Ordering::Release);
        jobs.try_send(stale).unwrap();
        assert!(matches!(reports.recv_timeout(LIMIT), Ok(Report::Done)));
        jobs.try_send(job()).unwrap();
        let mut command = [0; 32];
        peer.read_exact(&mut command).unwrap();
        assert_eq!(command, header(operation, (0, 60, 1920, 960), (4, 2)));
        let mut pixels = [0; 12];
        peer.read_exact(&mut pixels).unwrap();
        assert_eq!(pixels, planes);
        adapter.write_all(&[index]).unwrap();
        let Report::Offer(slot, true, reply, None) = reports.recv_timeout(LIMIT).unwrap() else {
            panic!("expected one complete video frame")
        };
        assert_eq!(Some(slot), Slot::new(index));
        reply.send(Release::Shown).unwrap();
        assert_eq!(byte(&mut adapter).unwrap(), 0);
        peer.write_all(b"K").unwrap();
        assert!(matches!(reports.recv_timeout(LIMIT), Ok(Report::Done)));
        previous = frame;
    }
    drop(jobs);
    task.join().unwrap().unwrap();
}

#[test]
fn advance_waits_for_the_draw_reply_and_only_the_new_job_reports_done() {
    use lumo_line::web::MAGIC;
    let page = Frame::read(MAGIC.as_slice().chain(io::repeat(0))).unwrap();
    let first = next(&page, b"LWV1\x02\0\x02\0\0\0\x10\x20\x30\x40\x80\x80");
    let second = next(&first, b"LWV1\x02\0\x02\0\0\0\x50\x60\x70\x80\x80\x80");
    for (bad_reply, cancelled) in [(false, false), (true, false), (false, true)] {
        let (mut wire, mut peer) = channels();
        let (socket, mut adapter) = channels();
        let mut flips = Flips {
            socket,
            previous: Slot::new(0),
        };
        let (jobs, input) = sync_channel(1);
        let (output, reports) = sync_channel(1);
        peer.write_all(b"R").unwrap();
        let task =
            thread::spawn(move || serve(&mut wire, &mut flips, input, self::output(output), false));
        let offer = |peer: &mut UnixStream, adapter: &mut UnixStream, frame: &Frame, index| {
            command(peer, header(7, (420, 0, 1080, 1080), (2, 2)));
            let mut planes = [0; 6];
            peer.read_exact(&mut planes).unwrap();
            assert_eq!(planes, frame.video().unwrap().planes.as_ref());
            adapter.write_all(&[index]).unwrap();
            let Report::Offer(slot, true, grant, None) = reports.recv_timeout(LIMIT).unwrap()
            else {
                panic!("old completion retired the reserved job")
            };
            assert_eq!(Some(slot), Slot::new(index));
            grant
        };
        jobs.try_send(plain(&first)).unwrap();
        let grant = offer(&mut peer, &mut adapter, &first, 1);
        let reserved = plain(&second);
        jobs.try_send(reserved.clone()).unwrap();
        grant.send(Release::Advance).unwrap();
        assert_eq!(byte(&mut adapter).unwrap(), 0);
        if cancelled {
            reserved
                .cancel
                .store(true, std::sync::atomic::Ordering::Release);
        }
        peer.write_all(if bad_reply { b"?" } else { b"K" }).unwrap();
        if !bad_reply {
            if !cancelled {
                let last = offer(&mut peer, &mut adapter, &second, 2);
                last.send(Release::Shown).unwrap();
                assert_eq!(byte(&mut adapter).unwrap(), 0);
                peer.write_all(b"K").unwrap();
            }
            assert!(matches!(reports.recv_timeout(LIMIT), Ok(Report::Done)));
        }
        drop(jobs);
        assert_eq!(task.join().unwrap().is_err(), bad_reply);
        assert!(matches!(
            reports.try_recv(),
            Err(TryRecvError::Disconnected)
        ));
        let mut extra = Vec::new();
        peer.read_to_end(&mut extra).unwrap();
        assert!(extra.is_empty());
    }
}

#[test]
fn a_program_says_that_it_can_turn_pictures_before_it_gets_one() {
    for knows in [true, false] {
        let (mut wire, mut peer) = channels();
        let (socket, _adapter) = channels();
        let mut flips = Flips {
            socket,
            previous: None,
        };
        let (jobs, input) = sync_channel(1);
        let (output, reports) = sync_channel(1);
        peer.write_all(b"R").unwrap();
        let task =
            thread::spawn(move || serve(&mut wire, &mut flips, input, self::output(output), true));
        command(&mut peer, header(10, EMPTY, (2, 0)));
        if knows {
            peer.write_all(b"K").unwrap();
            assert!(matches!(reports.recv_timeout(LIMIT), Ok(Report::Turns)));
        } else {
            // An older one ends here.
            drop(peer);
            assert!(reports.recv_timeout(LIMIT).is_err());
        }
        drop(jobs);
        assert_eq!(task.join().unwrap().is_ok(), knows);
    }
}

#[test]
fn moving_the_pointer_leaves_the_native_control_strip_in_place() {
    let (mut wire, mut peer) = channels();
    let mut set = Controls::default();
    let before = set.clone();
    let part = |y| {
        Arc::new(crate::graphics::Overlay {
            area: (100, y, 1, 1),
            pixels: vec![0x80ffc000],
        })
    };
    set.0[2] = Some(part(900));
    set.0[3] = Some(part(200));
    peer.write_all(b"KK").unwrap();
    overlays(&mut wire, &before, &set).unwrap();
    let read = |peer: &mut UnixStream, i, y| {
        command(peer, header(10, (100, y, 1, 1), (i, 0)));
        let mut bytes = [0; 4];
        peer.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, [0, 192, 255, 128]);
    };
    read(&mut peer, 2, 900);
    read(&mut peer, 3, 200);
    let mut moved = set.clone();
    moved.0[3] = Some(part(300));
    peer.write_all(b"K").unwrap();
    overlays(&mut wire, &set, &moved).unwrap();
    read(&mut peer, 3, 300);
    peer.write_all(b"KK").unwrap();
    overlays(&mut wire, &moved, &before).unwrap();
    command(&mut peer, header(10, EMPTY, (2, 0)));
    command(&mut peer, header(10, EMPTY, (3, 0)));
}

#[test]
fn local_draw_owns_its_matrix_fit_and_turn_and_redraw_reuses_the_same_texture() {
    let (mut wire, mut peer) = channels();
    let (socket, mut adapter) = channels();
    let mut flips = Flips {
        socket,
        previous: None,
    };
    let (jobs, input) = sync_channel(1);
    let (output, reports) = sync_channel(1);
    peer.write_all(b"R").unwrap();
    let task =
        thread::spawn(move || serve(&mut wire, &mut flips, input, self::output(output), false));
    let mut index = 0;
    for angle in [0, 90, 180, 270] {
        for (format, full_range, sd) in [
            (0, false, true),
            (1, false, false),
            (2, true, true),
            (3, true, false),
        ] {
            let frame = crate::graphics::PlainFrame {
                serial: 55,
                width: 4,
                height: 2,
                visible: (1920, 1080),
                clockwise: angle,
                full_range,
                sd,
                pixels: (0..12).collect(),
            }
            .into_frame(None)
            .unwrap();
            let op = 16 + i32::from(angle / 90) * 4 + format;
            let area = if angle % 180 == 0 {
                FULL
            } else {
                (656, 0, 608, 1080)
            };
            for repeat in [false, true] {
                jobs.try_send(plain(&frame)).unwrap();
                if repeat {
                    command(&mut peer, header(11, EMPTY, (0, 0)));
                } else {
                    command(&mut peer, header(op, area, (4, 2)));
                    let mut data = [0; 12];
                    peer.read_exact(&mut data).unwrap();
                    assert_eq!(&data, frame.video().unwrap().planes.as_ref());
                    peer.write_all(b"U").unwrap();
                }
                adapter.write_all(&[index]).unwrap();
                let Report::Offer(slot, true, grant, Some(timing)) =
                    reports.recv_timeout(LIMIT).unwrap()
                else {
                    panic!("missing timed local video draw");
                };
                assert_eq!(Some(slot), Slot::new(index));
                assert_eq!(timing.upload.is_some(), !repeat);
                grant.send(Release::Shown).unwrap();
                assert_eq!(byte(&mut adapter).unwrap(), 0);
                peer.write_all(b"K").unwrap();
                assert!(matches!(reports.recv_timeout(LIMIT), Ok(Report::Done)));
                index = (index + 1) % 3;
            }
        }
    }
    drop(jobs);
    task.join().unwrap().unwrap();
}

fn plain(target: &Frame) -> Job {
    let start = std::time::Instant::now();
    Job {
        target: target.clone(),
        controls: Controls::default(),
        motion: None,
        cancel: Default::default(),
        start,
        deadline: start + LIMIT,
    }
}

fn next(previous: &Frame, bytes: &[u8]) -> Frame {
    use lumo_line::web::Message;
    let Message::Picture(frame) = Message::following(bytes, Some(previous)).unwrap() else {
        panic!("expected picture")
    };
    frame
}

fn command(peer: &mut UnixStream, expected: [u8; 32]) {
    let mut data = [0; 32];
    peer.read_exact(&mut data).unwrap();
    assert_eq!(data, expected);
}

#[test]
fn a_fade_cannot_advance_even_on_its_final_frame() {
    use lumo_line::web::MAGIC;
    let (mut wire, mut peer) = channels();
    let (socket, mut adapter) = channels();
    let mut flips = Flips {
        socket,
        previous: None,
    };
    let (jobs, input) = sync_channel(1);
    let (output, reports) = sync_channel(1);
    let page = Frame::read(MAGIC.as_slice().chain(io::repeat(0))).unwrap();
    peer.write_all(b"R").unwrap();
    let task =
        thread::spawn(move || serve(&mut wire, &mut flips, input, self::output(output), false));
    jobs.try_send(plain(&page)).unwrap();
    command(&mut peer, header(1, FULL, (0, 0)));
    let n = (WIDTH * HEIGHT * 4) as u64;
    assert_eq!(io::copy(&mut (&peer).take(n), &mut io::sink()).unwrap(), n);
    peer.write_all(b"K").unwrap();
    assert!(matches!(reports.recv_timeout(LIMIT), Ok(Report::Done)));
    let endpoint = next(
        &page,
        b"LWM1\0\0\0\0\x01\0\x01\0\0\0\0\0LWR1\0\0\0\0\x01\0\x01\0abcd",
    );
    let mut fade = plain(&endpoint);
    fade.motion = endpoint.movement_from(&page);
    fade.start -= Duration::from_millis(150);
    jobs.try_send(fade).unwrap();
    command(&mut peer, header(3, (0, 0, 1, 1), (0, 0)));
    let mut pixel = [0; 4];
    peer.read_exact(&mut pixel).unwrap();
    peer.write_all(b"K").unwrap();
    command(&mut peer, header(4, EMPTY, (ONE, 0)));
    adapter.write_all(&[1]).unwrap();
    let Report::Offer(_, true, grant, None) = reports.recv_timeout(LIMIT).unwrap() else {
        panic!("missing fade endpoint")
    };
    grant.send(Release::Advance).unwrap();
    assert_eq!(byte(&mut adapter).unwrap(), 0);
    peer.write_all(b"K").unwrap();
    drop(jobs);
    assert!(task.join().unwrap().is_err());
    assert!(matches!(
        reports.try_recv(),
        Err(TryRecvError::Disconnected)
    ));
}

#[test]
fn player_bands_stage_once_across_repeats_declined_flips_and_movie_changes() {
    use crate::graphics::Overlay;
    use lumo_line::web::MAGIC;
    use std::time::Instant;

    let (mut wire, mut peer) = channels();
    let (socket, mut adapter) = channels();
    let mut flips = Flips {
        socket,
        previous: None,
    };
    let (jobs, input) = sync_channel(1);
    let (output, reports) = sync_channel(1);
    let page = Frame::read(MAGIC.as_slice().chain(io::repeat(0))).unwrap();
    peer.write_all(b"R").unwrap();
    let task =
        thread::spawn(move || serve(&mut wire, &mut flips, input, self::output(output), false));
    // The trusted volume overlay overlaps the bottom band. It has its
    // own command and keeps its straight alpha when app controls change.
    let area = (30, 1079, 1, 1);
    let volume = Arc::new(Overlay {
        area,
        pixels: vec![0x80ff_4800],
    });
    let trusted = |peer: &mut UnixStream| {
        command(peer, header(10, area, (1, 0)));
        let mut pixel = [0; 4];
        peer.read_exact(&mut pixel).unwrap();
        assert_eq!(pixel, [0, 72, 255, 128]);
        peer.write_all(b"K").unwrap();
    };
    let submit = |target: &Frame, cancelled| {
        let start = Instant::now();
        jobs.try_send(Job {
            target: target.clone(),
            controls: Controls([None, target.video().map(|_| volume.clone()), None, None]),
            motion: None,
            cancel: Arc::new(std::sync::atomic::AtomicBool::new(cancelled)),
            start,
            deadline: start + LIMIT,
        })
        .unwrap();
    };
    let done = || assert!(matches!(reports.recv_timeout(LIMIT), Ok(Report::Done)));
    let bands = |peer: &mut UnixStream, frame: &Frame| {
        let app = frame.app_controls();
        let size = app.map_or((0, 0), |a| (a.top.into(), a.bottom.into()));
        let op = if app.is_some_and(|a| a.spans) { 13 } else { 12 };
        command(peer, header(op, EMPTY, size));
        if let Some(app) = app {
            let mut pixels = vec![0; app.payload.len()];
            peer.read_exact(&mut pixels).unwrap();
            assert_eq!(&pixels[..], &*app.payload);
        }
        peer.write_all(b"K").unwrap();
    };
    let source = b"LWV1\x02\0\x02\0\0\0\x10\x20\x30\x40\x80\x80";
    let mut index = 0;
    let mut flip = |peer: &mut UnixStream, repeat: bool, show: bool| {
        if repeat {
            command(peer, header(11, EMPTY, (0, 0)));
        } else {
            command(peer, header(7, (420, 0, 1080, 1080), (2, 2)));
            let mut planes = [0; 6];
            peer.read_exact(&mut planes).unwrap();
            assert_eq!(&planes, &source[10..]);
        }
        adapter.write_all(&[index]).unwrap();
        let Report::Offer(slot, true, reply, None) = reports.recv_timeout(LIMIT).unwrap() else {
            panic!("missing video flip")
        };
        assert_eq!(Some(slot), Slot::new(index));
        index = (index + 1) % 3;
        reply
            .send(if show {
                Release::Shown
            } else {
                Release::Skipped
            })
            .unwrap();
        assert_eq!(byte(&mut adapter).unwrap(), 0);
        peer.write_all(b"K").unwrap();
        done();
    };
    submit(&page, false);
    command(&mut peer, header(1, FULL, (0, 0)));
    let n = (WIDTH * HEIGHT * 4) as u64;
    assert_eq!(io::copy(&mut (&peer).take(n), &mut io::sink()).unwrap(), n);
    peer.write_all(b"K").unwrap();
    done();

    // Both bands can arrive before the first video upload. Cancelling
    // the job before it runs must leave both caches completely empty.
    let mut both = b"LWO1\x01\0\x02\0".to_vec();
    both.extend([0, 0, 128, 128].repeat(WIDTH));
    both.extend([64, 0, 0, 90].repeat(2 * WIDTH));
    let first = next(&next(&page, source), &both);
    submit(&first, true);
    done();
    submit(&first, false);
    trusted(&mut peer);
    bands(&mut peer, &first);
    flip(&mut peer, false, true);

    let top = b"LWO2\x01\0\0\0\x01\0\x01\0\0\x50\0\x80\x20\0\0\x80";
    let paused = next(&first, top);
    assert!(paused.app_controls().unwrap().spans);
    submit(&paused, false);
    bands(&mut peer, &paused);
    flip(&mut peer, true, false);
    // Even a declined repeat updated the texture in the renderer.
    let resumed = next(&paused, source);
    submit(&resumed, false);
    flip(&mut peer, false, true);
    let hidden = next(&resumed, b"LWO1\0\0\0\0");
    submit(&hidden, false);
    bands(&mut peer, &hidden);
    flip(&mut peer, true, true);

    // A retained page needs no upload. Clear before forgetting the
    // app texture even if the page never reaches the worker at all.
    let shown = next(&hidden, &both);
    submit(&shown, false);
    bands(&mut peer, &shown);
    flip(&mut peer, true, true);
    let back = next(&shown, b"LWX1");
    submit(&back, false);
    bands(&mut peer, &back);
    command(&mut peer, header(10, EMPTY, (1, 0)));
    peer.write_all(b"K").unwrap();
    done();
    let again = next(&next(&back, source), &both);
    submit(&again, false);
    trusted(&mut peer);
    bands(&mut peer, &again);
    flip(&mut peer, false, true);
    let skipped = next(&next(&again, b"LWX1"), source);
    submit(&skipped, false);
    bands(&mut peer, &skipped);
    flip(&mut peer, false, true);
    drop(jobs);
    task.join().unwrap().unwrap();
}

fn spot(page: &Frame, x: usize, y: usize) -> Frame {
    let mut bytes = b"LWR1".to_vec();
    for n in [x, y, 1, 1] {
        bytes.extend_from_slice(&(n as u16).to_le_bytes());
    }
    bytes.extend_from_slice(&[29, 17, 233, 0]);
    next(page, &bytes)
}

#[test]
fn page_uploads_trim_only_proven_matches_against_the_retained_texture() {
    use lumo_line::web::MAGIC;
    let solid = |n| Frame::read(MAGIC.as_slice().chain(io::repeat(n))).unwrap();
    let page = solid(0);
    assert_eq!(page_patch(None, &page, FULL), Some(FULL));
    assert_eq!(page_patch(Some(&page), &solid(0), FULL), None);
    assert_eq!(page_patch(Some(&page), &solid(1), FULL), Some(FULL));
    let small = (418, 230, 704, 192);
    assert_eq!(page_patch(Some(&page), &page, small), Some(small));

    let region = (91, 57, 1759, 935);
    for x in [91, 1849] {
        for y in [57, 991] {
            let changed = spot(&page, x, y);
            assert_eq!(
                page_patch(Some(&page), &changed, region),
                Some((x, y, 1, 1))
            );
        }
    }
    // The middle rows widen the rectangle on both sides. The last
    // two paints cannot discard the first two simply because the
    // renderer had not finished uploading an earlier page.
    let first = spot(&page, 750, 15);
    let second = spot(&first, 1, 16);
    let third = spot(&second, WIDTH - 1, 617);
    let last = spot(&third, 800, HEIGHT - 1);
    assert_eq!(last.damage_since(&page), FULL);
    assert_eq!(
        page_patch(Some(&page), &last, FULL),
        Some((1, 15, WIDTH - 1, HEIGHT - 15))
    );
}

#[test]
fn a_scroll_and_fade_keep_the_entire_shelf_and_only_update_changed_exterior_pixels() {
    use lumo_line::web::MAGIC;
    let (mut wire, mut peer) = channels();
    let (socket, _adapter) = channels();
    let mut flips = Flips {
        socket,
        previous: None,
    };
    let (jobs, input) = sync_channel(1);
    let (output, reports) = sync_channel(1);
    peer.write_all(b"R").unwrap();
    let task =
        thread::spawn(move || serve(&mut wire, &mut flips, input, self::output(output), false));
    let done = || assert!(matches!(reports.recv_timeout(LIMIT), Ok(Report::Done)));
    let texture = |peer: &mut UnixStream, op, area: Bounds, dx| {
        command(peer, header(op, area, (dx, 0)));
        let n = (area.2 * area.3 * 4) as u64;
        assert_eq!(io::copy(&mut peer.take(n), &mut io::sink()).unwrap(), n);
        peer.write_all(b"K").unwrap();
    };
    let mut page = Frame::read(MAGIC.as_slice().chain(io::repeat(0))).unwrap();
    jobs.try_send(plain(&page)).unwrap();
    texture(&mut peer, 1, FULL, 0);
    done();

    // The entire screen is marked dirty. All four outside() rectangles
    // exceed one MiB. Only two have changed, each at one pixel.
    let shelf = (480, 192, 960, 696);
    let marks = [(641, 191), (1440, 482)];
    for (op, dx, color) in [(2, 240, 73), (3, 0, 0)] {
        let mut bytes = b"LWM1".to_vec();
        for n in [480, 192, 960, 696, dx, 0] {
            bytes.extend_from_slice(&(n as i16).to_le_bytes());
        }
        bytes.extend_from_slice(MAGIC);
        let start = bytes.len();
        bytes.resize(start + WIDTH * HEIGHT * 4, 0);
        for (x, y) in marks {
            bytes[start + 4 * (x + y * WIDTH)] = color;
        }
        let target = next(&page, &bytes);
        let mut job = plain(&target);
        job.motion = target.movement_from(&page);
        // Cancel before the first draw. FINISH must still commit the endpoint.
        job.cancel.store(true, std::sync::atomic::Ordering::Release);
        jobs.try_send(job).unwrap();
        for (x, y) in marks {
            command(&mut peer, header(1, (x, y, 1, 1), (0, 0)));
            let mut pixel = [0; 4];
            peer.read_exact(&mut pixel).unwrap();
            assert_eq!(pixel, [color, 0, 0, 255]);
            peer.write_all(b"K").unwrap();
        }
        texture(&mut peer, op, shelf, dx);
        command(&mut peer, header(5, EMPTY, (0, 0)));
        peer.write_all(b"K").unwrap();
        done();
        page = target;
    }

    // An identical repaint still becomes the retained page. The first
    // spot is skipped by the presenter, so the second paint must send
    // both spots and the original black pixels in between.
    let same = Frame::read(MAGIC.as_slice().chain(io::repeat(0))).unwrap();
    jobs.try_send(plain(&same)).unwrap();
    done();
    let tiny = next(&same, b"LWR1\0\0\0\0\x01\0\x01\0\0\0\0\0");
    jobs.try_send(plain(&tiny)).unwrap();
    texture(&mut peer, 1, (0, 0, 1, 1), 0);
    done();
    let first = spot(&tiny, 2, 15);
    let second = spot(&first, 3, 16);
    assert_eq!(second.damage_since(&tiny), FULL);
    jobs.try_send(plain(&second)).unwrap();
    command(&mut peer, header(1, (2, 15, 2, 2), (0, 0)));
    let mut pixels = [0; 16];
    peer.read_exact(&mut pixels).unwrap();
    let color = [29, 17, 233, 255];
    let black = [0, 0, 0, 255];
    assert_eq!(pixels, [color, black, black, color].as_flattened());
    peer.write_all(b"K").unwrap();
    done();
    drop(jobs);
    task.join().unwrap().unwrap();
}
