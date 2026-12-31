// SPDX-License-Identifier: GPL-2.0-or-later
//! The receiver's AudioDecryptor, which decrypts nothing.
//!
//! The receiver (Chrome 84) treats the sound of a protected film in another way than its pictures. The
//! description of the sound never says that it is encrypted. Every packet goes through an object from
//! `CreateAudioDecryptor` first, see chromecast/public/media/media_pipeline_backend.h, and then comes to
//! the decoder without its seal, as if it was clear by now. Without that function, the receiver would
//! ask the sealed part of the chip for clear sound in ordinary memory, which nobody here gives out.
//! The older browser of `streaming/media` (Chrome 72) does say in the description that the sound is
//! encrypted, and brings its packets through the same object, see `audio::Audio::open`.
//!
//! The object records whether the packet is clear or has a `Seal` and lets it go on as it is. The
//! receiver brings it to the decoder within the same task, at the same address. There `take` finds the
//! seal again. The base has the packet decrypted in the queue of the TV's decoder.
//!
//! A packet that does not arrive there has gone to the receiver's own decoder for sound. That would
//! play the encrypted bytes, and loudly. Then `take` answers `Passed::Lost` for whatever comes instead,
//! and the next packet is refused here. Both end the film. So no such noise gets out.
//!
//! All of this happens on the receiver's media thread. Only one packet may be between the two calls.
use super::{Buffer, FAILED, SUCCESS, protected};
use crate::cxx::{Table, This, end, free, make};
use crate::say;
use lumo_line::cast::seal::Seal;
use std::cell::{Cell, RefCell};
use std::ptr::null_mut;

/// `MediaPipelineBackend::AudioDecryptor`.
#[repr(C)]
pub(super) struct Decryptor {
    pub end: unsafe extern "C" fn(This) -> This,
    pub free: unsafe extern "C" fn(This),
    pub set_delegate: unsafe extern "C" fn(This, This),
    pub push: unsafe extern "C" fn(This, This, *mut u8) -> i32,
}

/// Its Delegate.
#[repr(C)]
pub(super) struct Delegate {
    /// Only after a push that had to wait. None has to here.
    pub can_go_on: unsafe extern "C" fn(This, i32),
    /// Once for every packet, also for a clear one and for the end.
    pub is_done: unsafe extern "C" fn(This, bool),
}

/// Where a packet is, how long it is and its time.
pub(super) type Packet = (usize, usize, i64);

/// A packet between the two calls, and the object it came through.
struct Waiting {
    owner: u32,
    packet: Packet,
    seal: Option<Seal>,
}

thread_local! {
    static WAITING: RefCell<Option<Waiting>> = const { RefCell::new(None) };
    static OBJECTS: Cell<u32> = const { Cell::new(0) };
}

/// What is known about a packet that comes to the decoder without a seal.
#[derive(Debug, PartialEq)]
pub(super) enum Passed {
    /// No call through an AudioDecryptor.
    Clear,
    /// The packet came through one. Only it can confirm a clear
    /// packet once this stream has carried protected sound.
    Checked(Option<Seal>),
    /// Another one has been here, and nobody knows what has become of it.
    Lost,
}

pub(super) fn waiting() -> bool {
    WAITING.with_borrow(Option::is_some)
}

pub(super) fn take(packet: Packet) -> Passed {
    WAITING.with_borrow_mut(
        |waiting| match waiting.take_if(|waiting| waiting.packet == packet) {
            Some(waiting) => Passed::Checked(waiting.seal),
            None if waiting.is_some() => Passed::Lost,
            None => Passed::Clear,
        },
    )
}

struct Own {
    number: u32,
    delegate: This,
    /// Whether the chip has a way for this kind of encryption.
    is_possible: bool,
}

impl Drop for Own {
    fn drop(&mut self) {
        // After a seek nobody wants what was on its way.
        WAITING.with_borrow_mut(|waiting| waiting.take_if(|it| it.owner == self.number));
    }
}

static CALLS: Table<Decryptor> = Table {
    offset: 0,
    kind: 0,
    calls: Decryptor {
        end,
        free: free::<Decryptor, Own>,
        set_delegate,
        push,
    },
};

/// The receiver needs an object in any case. For another scheme it gets one that refuses.
pub(crate) fn create(scheme: i32) -> This {
    let number = OBJECTS.get().wrapping_add(1);
    OBJECTS.set(number);
    let own = Own {
        number,
        delegate: null_mut(),
        is_possible: protected::licensed(scheme),
    };
    let can = if own.is_possible { "can" } else { "cannot" };
    say(&format!(
        "a decryptor for sound of scheme {scheme}, which {can} be opened"
    ));
    make(&CALLS.calls, own)
}

unsafe fn own<'a>(this: This) -> &'a mut Own {
    // SAFETY: only the table above calls this, for an object from `create`.
    unsafe { &mut (*this.cast::<crate::cxx::Object<Decryptor, Own>>()).data }
}

unsafe extern "C" fn set_delegate(this: This, delegate: This) {
    // SAFETY: a call on a live object.
    unsafe { own(this) }.delegate = delegate;
}

/// The place for clear bytes, the last word, stays as it is: that is where the packet is already.
unsafe extern "C" fn push(this: This, buffer: This, _: *mut u8) -> i32 {
    // SAFETY: a live object, and a buffer that stays for this call. The end has no other valid fields.
    let (own, is_taken) = unsafe {
        let own = own(this);
        if own.delegate.is_null() || buffer.is_null() {
            say("sound not opened: there is nobody to tell, or no packet");
            return FAILED;
        }
        let is_taken = match own.accept(buffer) {
            Ok(()) => true,
            Err(why) => {
                say(&format!("sound not opened: {why}"));
                false
            }
        };
        (own, is_taken)
    };
    let delegate = own.delegate;
    // SAFETY: the receiver has given its delegate before the first packet. At the end it goes on at
    // once from in here, so nothing of this object is used after that.
    unsafe {
        let calls = &**delegate.cast::<*const Delegate>();
        (calls.is_done)(delegate, is_taken);
    }
    if is_taken { SUCCESS } else { FAILED }
}

impl Own {
    /// Whether the packet can go on to the decoder, or why not.
    unsafe fn accept(&self, buffer: This) -> Result<(), String> {
        // SAFETY: as in `push`.
        unsafe {
            let calls = &**buffer.cast::<*const Buffer>();
            if waiting() {
                // Even a clear packet or the end cannot pass one in flight.
                return Err("the packet before has not reached the decoder".into());
            }
            if (calls.eos)(buffer) {
                return Ok(());
            }
            let terms = (calls.encryption)(buffer);
            let size = (calls.size)(buffer);
            let seal = if terms.is_null() {
                if !(calls.context)(buffer).is_null() {
                    return Err("it has a context without terms".into());
                }
                if size == 0 {
                    return Ok(());
                }
                None
            } else {
                if !self.is_possible {
                    return Err("nobody opens this scheme".into());
                }
                if !(1..=lumo_line::cast::sound::LONGEST).contains(&size) {
                    return Err(format!("it has {size} bytes"));
                }
                Some(protected::seal(terms, (calls.context)(buffer), size)?)
            };
            let data = (calls.data)(buffer);
            if data.is_null() {
                return Err("it has no bytes".into());
            }
            let packet = (data as usize, size, (calls.time)(buffer));
            WAITING.with_borrow_mut(|waiting| {
                *waiting = Some(Waiting {
                    owner: self.number,
                    packet,
                    seal,
                });
            });
            Ok(())
        }
    }
}
