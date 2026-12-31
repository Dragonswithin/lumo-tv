// SPDX-License-Identifier: GPL-2.0-or-later
//! Tests of `sealed` without a sealed side: `Keeper` is the program that has the keys, and
//! `orders::tests::Other` reads the ring in its place. `protected_sound` uses both as well.
use super::super::orders::tests::{Other, orders};
use super::*;
use lumo_line::cast::seal::{Keys, Part};
use std::os::unix::net::UnixDatagram;

/// The program that has the keys.
pub(in crate::media) struct Keeper(UnixDatagram);

impl Keeper {
    fn connect(sealed: &mut Sealed) -> Self {
        let (opener, other) = Opener::pair().unwrap();
        sealed.connect(&mut Some(opener));
        Self::new(other)
    }

    fn new(end: std::os::fd::OwnedFd) -> Self {
        let end = UnixDatagram::from(end);
        end.set_nonblocking(true).unwrap();
        Self(end)
    }

    /// Instead of the one that is there: the program with the keys of PlayReady.
    fn of_playready(sealed: &mut Sealed) -> Self {
        let (opener, other) = Opener::pair().unwrap();
        sealed.connect(&mut Some(opener.with(Keys::PlayReady)));
        Self::new(other)
    }

    /// Its question: up to where to go in the ring, and the name of the key.
    fn named_question(&self) -> Option<(u32, Vec<u8>)> {
        let mut bytes = [0; OpenNamed::LONGEST];
        let length = self.0.recv(&mut bytes).ok()?;
        let question = OpenNamed::read(&bytes[..length]).unwrap();
        Some((question.open.end, question.name.to_vec()))
    }

    /// The question that is there now: the address of the ring, and up to where to go in it.
    pub fn question(&self) -> Option<Open> {
        let mut bytes = [0; Open::BYTES];
        let length = self.0.recv(&mut bytes).ok()?;
        Some(Open::read(&bytes[..length]).unwrap())
    }

    pub fn answer(&self, answer: Opened) {
        self.0.send(&answer.to_bytes()).unwrap();
    }
}

pub(in crate::media) fn sealed() -> (Sealed, Other, Keeper) {
    let (orders, other) = orders();
    let mut sealed = Sealed::new(orders);
    let keeper = Keeper::connect(&mut sealed);
    (sealed, other, keeper)
}

fn picture(pts: i64) -> Waiting {
    Waiting {
        what: What::Picture {
            place: Place::default(),
            ticks: 0,
        },
        pts,
        bytes: 16,
    }
}

const QUEUE: [u32; 2] = [0, 4095];

fn seal(clear: u32, sealed: u32) -> Seal {
    let parts = vec![Part { clear, sealed }];
    Seal::new(&[1; 16], &[2; 16], parts, (clear + sealed) as usize).unwrap()
}

fn add(sealed: &mut Sealed, pts: i64, is_clear: bool, now: Instant) {
    let seal = (!is_clear).then(|| seal(0, 16));
    let result = sealed.add(picture(pts), QUEUE, seal.as_ref(), now);
    result.unwrap();
}

fn sound(pts: i64) -> Waiting {
    let mut ring = super::super::ring::tests::sound().0;
    let packet = ring.write(&[0; 16]).unwrap().unwrap();
    Waiting {
        what: What::Sound(packet),
        pts,
        bytes: 16,
    }
}

/// A picture with a key of this name.
fn add_named(sealed: &mut Sealed, pts: i64, name: u8, now: Instant) {
    let seal = Seal::new(&[name; 16], &[2; 16], vec![], 16).unwrap();
    sealed.add(picture(pts), QUEUE, Some(&seal), now).unwrap();
}

