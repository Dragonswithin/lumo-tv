// SPDX-License-Identifier: GPL-2.0-or-later
//! `libcast_lumo.so seal LIBRARY`: the process `lumo-cast-seal`, the only one that asks the sealed part
//! of the chip about protected movies. LIBRARY is the maker's for this.
//!
//! The chip has a part that runs its own signed programs and that no other program can look into. One of
//! them is Widevine's. It has the keys, and it opens the pictures inside of the decoder's own memory. The
//! maker's library passes orders to it. That library works in one process at a time, and it has to reach
//! all registers of the chip. The receiver is a browser that the whole home network can talk to, and the
//! base has to go on whatever happens. So the library runs here, without a network and without rights,
//! see `seal` in `lumo-cast`.
//!
//! Two others ask, each on a connection of its own, one question at a time:
//!
//! - The receiver, on the standard input. A question is a call of one of the functions that `licence`
//!   knows, in the form of `licence::form`.
//! - The base, on the standard output. An `Open` says up to where the pictures in its list are to be
//!   opened. These go first, because a movie waits for them.
//!
//! No key and no open picture ever gets here. What passes through is as the service and the chip have
//! wrapped it, and nothing of it goes to a log or a file. The library keeps its table of licences in a
//! folder in memory.
//!
//! This is no program of its own. The maker's library needs the TV's C library, as this one does, and
//! the loader of the TV starts a library as well as a program if it has a first step, see `start`. So both
//! ends of the licence always come from the same release of Lumo.
mod filter;

use crate::licence::form::{self, Call};
use crate::licence::{self, FAILED, LETTERS, LEVEL};
use lumo_line::cast::seal::{Open, Opened};
use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fmt::Arguments;
use std::fs::File;
use std::io::{Error, Result, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, IntoRawFd, OwnedFd};
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering::Relaxed};
use std::time::Duration;

/// The word that asks for this, and the name of the process.
const WORD: &CStr = c"seal";
const NAME: &CStr = c"lumo-cast-seal";
/// So many bytes can be in the name of a key that this library writes, whatever it says before.
const SPARE: usize = 12_000;
/// A page can have the receiver ask as often as it likes, and the TV's log is small.
const LINES: u32 = 100;

/// Where this program's own words go. The maker's library writes to the usual two places.
static LOG: AtomicI32 = AtomicI32::new(2);

fn say(text: Arguments) {
    static SAID: AtomicU32 = AtomicU32::new(0);
    if SAID.fetch_add(1, Relaxed) >= LINES {
        return;
    }
    // Without any memory from the heap, because `filter` can call this at any time.
    let mut line = [0; 160];
    let mut rest = &mut line[..];
    let _ = writeln!(rest, "lumo-cast-seal: {text}");
    let length = 160 - rest.len();
    // SAFETY: the kernel only reads so many bytes.
    unsafe { libc::write(LOG.load(Relaxed), line.as_ptr().cast(), length) };
}

// The first step if the loader starts this library. The kernel leaves the number of arguments and then
// the arguments on the stack. The loader has already taken its own ones away.
#[cfg(target_arch = "arm")]
std::arch::global_asm!(
    ".globl lumo_seal_start",
    ".type lumo_seal_start, %function",
    ".arm",
    "lumo_seal_start:",
    "mov fp, #0",
    "mov lr, #0",
    "ldr r1, [sp], #4",
    "mov r2, sp",
    "push {{r2}}",
    "push {{r0}}",
    "mov r3, #0",
    "push {{r3}}",
    "ldr r0, 2f",
    "1: add r0, pc, r0",
    "bl __libc_start_main",
    "udf #0",
    "2: .word {main} - (1b + 8)",
    main = sym start,
);

#[cfg_attr(not(target_arch = "arm"), expect(dead_code))]
unsafe extern "C" fn start(count: c_int, words: *const *const c_char) -> c_int {
    // SAFETY: the C library passes `count` texts.
    let word = |i| (count == 3).then(|| unsafe { CStr::from_ptr(*words.add(i)) });
    let Some(library) = word(2).filter(|_| word(1) == Some(WORD)) else {
        say(format_args!("this is a library, and `lumo-cast` starts it"));
        return 2;
    };
    match run(library) {
        Ok(()) => 0,
        Err(error) => {
            say(format_args!("{error}"));
            1
        }
    }
}

