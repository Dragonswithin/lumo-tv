// SPDX-License-Identifier: GPL-2.0-or-later
//! A film with both ends in the test: it writes the program's packets and reads what the base gets.
//! The rings are those of `memory`, so each test holds `alone` while it uses them.
use super::*;
use crate::fade::Curve;
use crate::memory::tests::{alone, map};
use crate::sound::Aac;
use lumo_line::cast::media::{Kind, Link, Message};
use lumo_line::cast::seal::{Part, Seal};
use lumo_line::cast::sound;
use std::os::unix::net::UnixStream;

const START: i64 = 10_000_000;

fn received(base: &mut Link) -> Vec<Message> {
    std::iter::from_fn(|| base.take().unwrap()).collect()
}
fn kinds(messages: &[Message]) -> Vec<Kind> {
    messages.iter().map(|message| message.kind).collect()
}

/// Two tracks as Cobalt opens them, and the base at the other end.
fn film() -> (Player, Film, Link, [u32; 2]) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let player = Player {
        way: Some(Direct::over(Link::new(ours).unwrap())),
        ..Player::default()
    };
    let mut film = Film::default();
    let aac = Sound::Bare(Aac::read(&[0x11, 0x90]).unwrap());
    let pictures = Form::Pictures(Code::H264);
    let ids = [
        film.open(Form::Sound(aac), Ring::of_sound(20).unwrap()),
        film.open(pictures, Ring::of_pictures().unwrap()),
    ]
    .map(Option::unwrap);
    assert!(film.open(pictures, Ring::of_pictures().unwrap()).is_none());
    film.begin_at(START);
    for id in ids {
        assert!(film.change(id, State::Runs) && film.change(id, State::Paused));
    }
    film.news.clear();
    (player, film, Link::new(theirs).unwrap(), ids)
}

/// The program writes a packet into its ring and says so.
fn put(film: &mut Film, id: u32, bytes: &[u8], time: i64, number: u32) {
    let side = film.side(id).unwrap();
    let (gap, size) = match side.form {
        Form::Sound(_) => (20, 0x4_0000),
        Form::Pictures(_) => (0, 0x80_0000),
    };
    // SAFETY: the words and the ring are mapped with their size, and `next` goes on from here.
    unsafe {
        let words = map(side.ring.address() & !4095, 4096);
        let words = words.add(side.ring.address() as usize & 4095).cast::<u32>();
        let (first, begin) = (*words, *words.add(2));
        let to = map(first, size).add((begin - first) as usize + gap);
        to.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
    }
    assert!(film.push(id, number, time, Source::Ring(bytes.len() as u32)));
}
/// Where the next packet of a track will begin.
fn next(film: &mut Film, id: u32) -> u32 {
    let side = film.side(id).unwrap();
    let ring = side.ring.next(0).unwrap();
    let gap = match side.form {
        Form::Sound(_) => 20,
        Form::Pictures(_) => 0,
    };
    // Asking has moved the word behind the gap.
    // SAFETY: the third word is the program's, and nobody else has it now.
    unsafe {
        let page = map(side.ring.address() & !4095, 4096);
        let word = page.add(side.ring.address() as usize & 4095).cast::<u32>();
        word.add(2).write_volatile(ring.from - gap);
    }
    ring.from
}
/// How much the program thinks still waits.
fn waits(film: &mut Film, id: u32) -> u32 {
    let address = film.side(id).unwrap().ring.address();
    // SAFETY: the five words are inside of this page.
    let words = unsafe {
        let page = map(address & !4095, 4096);
        page.add(address as usize & 4095)
            .cast::<[u32; 5]>()
            .read_volatile()
    };
    words[2] - words[3]
}

const PICTURE: &[u8] = &[0, 0, 0, 1, 0x65, 0x88, 0x84, 1, 2, 3];