#[test]
fn playready_hears_of_one_order_at_a_time_with_its_own_key() {
    let (mut sealed, other, _widevine) = sealed();
    let keeper = Keeper::of_playready(&mut sealed);
    let now = Instant::now();
    let begin = sealed.orders.end();
    let sound_seal = seal(0, 16);
    add_named(&mut sealed, 0, 1, now);
    (sealed.add(sound(5), QUEUE, Some(&sound_seal), now)).unwrap();
    add(&mut sealed, 20, true, now);
    add_named(&mut sealed, 40, 3, now);
    // The order of a sound that has closed has no question.
    sealed.leave_sound();
    let length = (sealed.orders.end() - begin) / 3;
    for (turn, name) in [(0, 1), (2, 3)] {
        assert_eq!(sealed.look(now).unwrap(), None);
        let (end, key) = keeper.named_question().unwrap();
        assert_eq!((end, key), (begin + (turn + 1) * length, vec![name; 16]));
        assert_eq!(other.written(), end);
        assert!(keeper.named_question().is_none() && sealed.is_busy());
        other.work(end).unwrap();
        keeper.answer(Opened::All);
    }
    sealed.look(now).unwrap();
    assert!(keeper.named_question().is_none());
    assert_eq!(take(&mut sealed, now), [0, 20, 40]);
    assert!(!sealed.is_busy());
}

#[test]
fn a_refusal_of_playready_keeps_the_later_orders_back() {
    let (mut sealed, other, _widevine) = sealed();
    let keeper = Keeper::of_playready(&mut sealed);
    let now = Instant::now();
    add_named(&mut sealed, 0, 1, now);
    add_named(&mut sealed, 40, 2, now);
    sealed.look(now).unwrap();
    let first = keeper.named_question().unwrap();
    keeper.answer(Opened::Failed(5));
    sealed.look(now).unwrap();
    assert!(keeper.named_question().is_none());
    sealed.look(now + PAUSE).unwrap();
    assert_eq!(keeper.named_question().as_ref(), Some(&first));
    assert_eq!(other.written(), first.0);
    // A jump in the film. The answer to the old question ends the wait, and the next film can have
    // the keys of Widevine again.
    assert!(!sealed.come_to_rest(Duration::ZERO));
    keeper.answer(Opened::Failed(5));
    assert!(sealed.come_to_rest(Duration::ZERO));
    let keeper = Keeper::connect(&mut sealed);
    add(&mut sealed, 0, false, now);
    add(&mut sealed, 40, false, now);
    sealed.look(now).unwrap();
    assert_eq!(keeper.question().unwrap().end, sealed.orders.end());
}

#[test]
fn answers_that_come_at_once_lead_to_the_next_question_in_the_same_look() {
    let (mut sealed, other, _widevine) = sealed();
    let keeper = Keeper::of_playready(&mut sealed);
    let now = Instant::now();
    for i in 0..10 {
        add_named(&mut sealed, i, 1, now);
    }
    let chip = std::thread::spawn(move || {
        for _ in 0..10 {
            let _ = wait(&[keeper.0.as_fd()], LIMIT);
            let (end, _) = keeper.named_question().unwrap();
            other.work(end).unwrap();
            keeper.answer(Opened::All);
        }
    });
    let (mut looks, mut opened) = (0, 0);
    while opened < 10 && now.elapsed() < LIMIT {
        sealed.look(Instant::now()).unwrap();
        opened += take(&mut sealed, Instant::now()).len();
        looks += 1;
    }
    chip.join().unwrap();
    assert!(opened == 10 && looks < 10, "{looks}");
}

#[test]
fn finished_orders_belong_to_their_pieces_until_taken() {
    let (mut sealed, other, keeper) = sealed();
    let now = Instant::now();
    let part = Part {
        clear: 0,
        sealed: 1,
    };
    let seal = Seal::new(b"a", &[2; 16], vec![part; 512], 512).unwrap();
    let mut count = 0;
    // A batch can finish between adding pieces and releasing them.
    while sealed.has_room(&seal) {
        let mut piece = picture(count);
        piece.bytes = 512;
        sealed.add(piece, QUEUE, Some(&seal), now).unwrap();
        count += 1;
    }
    assert!(count > 1);
    sealed.look(now).unwrap();
    let end = keeper.question().unwrap().end;
    assert!(other.work(end).unwrap().is_real);
    // No room to wrap over the first entry while leave_sound or
    // forget can still cancel it at the original address.
    assert!(!sealed.has_room(&seal));
    assert_eq!(sealed.take(now).unwrap().unwrap().pts, 0);
    assert!(sealed.has_room(&seal));
}

