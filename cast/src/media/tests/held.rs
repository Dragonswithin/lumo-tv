// SPDX-License-Identifier: GPL-2.0-or-later
//! The older browser decrypts ahead, and is held back until the decoder has made room. Clear packets
//! go through its decryptor like sealed ones and wait the same way.
use super::super::decryptor::{self, Decryptor, Delegate as Hears, Passed, take};
use super::super::waiting::ENOUGH;
use super::*;

type Listener = Object<Hears, [usize; 2]>;

unsafe extern "C" fn can_go_on(this: This, status: i32) {
    assert_eq!(status, SUCCESS);
    unsafe { (*this.cast::<Listener>()).data[1] += 1 };
}
unsafe extern "C" fn is_done(this: This, success: bool) {
    assert!(success);
    unsafe { (*this.cast::<Listener>()).data[0] += 1 };
}
static HEARS: Hears = Hears { can_go_on, is_done };

struct Trick {
    object: This,
    listener: Box<Listener>,
}

impl Trick {
    fn new(tasks: &mut Queue) -> Self {
        let object = decryptor::create(1, ptr(tasks));
        let mut listener = Box::new(Listener {
            calls: &HEARS,
            data: [0; 2],
        });
        unsafe { (Self::calls(object).set_delegate)(object, ptr(&mut *listener)) };
        Self { object, listener }
    }

    fn calls(object: This) -> &'static Decryptor {
        unsafe { &**object.cast::<*const Decryptor>() }
    }

    fn push(&mut self, pts: i64) -> i32 {
        let mut packet = Packet::new(pts, &BYTES);
        unsafe { (Self::calls(self.object).push)(self.object, ptr(&mut packet), null_mut()) }
    }

    /// How often it has heard that it can go on.
    fn went_on(&self) -> usize {
        self.listener.data[1]
    }
}

impl Drop for Trick {
    fn drop(&mut self) {
        unsafe { (Self::calls(self.object).free)(self.object) };
    }
}

static BYTES: [u8; 16] = [0; 16];

/// The decoder's side of one packet.
fn arrives(pts: i64) -> Passed {
    take((BYTES.as_ptr() as usize, BYTES.len(), pts))
}

fn tasks() -> Box<Queue> {
    Box::new(Queue {
        calls: &QUEUE,
        data: VecDeque::new(),
    })
}

/// Fill it until it is held, from this time on.
fn fill(trick: &mut Trick, from: i64) -> i64 {
    let mut pts = from;
    loop {
        let status = trick.push(pts);
        pts += 1;
        if status == PENDING {
            return pts;
        }
        assert_eq!(status, SUCCESS);
    }
}

#[test]
fn it_is_held_back_until_the_decoder_has_made_room() {
    let mut tasks = tasks();
    let mut trick = Trick::new(&mut tasks);
    assert_eq!(fill(&mut trick, 0), ENOUGH as i64);
    // Every packet is answered once, also the one that has to wait.
    assert_eq!(trick.listener.data, [ENOUGH, 0]);
    // As in a pause: nothing is taken, and nothing happens.
    assert!(tasks.data.is_empty());
    assert_eq!(arrives(0), Passed::Checked(None));
    // Not from inside of the decoder's push, and only once.
    assert_eq!(trick.went_on(), 0);
    assert_eq!(arrives(1), Passed::Checked(None));
    assert_eq!(tasks.data.len(), 1);
    tick(&mut tasks);
    assert_eq!(trick.went_on(), 1);
    // The next one that fills it waits again.
    let next = ENOUGH as i64;
    assert_eq!(trick.push(next), SUCCESS);
    assert_eq!(trick.push(next + 1), PENDING);
    for pts in 2..next + 2 {
        assert_eq!(arrives(pts), Passed::Checked(None));
    }
    tick(&mut tasks);
    assert_eq!(trick.went_on(), 2);
    assert!(tasks.data.is_empty());
}

#[test]
fn a_freed_decryptor_is_not_called_any_more() {
    let mut tasks = tasks();
    let mut first = Trick::new(&mut tasks);
    fill(&mut first, 0);
    // A seek after the task was posted.
    assert_eq!(arrives(0), Passed::Checked(None));
    assert_eq!(tasks.data.len(), 1);
    drop(first);
    let mut second = Trick::new(&mut tasks);
    fill(&mut second, 1000);
    tick(&mut tasks);
    assert_eq!(second.went_on(), 0);
    assert!(tasks.data.is_empty());
    // And one that is freed while it waits leaves no task behind.
    drop(second);
    assert_eq!(arrives(1000), Passed::Clear);
    assert!(tasks.data.is_empty());
}

#[test]
fn room_from_a_freed_decryptor_lets_another_one_go_on() {
    let mut tasks = tasks();
    let mut old = Trick::new(&mut tasks);
    fill(&mut old, 0);
    let mut new = Trick::new(&mut tasks);
    assert_eq!(new.push(5000), PENDING);
    drop(old);
    assert_eq!(tasks.data.len(), 1);
    tick(&mut tasks);
    assert_eq!(new.went_on(), 1);
    assert_eq!(arrives(5000), Passed::Checked(None));
}
