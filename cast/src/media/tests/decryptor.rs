// SPDX-License-Identifier: GPL-2.0-or-later
//! The sound of a protected film on both of its ways through this library, as the receiver sends it:
//! first to its decryptor, then without its seal to the decoder. Nothing gets decrypted here.
use super::super::decryptor::{self, Decryptor, Delegate as Hears, Passed, take};
use super::frames::{AAC, DOLBY, PLUS, aac, configure_at, play};
use super::protected::{AES_CBC, AES_CTR, LOCK, Lock, PLAYREADY, locked, seal};
use super::*;
use lumo_line::cast::seal::KeyName;
use lumo_line::cast::sound::{Code, unpack};

type Listener = Object<Hears, Vec<bool>>;

unsafe extern "C" fn can_go_on(_: This, _: i32) {
    panic!("no packet has to wait");
}
unsafe extern "C" fn is_done(this: This, success: bool) {
    unsafe { (*this.cast::<Listener>()).data.push(success) };
}
static HEARS: Hears = Hears { can_go_on, is_done };

/// The receiver's side of a decryptor, with every answer so far.
struct Trick {
    object: This,
    listener: Box<Listener>,
}

impl Trick {
    fn new(scheme: i32) -> Self {
        let object = decryptor::create(scheme, null_mut());
        let mut listener = Box::new(Listener {
            calls: &HEARS,
            data: Vec::new(),
        });
        unsafe { (Self::calls(object).set_delegate)(object, ptr(&mut *listener)) };
        Self { object, listener }
    }

    fn calls(object: This) -> &'static Decryptor {
        unsafe { &**object.cast::<*const Decryptor>() }
    }

    fn push(&mut self, buffer: This) -> i32 {
        unsafe { (Self::calls(self.object).push)(self.object, buffer, null_mut()) }
    }

    fn send(&mut self, lock: Lock, pts: i64, bytes: &[u8], parts: &[[u32; 2]]) -> i32 {
        locked(lock, pts, bytes, parts, |buffer| self.push(buffer))
    }
}

impl Drop for Trick {
    fn drop(&mut self) {
        unsafe { (Self::calls(self.object).free)(self.object) };
    }
}

fn arrives(t: &Trial, pts: i64, bytes: &[u8]) -> i32 {
    unsafe { push(t.audio, ptr(&mut Packet::new(pts, bytes))) }
}

#[test]
fn a_frame_finds_its_seal_again_at_the_decoder() {
    let mut t = play(AAC, 0);
    let mut trick = Trick::new(AES_CTR);
    // A film can begin in the clear, and that also goes through here.
    let open = aac();
    assert_eq!(trick.push(ptr(&mut Packet::new(0, &open))), SUCCESS);
    assert_eq!(arrives(&t, 0, &open), SUCCESS);
    let message = t.take();
    assert!(!message.is_sealed && message.data == open);
    for pts in [23_219, 46_438] {
        let frame = aac();
        let parts = [[7, frame.len() as u32 - 7]];
        assert_eq!(trick.send(LOCK, pts, &frame, &parts), SUCCESS);
        assert_eq!(arrives(&t, pts, &frame), SUCCESS);
        let mut message = t.take();
        assert_eq!((message.kind, message.pts), (Kind::Frame, pts));
        assert!(message.is_sealed);
        let (_, taken) = unpack(&mut message.data).unwrap();
        assert_eq!((message.data, taken), (frame, seal(&parts, 256)));
    }
    let mut end = Packet::new(0, &[]);
    end.eos = true;
    assert_eq!(trick.push(ptr(&mut end)), SUCCESS);
    // The receiver counts on one answer for each of them, whatever it was.
    assert_eq!(trick.listener.data, [true; 4]);
}