fn run(library: &CStr) -> Result<()> {
    // The second one keeps other programs of the same user away from the registers in here. With the
    // last one this ends even while the chip is at work, so the next one never finds it still there.
    // SAFETY: the name ends with a 0, and the calls only change this process.
    unsafe {
        libc::prctl(libc::PR_SET_NAME, NAME.as_ptr(), 0, 0, 0);
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0);
    }
    let [receiver, base, log] = [0, 1, 2].map(put_away);
    LOG.store(log?.into_raw_fd(), Relaxed);
    let library = Library::open(library)?;
    // From here on, everything comes from outside.
    filter::begin()?;
    let chip = Chip::new(|name: &CStr| library.find(name));
    serve(&chip, &receiver?, base?);
    if chip.is_running.get() {
        // The library writes its table then, and the sealed program ends.
        chip.call(c"_oecc02", &[]);
    }
    Ok(())
}

/// Give a standard file another number, and leave an empty one in its place.
fn put_away(number: c_int) -> Result<OwnedFd> {
    let nothing = File::options().read(true).write(true).open("/dev/null")?;
    // SAFETY: nothing else in this process uses these numbers yet.
    unsafe {
        let other = libc::fcntl(number, libc::F_DUPFD_CLOEXEC, 3);
        if other < 0 || libc::dup2(nothing.as_raw_fd(), number) < 0 {
            return Err(Error::last_os_error());
        }
        Ok(OwnedFd::from_raw_fd(other))
    }
}

/// Every function of the maker's library takes at most this many words and answers with one. More
/// words than it takes do no harm, because the caller puts them away again.
type Function = unsafe extern "C" fn(
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
) -> usize;

struct Library(*mut c_void);

impl Library {
    fn open(name: &CStr) -> Result<Self> {
        // This library has functions with the same names for the receiver. The maker's has to find its
        // own ones first when it calls one of them.
        let how = libc::RTLD_NOW | libc::RTLD_DEEPBIND;
        // SAFETY: the name ends with a 0, and the library is the maker's.
        let library = unsafe { libc::dlopen(name.as_ptr(), how) };
        if library.is_null() {
            // SAFETY: after a failure this is a text or 0.
            let why = unsafe {
                let why = libc::dlerror();
                (!why.is_null()).then(|| CStr::from_ptr(why).to_string_lossy())
            };
            return Err(Error::other(why.unwrap_or("no library".into())));
        }
        Ok(Self(library))
    }

    fn find(&self, name: &CStr) -> Option<Function> {
        // SAFETY: the library stays open, and `Function` fits all that this program calls there.
        unsafe {
            let found = libc::dlsym(self.0, name.as_ptr());
            (!found.is_null()).then(|| std::mem::transmute::<*mut c_void, Function>(found))
        }
    }
}

/// The maker's functions by their names.
struct Chip<F> {
    find: F,
    /// Whether the sealed program runs. The first function starts it, and the second one ends it.
    is_running: Cell<bool>,
}

impl<F: Fn(&CStr) -> Option<Function>> Chip<F> {
    fn new(find: F) -> Self {
        let chip = Self {
            find,
            is_running: Cell::new(false),
        };
        // The library would write about each of its steps.
        chip.call(c"SetTLog", &[0]);
        chip
    }

    /// Nothing if the library has no such function.
    fn call(&self, name: &CStr, words: &[usize]) -> Option<usize> {
        let function = (self.find)(name)?;
        let mut all = [0; 11];
        all.get_mut(..words.len())?.copy_from_slice(words);
        let [a, b, c, d, e, f, g, h, i, j, k] = all;
        // SAFETY: the words are what `licence` knows about this function, or what is known here.
        Some(unsafe { function(a, b, c, d, e, f, g, h, i, j, k) })
    }

