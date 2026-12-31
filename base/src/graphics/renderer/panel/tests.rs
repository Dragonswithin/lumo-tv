// SPDX-License-Identifier: GPL-2.0-or-later
//! Settings motion with the real channels and a simulated renderer.
use super::*;

fn image(last: u32) -> Arc<Overlay> {
    Arc::new(Overlay {
        area: (0, 0, 2, 2),
        pixels: vec![0x0011_2233, 0x80ff_4867, 0x01ac_ef98, last],
    })
}

fn channels() -> (UnixStream, UnixStream) {
    let pair = UnixStream::pair().unwrap();
    for stream in [&pair.0, &pair.1] {
        stream.set_read_timeout(Some(LIMIT)).unwrap();
        stream.set_write_timeout(Some(LIMIT)).unwrap();
    }
    pair
}

fn never(_: Slot) -> Result<()> {
    panic!("unexpected menu exchange")
}

fn start(c: &mut Client, input: &Receiver<Slide>, slide: &Slide, now: Instant) {
    assert_eq!(
        c.show(Some(slide.clone()), now, never).unwrap(),
        Some(now + BUDGET)
    );
    let (image, x, y) = input.try_recv().unwrap();
    assert!(Arc::ptr_eq(&image, &slide.0));
    assert_eq!((x, y), (slide.1, slide.2));
}

fn offer(reports: &SyncSender<Report>, index: u8) -> Receiver<Release> {
    let (sender, receipt) = sync_channel(1);
    reports
        .try_send(Report::Offer(Slot::new(index).unwrap(), true, sender, None))
        .unwrap();
    receipt
}

#[test]
fn until_ready_the_canvas_has_no_texture_cost() {
    let (client, input, _reports) = Client::pair();
    let mut panel = Panel {
        tried: true,
        retry: None,
        client: Some(client),
    };
    assert!(
        panel
            .show(|| panic!("premature upload"), |_| panic!("premature swap"))
            .is_none()
    );
    assert!(matches!(input.try_recv(), Err(TryRecvError::Empty)));
    panel.prepare(false, true, None);
    assert!(panel.client.is_none() && !panel.tried);
    assert!(matches!(input.try_recv(), Err(TryRecvError::Disconnected)));
}

#[test]
fn only_a_new_image_uploads_and_one_position_can_overlap_the_exchange() {
    let (mut client, input, reports) = Client::pair();
    let (mut wire, mut peer) = channels();
    let (socket, peer_socket) = channels();
    let mut adapter = Flips {
        socket: peer_socket,
        previous: None,
    };
    let (bell, wake) = sync_channel(1);
    let ready = client.ready.clone();
    let task = thread::spawn(move || {
        let mut flips = Flips {
            socket,
            previous: Slot::new(2),
        };
        let output = Output {
            reports,
            wake: Arc::new(move || bell.try_send(()).unwrap()),
        };
        serve_panel(&mut wire, &mut flips, input, output, &ready, || true)
    });
    let command = |peer: &mut UnixStream, expected| {
        let mut data = [0; 32];
        peer.read_exact(&mut data).unwrap();
        assert_eq!(data, expected);
    };
    let upload = |peer: &mut UnixStream, last: [u8; 4]| {
        command(peer, header(14, (0, 0, 2, 2), (0, 0)));
        let mut pixels = [0; 16];
        peer.read_exact(&mut pixels).unwrap();
        // Straight alpha retains RGB even in a transparent pixel.
        assert_eq!(
            &pixels[..12],
            &[51, 34, 17, 0, 103, 72, 255, 128, 152, 239, 172, 1]
        );
        assert_eq!(pixels[12..], last);
        peer.write_all(b"K").unwrap();
    };

    let now = Instant::now();
    let first = image(0xff12_3456);
    let next = (first.clone(), 96, -1);
    assert_eq!(
        client.show(Some((first, -1, 64)), now, never).unwrap(),
        Some(now + BUDGET)
    );
    peer.write_all(b"R").unwrap();
    upload(&mut peer, [86, 52, 18, 255]);
    assert!(client.ready.load(Ordering::Acquire));
    command(&mut peer, header(15, EMPTY, (-1, 64)));
    adapter.socket.write_all(&[0]).unwrap();
    wake.recv_timeout(LIMIT).unwrap();

    let due = client
        .show(Some(next.clone()), now, |slot| {
            assert_eq!(Some(slot), Slot::new(0));
            // The first grant precedes this exchange. The second draw must
            // consume K first and then wait for a separate grant.
            assert_eq!(byte(&mut adapter.socket)?, 0);
            connected(&peer, &adapter)?;
            peer.write_all(b"K")?;
            command(&mut peer, header(15, EMPTY, (96, -1)));
            adapter.socket.write_all(&[1])?;
            wake.recv_timeout(LIMIT).unwrap();
            connected(&peer, &adapter)
        })
        .unwrap();
    assert_eq!(due, Some(now + BUDGET));
    assert_eq!(client.slot, Slot::new(0));
    for (index, target) in [(1, next), (2, (image(0xffde_adab), 96, -1))] {
        if index == 2 {
            client.show(Some(target.clone()), now, never).unwrap();
            upload(&mut peer, [171, 173, 222, 255]);
            command(&mut peer, header(15, EMPTY, (96, -1)));
            adapter.socket.write_all(&[index]).unwrap();
            wake.recv_timeout(LIMIT).unwrap();
        }
        client
            .show(Some(target), now, |slot| {
                assert_eq!(Some(slot), Slot::new(index));
                connected(&peer, &adapter)
            })
            .unwrap();
        assert_eq!(byte(&mut adapter.socket).unwrap(), 0);
        peer.write_all(b"K").unwrap();
        assert_eq!(client.slot, Slot::new(index));
        assert!(client.pending.is_none());
    }
    drop(client);
    task.join().unwrap().unwrap();
    let mut extra = Vec::new();
    peer.read_to_end(&mut extra).unwrap();
    assert!(extra.is_empty());
}

