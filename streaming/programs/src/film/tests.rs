// SPDX-License-Identifier: GPL-2.0-or-later
//! A film with both ends in the test: it writes the program's packets and reads what the base gets.
//! The rings are those of `memory`, so each test holds `alone` while it uses them.
use super::*;
use crate::memory::tests::{alone, map};
use crate::sound::Aac;
use lumo_line::cast::media::{Kind, Link, Message};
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
    player.step(&mut film);
    assert!(
        film.news.is_empty(),
        "no picture yet, so the base has nothing"
    );
    put(&mut film, picture, PICTURE, START, 3);
    player.step(&mut film);
    assert!(film.news.contains(&(id, Event::Taken(31))));
    let messages = received(&mut base);
    let sent = messages.iter().find(|m| m.kind == Kind::Frame).unwrap();
    assert_eq!((sent.pts, &sent.data), (START, &frame));
    assert_eq!(waits(&mut film, id), 0);

    // Without a head of its own the frame says nothing about itself.
    assert!(film.push(id, 30, START, Source::Memory(&[0x21; 200])));
    player.step(&mut film);
    assert!(film.has_failed);
}