#[test]
fn the_sound_closes_and_the_pictures_keep_their_turn() {
    let (mut sealed, other, keeper) = sealed();
    let now = Instant::now();
    let seal = seal(0, 16);
    let mut add = |piece, seal| sealed.add(piece, QUEUE, seal, now).unwrap();
    add(sound(10), Some(&seal));
    add(picture(20), Some(&seal));
    add(sound(30), Some(&seal));
    add(sound(40), None);
    add(picture(50), None);
    let due = |sealed: &Sealed| (sealed.due().picture, sealed.due().sound);
    assert_eq!(due(&sealed), (Some(20), Some(10)));
    sealed.look(now).unwrap();
    let end = keeper.question().unwrap().end;
    sealed.leave_sound();
    assert_eq!(due(&sealed), (Some(20), None));
    // It can have begun with the first one, so nobody may use that queue again yet.
    assert!(!sealed.is_sound_free(Duration::ZERO));
    let orders: Vec<_> = std::iter::from_fn(|| other.work(end)).collect();
    let is_real: Vec<_> = orders.iter().map(|order| order.is_real).collect();
    assert_eq!(is_real, [false, true, false]);
    assert_eq!(take(&mut sealed, now), [20, 50]);
    assert!(!sealed.is_sound_free(Duration::from_millis(1)));
    keeper.answer(Opened::All);
    assert!(sealed.is_sound_free(Duration::ZERO) && !sealed.is_busy());
    // Without a question on its way, the next one can open at once.
    sealed.add(sound(60), QUEUE, Some(&seal), now).unwrap();
    sealed.leave_sound();
    assert!(sealed.is_sound_free(Duration::ZERO));
}

#[test]
fn a_bad_answer_to_old_sound_keeps_both_queues_until_hangup() {
    let (mut sealed, _other, keeper) = sealed();
    let now = Instant::now();
    sealed
        .add(sound(0), QUEUE, Some(&seal(0, 16)), now)
        .unwrap();
    sealed.look(now).unwrap();
    keeper.question().unwrap();
    sealed.leave_sound();
    keeper.0.send(&[1]).unwrap();
    assert!(!sealed.is_sound_free(Duration::ZERO));
    assert!(!sealed.are_pictures_free(Duration::ZERO));
    assert!(!sealed.is_sound_free(Duration::ZERO));
    drop(keeper);
    assert!(sealed.is_sound_free(Duration::ZERO));
    assert!(sealed.are_pictures_free(Duration::ZERO));
    assert!(!sealed.is_busy());
}

#[test]
fn an_old_key_is_still_told_after_the_sound_has_closed() {
    let (mut sealed, _other, keeper) = sealed();
    let now = Instant::now();
    let seal = seal(0, 16);
    sealed.add(sound(0), QUEUE, Some(&seal), now).unwrap();
    sealed.look(now).unwrap();
    let name = KeyName::new(b"a key").unwrap();
    keeper.answer(Opened::Expired(name));
    sealed.leave_sound();
    assert!(sealed.is_sound_free(Duration::ZERO));
    assert_eq!(sealed.look(now).unwrap(), Some(name));
    assert_eq!(sealed.look(now).unwrap(), None);
    // If the movie is over, the next one has nothing to do with that key.
    sealed.add(sound(0), QUEUE, Some(&seal), now).unwrap();
    let later = now + PAUSE;
    sealed.look(later).unwrap();
    keeper.answer(Opened::Expired(KeyName::new(b"another").unwrap()));
    sealed.leave_sound();
    assert!(sealed.is_sound_free(Duration::ZERO) && sealed.come_to_rest(Duration::ZERO));
    assert_eq!(sealed.look(later).unwrap(), None);
}

#[test]
fn pictures_can_open_while_the_sound_of_their_movie_waits_already() {
    let (mut sealed, other, _keeper) = sealed();
    let now = Instant::now();
    let seal = seal(0, 16);
    sealed.add(sound(0), QUEUE, Some(&seal), now).unwrap();
    assert!(sealed.are_pictures_free(Duration::ZERO));
    assert_eq!(sealed.due().sound, Some(0));
    sealed.add(picture(0), QUEUE, Some(&seal), now).unwrap();
    // This one would be of a movie before.
    assert!(sealed.are_pictures_free(Duration::ZERO));
    assert!(!sealed.is_busy() && other.work(sealed.orders.end()).is_none());
}