#[test]
fn cancellation_is_final_even_if_the_original_picture_returns_before_its_offer() {
    enum Cause {
        Cancel,
        Hidden,
        Changed,
        Late,
    }
    for cause in [Cause::Cancel, Cause::Hidden, Cause::Changed, Cause::Late] {
        let (mut client, input, reports) = Client::pair();
        let now = Instant::now();
        let original = (image(0), 44, 0);
        // Even equal pixels on another print give the old draw no authority.
        let replacement = (image(0), 44, 0);
        start(&mut client, &input, &original, now);
        let mut panel = Panel {
            tried: true,
            retry: None,
            client: Some(client),
        };
        let mut target = Some(original.clone());
        let mut tick = now;
        match cause {
            Cause::Cancel => panel.cancel(),
            Cause::Hidden => target = None,
            Cause::Changed => target = Some(replacement.clone()),
            Cause::Late => tick += BUDGET,
        }
        let c = panel.client.as_mut().unwrap();
        assert_eq!(c.show(target, tick, never).unwrap(), None);
        let receipt = offer(&reports, 0);
        assert_eq!(c.show(Some(original), tick, never).unwrap(), None);
        assert_eq!(receipt.try_recv().unwrap(), Release::Skipped);
        assert!(c.pending.is_none() && c.slot.is_none());
        assert!(matches!(input.try_recv(), Err(TryRecvError::Empty)));
        start(c, &input, &replacement, tick);
        let receipt = offer(&reports, 1);
        c.show(Some(replacement), tick, |_| Ok(())).unwrap();
        assert_eq!(receipt.try_recv().unwrap(), Release::Shown);
        assert_eq!(c.slot, Slot::new(1));
    }
}

#[test]
fn after_skipping_a_slot_the_next_position_cannot_wrap_into_the_held_one() {
    for held in 0..3 {
        let (mut c, input, reports) = Client::pair();
        c.slot = Slot::new(held);
        let now = Instant::now();
        let target = (image(0), 0, 0);
        start(&mut c, &input, &target, now);
        let skipped = offer(&reports, (held + 1) % 3);
        assert_eq!(c.show(None, now, never).unwrap(), None);
        assert_eq!(skipped.try_recv().unwrap(), Release::Skipped);
        start(&mut c, &input, &target, now);
        let index = (held + 2) % 3;
        let receipt = offer(&reports, index);
        let moved = (target.0, 1, 0);
        let due = c
            .show(Some(moved.clone()), now, |slot| {
                assert_eq!(Some(slot), Slot::new(index));
                assert!(matches!(input.try_recv(), Err(TryRecvError::Empty)));
                assert!(matches!(receipt.try_recv(), Err(TryRecvError::Empty)));
                Ok(())
            })
            .unwrap();
        assert_eq!(due, Some(now));
        assert_eq!(receipt.try_recv().unwrap(), Release::Shown);
        assert_eq!(c.slot, Slot::new(index));
        start(&mut c, &input, &moved, now);
    }
}