#[test]
fn dolby_frames_go_by_the_description_of_the_stream() {
    for (codec, code) in [(DOLBY, Code::DolbyDigital), (PLUS, Code::DolbyDigitalPlus)] {
        let mut t = play(codec, 0);
        let mut trick = Trick::new(AES_CTR);
        // All of it is encrypted, also its head.
        let frame = [0xee; 768];
        assert_eq!(trick.send(LOCK, 32_000, &frame, &[[0, 768]]), SUCCESS);
        assert_eq!(arrives(&t, 32_000, &frame), SUCCESS);
        let (known, _) = unpack(&mut t.take().data).unwrap();
        assert_eq!((known.code, known.span()), (code, 32_000));
        // The filter for the speakers has to know the rate, and here nobody could check it.
        let mut t = Trial::new();
        assert!(configure_at(&t, codec, 6, 44_100));
        assert_eq!(trick.send(LOCK, 0, &frame, &[[0, 768]]), SUCCESS);
        assert_eq!(arrives(&t, 0, &frame), FAILED);
        assert!(t.takes_nothing());
    }
}

#[test]
fn encrypted_bytes_never_become_plain_sound() {
    let frame = aac();
    let parts = [[7, 249]];
    // The receiver has decoded it by itself, and comes with something else.
    let mut t = Trial::new();
    let mut trick = Trick::new(AES_CTR);
    t.output.borrow_mut().has_refused_aac = true;
    assert_eq!(trick.send(LOCK, 0, &frame, &parts), SUCCESS);
    let noise = [0x55; 3840];
    for _ in 0..2 {
        assert_eq!(arrives(&t, 0, &noise), FAILED);
    }
    // The next packet ends the film as well.
    assert_eq!(trick.send(LOCK, 23_219, &frame, &parts), FAILED);
    assert_eq!(trick.listener.data, [true, false]);
    assert!(t.takes_nothing());
    // At the next try, the TV gets the frames.
    assert!(!t.output.borrow().has_refused_aac);
    drop(trick);
    assert_eq!(arrives(&t, 0, &noise), FAILED);
    assert!(t.takes_nothing());
    unsafe { stop(t.backend) };
    assert_eq!(t.take().kind, Kind::Stop);
    assert!(unsafe { start(t.backend, 0) });
    assert_eq!(t.take().kind, Kind::Start);
    assert_eq!(arrives(&t, 0, &noise), SUCCESS);
    // The same bytes with a seal, at a decoder that is open for samples.
    let mut trick = Trick::new(AES_CTR);
    assert_eq!(trick.send(LOCK, 40_000, &frame, &parts), SUCCESS);
    assert_eq!(arrives(&t, 40_000, &frame), FAILED);
}

#[test]
fn an_unsupported_packet_cannot_be_retried_as_plain_samples() {
    let mut t = Trial::new();
    let frame = aac();
    let mut trick = Trick::new(AES_CTR);
    assert_eq!(trick.send(LOCK, 0, &frame, &[[7, 249]]), SUCCESS);
    assert_eq!(arrives(&t, 0, &frame), FAILED);
    // The first failure used the saved seal. Retrying the same bytes
    // must never deliver them as a block of uncompressed samples.
    assert_eq!(arrives(&t, 0, &frame), FAILED);
    assert!(t.takes_nothing());
}

#[test]
fn only_an_explicitly_clear_frame_can_follow_a_sealed_one() {
    for explicit in [false, true] {
        let mut t = play(AAC, 0);
        let frame = aac();
        let mut trick = Trick::new(AES_CTR);
        assert_eq!(trick.send(LOCK, 0, &frame, &[[7, 249]]), SUCCESS);
        assert_eq!(arrives(&t, 0, &frame), SUCCESS);
        assert!(t.take().is_sealed);
        // The same address, length and timestamp are possible on a retry.
        if explicit {
            assert_eq!(trick.push(ptr(&mut Packet::new(0, &frame))), SUCCESS);
            assert_eq!(arrives(&t, 0, &frame), SUCCESS);
            assert!(!t.take().is_sealed);
        } else {
            assert_eq!(arrives(&t, 0, &frame), FAILED);
            assert!(t.takes_nothing());
        }
    }
}