#[test]
fn what_nobody_wants_any_more_takes_no_time_from_the_next_sound() {
    let (mut sealed, _other, _keeper) = sealed();
    let now = Instant::now();
    let seal = seal(0, 16);
    sealed.add(sound(0), QUEUE, Some(&seal), now).unwrap();
    sealed.leave_sound();
    let later = now + 2 * LIMIT;
    sealed.add(sound(5), QUEUE, Some(&seal), later).unwrap();
    assert!(take(&mut sealed, later).is_empty());
    let error = sealed.take(later + LIMIT).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::TimedOut);
}

/// The times of all pieces that may go to their decoder now.
fn take(sealed: &mut Sealed, now: Instant) -> Vec<i64> {
    std::iter::from_fn(|| sealed.take(now).unwrap().map(|picture| picture.pts)).collect()
}

#[test]
fn only_the_seal_of_a_picture_itself_makes_an_order() {
    let (mut sealed, other, _keeper) = sealed();
    let now = Instant::now();
    let mut fits = |clear, encrypted| {
        let seal = seal(clear, encrypted);
        sealed.add(picture(0), QUEUE, Some(&seal), now).is_ok()
    };
    // The last word of the picture can have up to three zeros.
    assert!(fits(3, 10) && fits(16, 0) && fits(0, 16));
    assert!(!fits(3, 9) && !fits(16, 1) && !fits(1, 0));
    let end = sealed.orders.end();
    assert_eq!(std::iter::from_fn(|| other.work(end)).count(), 3);
}

#[test]
fn a_picture_leaves_only_when_it_is_decrypted_and_a_clear_one_in_its_turn() {
    let (mut sealed, other, keeper) = sealed();
    let now = Instant::now();
    // The clear start of a movie needs nobody.
    for pts in [0, 40] {
        add(&mut sealed, pts, true, now);
    }
    sealed.look(now).unwrap();
    assert!(keeper.question().is_none());
    assert_eq!(take(&mut sealed, now), [0, 40]);
    for (pts, is_clear) in [(120, false), (80, true), (160, false), (200, true)] {
        add(&mut sealed, pts, is_clear, now);
    }
    assert!(take(&mut sealed, now).is_empty() && sealed.due().first() == Some(80));
    sealed.look(now).unwrap();
    let end = keeper.question().unwrap().end;
    // The sealed side does one after the other, and each counts at once.
    assert!(other.work(end).unwrap().is_real);
    assert_eq!(take(&mut sealed, now), [120, 80]);
    assert!(other.work(end).unwrap().is_real && other.work(end).is_none());
    assert_eq!(take(&mut sealed, now), [160, 200]);
    assert_eq!(sealed.due().first(), None);
}

#[test]
fn one_question_at_a_time_and_a_refused_one_comes_again_after_a_pause() {
    let (mut sealed, other, keeper) = sealed();
    let now = Instant::now();
    add(&mut sealed, 0, false, now);
    sealed.look(now).unwrap();
    let first = keeper.question().unwrap();
    assert_eq!(first.list, sealed.orders.address());
    add(&mut sealed, 40, false, now);
    sealed.look(now + LIMIT).unwrap();
    assert!(keeper.question().is_none());
    other.work(first.end).unwrap();
    keeper.answer(Opened::All);
    // The next one follows at once and has the later picture in it.
    sealed.look(now).unwrap();
    let second = keeper.question().unwrap();
    assert!(second.list == first.list && second.end != first.end);
    for answer in [Opened::Failed(13), Opened::All] {
        // Nothing has happened, whatever the answer says.
        keeper.answer(answer);
        for early in [Duration::ZERO, PAUSE / 2] {
            sealed.look(now + early).unwrap();
            assert!(keeper.question().is_none());
        }
        sealed.look(now + PAUSE).unwrap();
        assert_eq!(keeper.question(), Some(second));
    }
    other.work(second.end).unwrap();
    keeper.answer(Opened::All);
    sealed.look(now).unwrap();
    assert_eq!(take(&mut sealed, now), [0, 40]);
    sealed.look(now + LIMIT).unwrap();
    assert!(keeper.question().is_none());
}