    /// Whether a function may be called now. The library does not expect the others without the sealed
    /// program, and these need nothing of it.
    fn takes(&self, number: u32) -> bool {
        self.is_running.get() || matches!(number, 1 | 22 | LEVEL | 29)
    }

    /// The answer to a question of the receiver.
    fn answer(&self, question: &[u8]) -> Vec<u8> {
        let number = form::number(question).unwrap_or(0);
        let kinds = licence::kinds(number).filter(|_| self.takes(number));
        let call = kinds.and_then(|kinds| Call::read(question, kinds));
        let name = CString::new(format!("_oecc{number:02}")).unwrap_or_default();
        let result = call.and_then(|call| Some((self.call(&name, &call.words)?, call)));
        let Some((result, call)) = result else {
            say(format_args!("a question with the number {number} is wrong"));
            return (FAILED as u32).to_le_bytes().into();
        };
        match number {
            1 => self.is_running.set(result == 0),
            2 => self.is_running.set(false),
            _ => {}
        }
        if number == LEVEL {
            // SAFETY: this function answers with a text that ends with a 0 and stays.
            let text = (result != 0).then(|| unsafe { CStr::from_ptr(result as *const c_char) });
            let text = text.map_or(&[][..], CStr::to_bytes);
            return [&[0; 4], &text[..text.len().min(LETTERS)]].concat();
        }
        if result != 0 && licence::is_result(number) {
            say(format_args!("function {number} answers {result}"));
        }
        call.answer(result as u32)
    }

    /// Have the pictures of the base opened.
    fn open(&self, question: Option<Open>) -> Opened {
        let Some(Open { list, end }) = question.filter(|_| self.is_running.get()) else {
            return Opened::Failed(FAILED as u32);
        };
        let words = [list, end];
        let result = self.call(
            c"OEMCrypto_DecryptWidevineQueue",
            &[words.as_ptr() as usize],
        );
        let result = result.unwrap_or(FAILED) as u32;
        let name = match result {
            Opened::EXPIRED => self.expired(),
            _ => Vec::new(),
        };
        let opened = Opened::new(result, &name);
        if let Opened::Failed(why) = opened {
            say(format_args!("the pictures stay closed: {why}"));
        }
        opened
    }

    /// The name of the key whose time is over.
    fn expired(&self) -> Vec<u8> {
        let mut name = vec![0u8; SPARE];
        let mut length = 0u32;
        self.call(
            c"OEMCrypto_GetExpiredKid",
            &[name.as_mut_ptr() as usize, &raw mut length as usize],
        );
        name.truncate(length as usize);
        name
    }
}

/// Answer both until the receiver is gone. The base can stop asking before.
fn serve<F: Fn(&CStr) -> Option<Function>>(chip: &Chip<F>, receiver: &OwnedFd, base: OwnedFd) {
    // Nothing here has to happen at a certain time.
    const LONG: Duration = Duration::from_secs(3600);
    let mut base = Some(base);
    // One word more than the longest question shows one that is too long.
    let mut room = vec![0; form::LONGEST + 4];
    loop {
        let mut files = vec![receiver.as_fd()];
        files.extend(base.as_ref().map(|base| base.as_fd()));
        let Ok(asks) = lumo_line::wait(&files, LONG) else {
            return;
        };
        if asks.get(1) == Some(&true)
            && let Some(file) = &base
        {
            let is_there = match receive(file.as_fd(), &mut room) {
                Some(question) => {
                    let opened = chip.open(Open::read(question));
                    send(file.as_fd(), &opened.to_bytes())
                }
                None => false,
            };
            if !is_there {
                base = None;
            }
            // Look again before the receiver, whose question can take longer.
            continue;
        }
        if asks[0] {
            let Some(question) = receive(receiver.as_fd(), &mut room) else {
                return;
            };
            if !send(receiver.as_fd(), &chip.answer(question)) {
                return;
            }
        }
    }
}