#[test]
fn a_film_waits_for_the_program_then_plays_and_jumps() {
    let _alone = alone();
    let (mut player, mut film, mut base, [sound, picture]) = film();
    assert!(player.step(&mut film).is_none(), "nothing to do yet");
    assert_eq!(film.now(), START);
    put(&mut film, sound, &[0x21; 200], START, 7);
    assert!(player.step(&mut film).is_none(), "no picture yet");
    put(&mut film, picture, PICTURE, START, 3);
    let taken = [(sound, Event::Taken(7)), (picture, Event::Taken(3))];
    assert_eq!(film.news, taken);
    assert!(player.step(&mut film).is_some());
    let messages = received(&mut base);
    assert_eq!(messages[0].kind, Kind::Start);
    assert_eq!(messages[0].pts, START);
    let kinds = kinds(&messages);
    for kind in [Kind::Pause, Kind::Frame, Kind::Picture] {
        assert_eq!(kinds.iter().filter(|&&one| one == kind).count(), 1);
    }
    let frame = messages.iter().find(|m| m.kind == Kind::Frame).unwrap();
    assert_eq!((frame.pts, frame.data.len()), (START, 207));
    // It is with the base, but it has not played.
    assert_eq!(waits(&mut film, sound), 220);
    assert_eq!(waits(&mut film, picture), PICTURE.len() as u32);

    film.news.clear();
    for id in [sound, picture] {
        film.change(id, State::Runs);
    }
    player.step(&mut film);
    assert_eq!(received(&mut base).last().unwrap().kind, Kind::Resume);
    let number = messages[0].number;
    base.send(&Message::new(number, Kind::Clock, START + 5))
        .unwrap();
    player.step(&mut film);
    assert_eq!(film.now(), START + 5);
    assert_eq!([sound, picture].map(|id| waits(&mut film, id)), [0; 2]);

    // A jump: nothing from before counts, and the base gets a stream of its own.
    put(&mut film, picture, PICTURE, START + 40_000, 4);
    for id in [sound, picture] {
        film.cut(id);
    }
    film.begin_at(START * 2);
    assert_eq!(film.now(), START * 2);
    assert!(player.step(&mut film).is_none());
    put(&mut film, picture, PICTURE, START * 2, 5);
    assert!(player.step(&mut film).is_none(), "a jump needs both tracks");
    put(&mut film, sound, &[0x21; 200], START * 2, 6);
    player.step(&mut film);
    let messages = received(&mut base);
    let start = messages.iter().find(|m| m.kind == Kind::Start).unwrap();
    assert!(start.number != number && start.pts == START * 2);
    let pictures = messages.iter().filter(|m| m.kind == Kind::Picture);
    assert_eq!(pictures.map(|m| m.pts).collect::<Vec<_>>(), [START * 2]);

    for id in [sound, picture] {
        film.close(id);
    }
    assert!(player.step(&mut film).is_none() && player.way.is_none());
}

#[test]
fn both_tracks_end_and_a_broken_one_stops_the_film_until_the_next_jump() {
    let _alone = alone();
    let (mut player, mut film, mut base, [sound, picture]) = film();
    for (id, number) in [(sound, 0), (picture, 1)] {
        film.change(id, State::Runs);
        assert!(film.push(id, number, 0, Source::End));
    }
    film.news.clear();
    player.step(&mut film);
    for id in [sound, picture] {
        assert!(film.news.contains(&(id, Event::Ended)));
    }
    film.cut(picture);
    film.cut(sound);
    player.step(&mut film);
    received(&mut base);
    film.close(sound);
    // A length that is none, without a start code.
    put(&mut film, picture, &[0xff; 12], START, 2);
    assert!(player.step(&mut film).is_none() && film.has_failed);
    put(&mut film, picture, PICTURE, START, 3);
    assert!(player.step(&mut film).is_none());
    film.cut(picture);
    put(&mut film, picture, PICTURE, START, 4);
    assert!(player.step(&mut film).is_some() && !film.has_failed);
}

#[test]
fn sound_from_the_program_s_own_memory_comes_back_when_the_base_has_it() {
    let _alone = alone();
    let (mut player, mut film, mut base, [bare, picture]) = film();
    film.close(bare);
    let whole = Form::Sound(Sound::Whole(sound::Code::Aac));
    let id = film.open(whole, Ring::of_sound(20).unwrap()).unwrap();
    film.change(id, State::Runs);
    film.change(picture, State::Runs);
    film.news.clear();
    let mut frame = vec![0x21; 200];
    assert!(Aac::read(&[0x11, 0x90]).unwrap().complete(&mut frame));
    assert!(film.push(id, 31, START, Source::Memory(&frame)));
    let (at_once, now) = (Duration::ZERO, Instant::now());
    film.fade = film.fade.next(0.5, at_once, Curve::Even, now);
    player.step(&mut film);
    assert!(
        film.news.is_empty(),
        "no picture yet, so the base has nothing"
    );
    put(&mut film, picture, PICTURE, START, 3);
    player.step(&mut film);
    assert!(film.news.contains(&(id, Event::Taken(31))));
    let messages = received(&mut base);
    let sent = messages.iter().position(|m| m.kind == Kind::Frame).unwrap();
    // Half is 6 dB less, and the base hears it first.
    let volume = &messages[sent - 1];
    assert_eq!((volume.kind, volume.pts), (Kind::Volume, 24));
    let sent = &messages[sent];
    assert_eq!((sent.pts, &sent.data), (START, &frame));
    assert_eq!(waits(&mut film, id), 0);

    // Without a head of its own the frame says nothing about itself.
    assert!(film.push(id, 30, START, Source::Memory(&[0x21; 200])));
    player.step(&mut film);
    assert!(film.has_failed);
    // The next track begins as loud as it was made.
    film.close(id);
    assert_eq!(film.fade.level(Instant::now()), 1.0);
}