#[test]
fn a_movie_ends_when_nothing_is_decrypted_for_too_long() {
    let (mut sealed, other, keeper) = sealed();
    let start = Instant::now();
    for pts in [0, 40] {
        add(&mut sealed, pts, false, start);
    }
    sealed.look(start).unwrap();
    let late = start + LIMIT - Duration::from_millis(1);
    assert!(take(&mut sealed, late).is_empty());
    other.work(keeper.question().unwrap().end).unwrap();
    assert_eq!(take(&mut sealed, late), [0]);
    // The next one has its own time.
    assert!(take(&mut sealed, start + LIMIT).is_empty());
    assert!(sealed.take(late + LIMIT).is_err());
}

#[test]
fn a_key_whose_time_is_over_is_told_once_until_the_movie_goes_on() {
    let (mut sealed, other, keeper) = sealed();
    let name = seal(0, 16).name();
    let mut now = Instant::now();
    for pts in [0, 40] {
        add(&mut sealed, pts, false, now);
        assert_eq!(sealed.look(now).unwrap(), None);
        for told in [Some(name), None, None] {
            keeper.question().unwrap();
            keeper.answer(Opened::Expired(name));
            assert_eq!(sealed.look(now).unwrap(), told);
            now += PAUSE;
            assert_eq!(sealed.look(now).unwrap(), None);
        }
        other.work(keeper.question().unwrap().end).unwrap();
        keeper.answer(Opened::All);
        assert_eq!(sealed.look(now).unwrap(), None);
        assert_eq!(take(&mut sealed, now), [pts]);
    }
}

#[test]
fn without_the_program_that_has_the_keys_the_movie_ends_at_once() {
    let (orders, other) = orders();
    let mut sealed = Sealed::new(orders);
    let now = Instant::now();
    // The clear start of a movie does not need it.
    add(&mut sealed, 0, true, now);
    let seal = seal(0, 16);
    let result = sealed.add(picture(40), QUEUE, Some(&seal), now);
    assert_eq!(result.unwrap_err().kind(), ErrorKind::NotConnected);
    let keeper = Keeper::connect(&mut sealed);
    add(&mut sealed, 40, false, now);
    sealed.look(now).unwrap();
    let end = keeper.question().unwrap().end;
    drop(keeper);
    assert!(sealed.look(now).is_err());
    // The movie is over, and nothing is left at work for the next one.
    assert!(sealed.add(picture(80), QUEUE, None, now).is_err());
    assert!(sealed.come_to_rest(Duration::ZERO));
    // Whoever looked at the old order would find nothing to do. This moves on in the ring.
    assert!(!other.work(end).unwrap().is_real);
    assert!(sealed.come_to_rest(Duration::ZERO));
    // Another run of the receiver brings another one.
    let keeper = Keeper::connect(&mut sealed);
    add(&mut sealed, 80, false, now);
    sealed.look(now).unwrap();
    assert!(keeper.question().is_some());
}

#[test]
fn losing_a_reply_requires_completion_of_the_submitted_batch() {
    let (mut sealed, other, keeper) = sealed();
    let now = Instant::now();
    for pts in [0, 40] {
        add(&mut sealed, pts, false, now);
    }
    sealed.look(now).unwrap();
    let end = keeper.question().unwrap().end;
    // A later order was never sent to the chip.
    add(&mut sealed, 80, false, now);
    assert_ne!(end, sealed.orders.end());
    // Nobody can read this answer, and the program goes on.
    keeper.0.send(&[1]).unwrap();
    assert!(sealed.look(now).is_err());
    // Neither time nor a new connection is evidence that the chip stopped writing.
    assert!(!sealed.come_to_rest(Duration::from_millis(400)));
    let (opener, _later) = Opener::pair().unwrap();
    let mut opener = Some(opener);
    sealed.connect(&mut opener);
    assert!(opener.is_some());
    assert!(!other.work(end).unwrap().is_real);
    assert!(!sealed.come_to_rest(Duration::ZERO));
    assert!(!other.work(end).unwrap().is_real);
    assert!(sealed.come_to_rest(Duration::ZERO));
    sealed.connect(&mut opener);
    assert!(opener.is_none());
}