#[test]
fn failed_exchange_interrupts_both_connections_even_after_an_early_grant() {
    for moved in [false, true] {
        let (mut client, input, reports) = Client::pair();
        let (wire, mut commands) = channels();
        let (socket, mut flips) = channels();
        Interrupt::arm(&Arc::downgrade(&client._interrupt), &wire, &socket).unwrap();
        client.ready.store(true, Ordering::Release);
        let slide = (image(1), 0, 0);
        // Keep this test independent of the speed of the host scheduler.
        start(&mut client, &input, &slide, Instant::now() + LIMIT);
        let receipt = offer(&reports, 0);
        let mut panel = Panel {
            tried: true,
            retry: None,
            client: Some(client),
        };
        let next = (slide.0, i32::from(moved), 0);
        let due = panel.show(
            || Some(next),
            |_| {
                if moved {
                    assert_eq!(receipt.try_recv().unwrap(), Release::Step);
                    assert_eq!(input.try_recv().unwrap().1, 1);
                }
                Err(Error::other("exchange failed"))
            },
        );
        assert!(due.is_none() && panel.client.is_none() && panel.tried);
        assert!(matches!(
            receipt.try_recv(),
            Err(TryRecvError::Disconnected)
        ));
        assert!(matches!(input.try_recv(), Err(TryRecvError::Disconnected)));
        assert_eq!(commands.read(&mut [0]).unwrap(), 0);
        assert_eq!(flips.read(&mut [0]).unwrap(), 0);
        panel.prepare(false, true, None);
        assert!(!panel.tried);
    }
}

#[test]
fn malformed_uploads_and_failed_replies_never_request_a_slot() {
    let valid = (0, 0, 2, 2);
    for area in [
        (1, 0, 2, 2),
        (0, 1, 2, 2),
        (0, 0, 0, 2),
        (0, 0, 2, 0),
        (0, 0, usize::MAX, 2),
        (0, 0, 2, usize::MAX),
        (0, 0, 2, 3),
        valid,
    ] {
        let (mut c, input, reports) = Client::pair();
        let (mut wire, mut peer) = channels();
        let (socket, _adapter) = channels();
        let mut flips = Flips {
            socket,
            previous: None,
        };
        let output = Output {
            reports,
            wake: Arc::new(|| panic!("bad upload reached the display")),
        };
        let mut picture = image(0);
        Arc::get_mut(&mut picture).unwrap().area = area;
        c.show(Some((picture, 0, 0)), Instant::now(), never)
            .unwrap();
        peer.write_all(b"R?").unwrap();
        assert!(serve_panel(&mut wire, &mut flips, input, output, &c.ready, || true).is_err());
        wire.shutdown(Shutdown::Write).unwrap();
        let mut sent = Vec::new();
        peer.read_to_end(&mut sent).unwrap();
        assert_eq!(sent.len(), if area == valid { 32 + 16 } else { 0 });
        assert!(flips.previous.is_none());
        let mut panel = Panel {
            tried: true,
            retry: None,
            client: Some(c),
        };
        assert!(panel.show(|| None, never).is_none());
        assert!(panel.client.is_none());
    }
}

#[test]
fn unsolicited_or_incomplete_offers_cannot_be_used_for_a_later_job() {
    for pending in [false, true] {
        let (mut c, input, reports) = Client::pair();
        let now = Instant::now();
        let slide = (image(0), 0, 0);
        if pending {
            start(&mut c, &input, &slide, now);
        }
        let (grant, receipt) = sync_channel(1);
        reports
            .try_send(Report::Offer(Slot::new(0).unwrap(), !pending, grant, None))
            .unwrap();
        assert!(c.show(Some(slide), now, never).is_err());
        assert!(matches!(
            receipt.try_recv(),
            Err(TryRecvError::Disconnected)
        ));
        assert!(matches!(input.try_recv(), Err(TryRecvError::Empty)));
    }
}