#[test]
fn an_empty_buffer_or_the_end_cannot_discard_an_outstanding_seal() {
    let frame = aac();
    for end in [false, true] {
        let mut t = play(AAC, 0);
        let mut trick = Trick::new(AES_CTR);
        assert_eq!(trick.send(LOCK, 0, &frame, &[[7, 249]]), SUCCESS);
        let mut empty = Packet::new(0, &[]);
        empty.eos = end;
        assert_eq!(unsafe { push(t.audio, ptr(&mut empty)) }, FAILED);
        assert_eq!(empty.reads, 0);
        drop(trick);
        assert_eq!(arrives(&t, 0, &frame), FAILED);
        assert!(t.takes_nothing());
    }
}

#[test]
fn a_protected_packet_cannot_skip_the_first_call() {
    let mut t = Trial::new();
    let frame = aac();
    let status = locked(LOCK, 0, &frame, &[[7, 249]], |buffer| unsafe {
        push(t.audio, buffer)
    });
    assert_eq!(status, FAILED);
    assert_eq!(arrives(&t, 0, &frame), FAILED);
    assert!(t.takes_nothing());
}

#[test]
fn a_clear_packet_cannot_displace_one_that_has_not_arrived() {
    let frame = aac();
    let mut trick = Trick::new(AES_CTR);
    assert_eq!(trick.send(LOCK, 0, &frame, &[[7, 249]]), SUCCESS);
    assert_eq!(trick.push(ptr(&mut Packet::new(1, &frame))), FAILED);
    assert_eq!(trick.listener.data, [true, false]);
}

#[test]
fn a_seek_forgets_what_was_on_its_way() {
    let frame = aac();
    let packet = (frame.as_ptr() as usize, frame.len(), 0);
    let mut old = Trick::new(AES_CTR);
    assert_eq!(old.send(LOCK, 0, &frame, &[[7, 249]]), SUCCESS);
    let other = Trick::new(AES_CTR);
    // Only the end of the object that has it does that.
    drop(other);
    let (at, length, _) = packet;
    for wrong in [(at + 1, length, 0), (at, length - 1, 0), (at, length, 1)] {
        assert_eq!(take(wrong), Passed::Lost);
    }
    drop(old);
    assert_eq!(take(packet), Passed::Clear);
}

#[test]
fn only_widevine_with_the_usual_scheme_goes_on() {
    let frame = aac();
    let parts = [[7, 249]];
    let another = Lock {
        system: PLAYREADY,
        ..LOCK
    };
    let pattern = Lock {
        pattern: [1, 9],
        ..LOCK
    };
    for (scheme, lock) in [(AES_CBC, LOCK), (AES_CTR, another), (AES_CTR, pattern)] {
        let mut trick = Trick::new(scheme);
        assert_eq!(trick.send(lock, 0, &frame, &parts), FAILED);
        assert_eq!(trick.listener.data, [false]);
        assert_eq!(take((0, 0, 0)), Passed::Clear);
    }
}

#[test]
fn the_sound_hears_of_an_old_licence_if_the_pictures_have_none() {
    let mut t = play(AAC, 0);
    let mut trick = Trick::new(AES_CTR);
    let frame = aac();
    assert_eq!(trick.send(LOCK, 0, &frame, &[[7, 249]]), SUCCESS);
    assert_eq!(arrives(&t, 0, &frame), SUCCESS);
    let name = KeyName::new(b"a key").unwrap();
    t.base.send(&Message::of_key(2, name)).unwrap();
    unsafe { now(t.backend) };
    assert!(schedule(&unsafe { owner(t.backend) }.session));
    tick(&mut t.tasks);
    let events = std::mem::take(&mut t.sound.data.events);
    assert_eq!(events, [Event::Key(b"a key".to_vec(), EXPIRED)]);
    assert!(t.picture.data.events.is_empty());
}