#[test]
fn a_program_that_ends_before_it_has_read_the_question_leaves_the_decoder_free() {
    for is_read in [false, true] {
        let (mut sealed, _other, keeper) = sealed();
        let now = Instant::now();
        add(&mut sealed, 0, false, now);
        sealed.look(now).unwrap();
        if is_read {
            keeper.question().unwrap();
        }
        // The chip never begins with this order, or has refused it.
        drop(keeper);
        assert!(sealed.come_to_rest(Duration::ZERO));
        let keeper = Keeper::connect(&mut sealed);
        add(&mut sealed, 40, false, now);
        sealed.look(now).unwrap();
        assert!(keeper.question().is_some());
    }
}

#[test]
fn a_bad_packet_is_not_a_hangup_and_does_not_hide_a_later_one() {
    for bad in [&[][..], &[1][..]] {
        let (mut sealed, _other, keeper) = sealed();
        let now = Instant::now();
        add(&mut sealed, 0, false, now);
        sealed.look(now).unwrap();
        keeper.question().unwrap();
        let last = keeper.0.try_clone().unwrap();
        keeper.0.send(bad).unwrap();
        assert!(sealed.look(now).is_err());
        assert!(!sealed.come_to_rest(Duration::ZERO));
        drop(keeper);
        assert!(!sealed.come_to_rest(Duration::ZERO));
        drop(last);
        assert!(sealed.come_to_rest(Duration::ZERO));
    }
}

#[test]
fn a_half_closed_connection_cannot_give_the_decoder_back() {
    let (mut sealed, other, keeper) = sealed();
    let now = Instant::now();
    add(&mut sealed, 0, false, now);
    sealed.look(now).unwrap();
    let end = keeper.question().unwrap().end;
    keeper.0.shutdown(std::net::Shutdown::Write).unwrap();
    assert!(!sealed.come_to_rest(Duration::ZERO));
    assert!(!other.work(end).unwrap().is_real);
    assert!(sealed.come_to_rest(Duration::ZERO));
}

#[test]
fn a_seek_waits_for_the_sealed_side_and_nothing_old_is_decrypted_after_it() {
    let (mut sealed, other, keeper) = sealed();
    let now = Instant::now();
    let start = sealed.first;
    for pts in [0, 40, 80] {
        add(&mut sealed, pts, false, now);
    }
    // Nobody is at work yet.
    assert!(sealed.come_to_rest(Duration::ZERO));
    assert_eq!((sealed.first, sealed.due().first()), (start, None));
    for pts in [0, 40, 80] {
        add(&mut sealed, pts, false, now);
    }
    sealed.look(now).unwrap();
    let end = keeper.question().unwrap().end;
    assert!(other.work(end).unwrap().is_real);
    for _ in 0..2 {
        assert!(!sealed.come_to_rest(Duration::ZERO));
    }
    // The next movie has to wait, and the rest of the last one only takes its turn.
    assert!(sealed.add(picture(0), QUEUE, None, now).is_err());
    assert!(!other.work(end).unwrap().is_real && !other.work(end).unwrap().is_real);
    // What the answer says about the last movie does not count for the next one.
    keeper.answer(Opened::Expired(seal(0, 16).name()));
    assert!(sealed.come_to_rest(Duration::ZERO) && sealed.first == start);
    add(&mut sealed, 500, false, now);
    assert_eq!(sealed.look(now).unwrap(), None);
    assert!(other.work(keeper.question().unwrap().end).unwrap().is_real);
    assert_eq!(take(&mut sealed, now), [500]);
}

#[test]
fn the_next_movie_begins_when_the_sealed_side_has_answered() {
    let (mut sealed, _other, keeper) = sealed();
    let now = Instant::now();
    add(&mut sealed, 0, false, now);
    sealed.look(now).unwrap();
    // The program of another run has to wait as well.
    let (opener, later) = Opener::pair().unwrap();
    let (mut opener, later) = (Some(opener), Keeper::new(later));
    sealed.connect(&mut opener);
    assert!(opener.is_some() && !sealed.come_to_rest(Duration::from_millis(1)));
    let answer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        keeper.answer(Opened::All);
        keeper
    });
    assert!(sealed.come_to_rest(LIMIT) && now.elapsed() < LIMIT);
    sealed.connect(&mut opener);
    assert!(opener.is_none());
    drop(answer.join().unwrap());
    add(&mut sealed, 0, false, now);
    sealed.look(now).unwrap();
    assert!(later.question().is_some());
}