/// The next message, or nothing if the other end is gone.
fn receive<'a>(file: BorrowedFd, room: &'a mut [u8]) -> Option<&'a [u8]> {
    // SAFETY: the kernel writes only within the length that it gets.
    let got = unsafe { libc::recv(file.as_raw_fd(), room.as_mut_ptr().cast(), room.len(), 0) };
    let length = usize::try_from(got).ok().filter(|length| *length != 0)?;
    Some(&room[..length])
}

fn send(file: BorrowedFd, bytes: &[u8]) -> bool {
    // SAFETY: the kernel only reads so many bytes.
    let sent = unsafe {
        let bytes = (bytes.as_ptr().cast(), bytes.len());
        libc::send(file.as_raw_fd(), bytes.0, bytes.1, libc::MSG_NOSIGNAL)
    };
    sent >= 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::licence::form::Word;
    use lumo_line::cast::seal::Opener;
    use std::cell::RefCell;
    use std::io::ErrorKind;
    use std::thread;

    /// Stands in for one of the maker's functions.
    fn function(address: *const ()) -> Option<Function> {
        // SAFETY: these functions take up to as many words and look at no others.
        Some(unsafe { std::mem::transmute::<*const (), Function>(address) })
    }
    unsafe extern "C" fn nothing() -> usize {
        0
    }
    unsafe extern "C" fn session(out: *mut u32) -> usize {
        unsafe { out.write(5) };
        0
    }
    unsafe extern "C" fn level() -> *const c_char {
        c"L1".as_ptr()
    }
    /// It says no to every key with an odd length.
    unsafe extern "C" fn choose(_session: usize, _name: *const u8, length: usize) -> usize {
        if length.is_multiple_of(2) { 0 } else { 28 }
    }
    /// Its answer is the second word of the order.
    unsafe extern "C" fn open(order: *const [u32; 2]) -> usize {
        let [_, end] = unsafe { *order };
        end as usize
    }
    unsafe extern "C" fn expired(name: *mut u8, length: *mut u32) -> usize {
        unsafe {
            name.write_bytes(7, 16);
            length.write(16);
        }
        0
    }

    fn find(name: &CStr) -> Option<Function> {
        match name.to_bytes() {
            b"_oecc01" | b"_oecc02" => function(nothing as *const ()),
            b"_oecc09" => function(session as *const ()),
            b"_oecc17" => function(choose as *const ()),
            b"_oecc23" => function(level as *const ()),
            b"OEMCrypto_DecryptWidevineQueue" => function(open as *const ()),
            b"OEMCrypto_GetExpiredKid" => function(expired as *const ()),
            _ => None,
        }
    }

    /// With its sealed program at work.
    fn running() -> Chip<fn(&CStr) -> Option<Function>> {
        let chip = Chip::new(find as fn(&CStr) -> Option<Function>);
        assert_eq!(chip.answer(&1u32.to_le_bytes()), [0; 4]);
        chip
    }

    /// The bytes of a question, and its answer read by the other side.
    fn ask(number: u32, words: &[usize], exchange: impl FnOnce(&[u8]) -> Vec<u8>) -> Option<u32> {
        let kinds: &[Word] = licence::kinds(number).unwrap();
        // SAFETY: every test here has what its words say.
        unsafe {
            let question = form::question(number, kinds, words).unwrap();
            form::give(&exchange(&question), kinds, words)
        }
    }

    #[test]
    fn the_maker_s_function_answers_the_receiver() {
        let chip = running();
        let mut number = 0u32;
        let there = |question: &[u8]| chip.answer(question);
        assert_eq!(ask(9, &[&raw mut number as usize], there), Some(0));
        assert_eq!(number, 5);
        for (name, result) in [(&b"four"[..], 0), (b"three", 28)] {
            let words = [5, name.as_ptr() as usize, name.len()];
            assert_eq!(ask(17, &words, there), Some(result));
        }
        assert_eq!(chip.answer(&23u32.to_le_bytes()), b"\0\0\0\0L1");
    }

    #[test]
    fn no_other_function_is_ever_called() {
        let called = RefCell::new(Vec::new());
        let chip = Chip::new(|name: &CStr| {
            called.borrow_mut().push(name.to_owned());
            None
        });
        assert_eq!(called.take(), [c"SetTLog".to_owned()]);
        chip.is_running.set(true);
        // An open picture, ciphers for a page, writing another identity into the chip, no number, and
        // the beginning of a question that has more.
        let no = (FAILED as u32).to_le_bytes();
        for number in [
            0u32, 3, 5, 8, 11, 24, 25, 26, 27, 28, 40, 41, 42, 45, 99, 1000,
        ] {
            assert_eq!(chip.answer(&number.to_le_bytes()), no, "{number}");
        }
        for question in [&[][..], &[1], &[9, 0, 0, 0], &[1, 0, 0, 0, 0, 0, 0, 0]] {
            assert_eq!(chip.answer(question), no);
        }
        assert!(called.borrow().is_empty());
        // One that is right, in a library that does not have it.
        assert_eq!(chip.answer(&1u32.to_le_bytes()), no);
        assert_eq!(called.into_inner(), [c"_oecc01".to_owned()]);
    }

    #[test]
    fn nothing_works_without_the_sealed_program() {
        let chip = Chip::new(find);
        let no = (FAILED as u32).to_le_bytes();
        let open = || chip.open(Some(Open { list: 4, end: 0 }));
        let ask = |number: u32| chip.answer(&number.to_le_bytes());
        // The word behind the number says that there is a place for the answer.
        let session = || chip.answer(&[9u32.to_le_bytes(), [0; 4]].concat());
        for round in 0..2 {
            assert_eq!((session(), ask(2)), (no.into(), no.into()), "{round}");
            assert_eq!(open(), Opened::Failed(FAILED as u32));
            assert_eq!(ask(23), b"\0\0\0\0L1");
            assert_eq!(ask(1), [0; 4]);
            assert_eq!(session(), [0, 0, 0, 0, 5, 0, 0, 0]);
            assert_eq!(open(), Opened::All);
            assert_eq!(ask(2), [0; 4]);
            assert!(!chip.is_running.get());
        }
    }

    #[test]
    fn the_base_hears_whose_time_is_over() {
        let chip = running();
        let list = 0x4000_0000;
        let ask = |end| chip.open(Some(Open { list, end }));
        assert_eq!(ask(0), Opened::All);
        assert_eq!(ask(36), Opened::new(36, &[7; 16]));
        assert!(matches!(ask(36), Opened::Expired(name) if name.as_bytes() == [7; 16]));
        assert_eq!(ask(1), Opened::Failed(1));
        assert_eq!(chip.open(None), Opened::Failed(FAILED as u32));
    }

    #[test]
    fn both_get_answers_until_the_receiver_is_gone() {
        let (receiver, here) = Opener::pair().unwrap();
        let (mut base, there) = Opener::pair().unwrap();
        let helper = thread::spawn(move || serve(&running(), &here, there));
        let mut room = vec![0; 100];
        for round in 1..4 {
            let end = round;
            base.ask(Open { list: 4, end }).unwrap();
            let mut number = 0u32;
            let result = ask(9, &[&raw mut number as usize], |question| {
                assert!(send(receiver.as_fd(), question));
                receive(receiver.as_fd(), &mut room).unwrap().to_vec()
            });
            assert_eq!((result, number), (Some(0), 5));
            // The base was first with its question.
            assert_eq!(base.answer().unwrap(), Some(Opened::Failed(round)));
        }
        // The base can go before, and a question that is too long ends nothing.
        drop(base);
        assert!(send(receiver.as_fd(), &vec![1; form::LONGEST + 100]));
        let answer = receive(receiver.as_fd(), &mut room).unwrap();
        assert_eq!(answer, (FAILED as u32).to_le_bytes());
        drop(receiver);
        helper.join().unwrap();
    }

    #[test]
    fn a_base_without_a_helper_hears_of_it() {
        let (receiver, here) = Opener::pair().unwrap();
        let (mut base, there) = Opener::pair().unwrap();
        drop(receiver);
        serve(&Chip::new(find), &here, there);
        assert_eq!(base.answer().unwrap_err().kind(), ErrorKind::UnexpectedEof);
    }
}