#[test]
fn encrypted_packets_go_to_the_base_with_their_seals_and_never_without() {
    let _alone = alone();
    let (mut player, mut film, mut base, [sound, picture]) = film();
    for id in [sound, picture] {
        film.change(id, State::Runs);
    }
    let parts = |clear, sealed| [Part { clear, sealed }];
    let place = next(&mut film, sound);
    film.expect(place, Order::of(&[1; 16], &parts(0, 200)));
    put(&mut film, sound, &[0x21; 200], START, 1);
    let place = next(&mut film, picture);
    film.expect(place, Order::of(&[2; 16], &parts(6, 4)));
    put(&mut film, picture, PICTURE, START, 2);
    // Some of them can be clear.
    put(&mut film, picture, PICTURE, START + 40_000, 3);
    assert!(player.step(&mut film).is_some());
    let messages = received(&mut base);
    let code = messages.iter().find(|m| m.code().is_some()).unwrap();
    assert!(code.is_sealed, "the base has to know before");
    let of = |kind| messages.iter().filter(move |m| m.kind == kind);
    let mut frame = of(Kind::Frame).next().unwrap().data.clone();
    let (_, seal) = sound::unpack(&mut frame).unwrap();
    assert_eq!((frame.len(), seal.head()), (207, 7));
    let pictures: Vec<_> = of(Kind::Picture).collect();
    assert_eq!(
        [pictures[0].is_sealed, pictures[1].is_sealed],
        [true, false]
    );
    let mut data = pictures[0].data.clone();
    let seal = Seal::take(&mut data).unwrap();
    assert_eq!((&data[..], seal.name().as_bytes()), (PICTURE, &[2; 16][..]));
    assert!(film.side(picture).unwrap().orders.is_empty());

    // The time of a key is over.
    let number = messages[0].number;
    let key = seal.name();
    base.send(&Message::of_key(number, key)).unwrap();
    player.step(&mut film);
    assert_eq!(film.expired, Some(key));

    // An order that is for something else.
    let place = next(&mut film, picture);
    film.expect(place, Order::of(&[2; 16], &parts(6, 5)));
    put(&mut film, picture, PICTURE, START + 80_000, 4);
    assert!(player.step(&mut film).is_none() && film.has_failed);
    assert!(received(&mut base).iter().all(|m| m.kind != Kind::Picture));

    // After a jump, the orders from before are no longer there.
    let place = next(&mut film, picture);
    film.expect(place, Order::default());
    film.cut(sound);
    film.cut(picture);
    assert!(film.side(picture).unwrap().orders.is_empty());
}

#[test]
fn an_encrypted_film_in_a_code_that_the_chip_does_not_open_stops() {
    let _alone = alone();
    let (mut player, mut film, mut base, [sound, picture]) = film();
    film.close(sound);
    film.close(picture);
    let form = Form::Pictures(Code::Vp9);
    let picture = film.open(form, Ring::of_pictures().unwrap()).unwrap();
    film.change(picture, State::Runs);
    let place = next(&mut film, picture);
    let parts = [Part {
        clear: 6,
        sealed: 4,
    }];
    film.expect(place, Order::of(&[2; 16], &parts));
    put(&mut film, picture, PICTURE, START, 1);
    assert!(player.step(&mut film).is_none() && film.has_failed);
    let messages = received(&mut base);
    assert!(
        messages
            .iter()
            .all(|m| !m.is_sealed && m.kind != Kind::Picture)
    );
}
