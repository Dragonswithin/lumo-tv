// SPDX-License-Identifier: GPL-2.0-or-later
//! `libwebcrypto.so webcrypto FOLDER PROGRAM`: the helper, the only process with the maker's libraries
//! for this and with the chip's devices. FOLDER has those libraries, PROGRAM is the maker's signed
//! program for the sealed part of the chip. The connection to the Netflix program is standard input.
//!
//! It answers the questions of `wire` for one program, one at a time, and ends when that one is gone.
//! It opens the devices and then has the kernel refuse all that it does not need, before it reads the
//! first question. It loads only the signed program that it was started with, into one slot, and sends
//! only orders of the form that the program uses, about memory that it has given out itself. It logs
//! names of calls and results, never what goes through.
//!
//! This is no program of its own. The maker's libraries need the TV's C library, as this one does, and
//! the loader of the TV starts a library as well as a program if it has a first step, see `start`.
// This helper takes the longer list, so the short way in is not used.
#[cfg_attr(target_arch = "arm", allow(dead_code))]
#[path = "../../cast/src/sealed/filter.rs"]
mod filter;

use crate::wire::{
    self, FAILED, MOST_ALL, MOST_ONE, NOT_YET, OK, ORDER, PART, PIECES, REPLIES, SLOT, ask,
};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fmt::Arguments;
use std::fs;
use std::io::{Error, Result, Write};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The word that asks for this, and the name of the process.
const WORD: &CStr = c"webcrypto";
const NAME: &CStr = c"lumo-webcrypto";
/// The TV's log is small.
const LINES: u32 = 100;
/// How long the signed program may take to begin, and how often to look. The original looks once, right
/// after loading. A person waits for the first picture meanwhile, so more makes no sense.
const BEGINNING: Duration = Duration::from_secs(2);
const LOOK_AGAIN: Duration = Duration::from_millis(5);
/// The orders that the driver of the chip's memory takes besides those of `filter`: get, give back,
/// begin, the address, the caches, which processor this is and whether the other is there.
#[cfg_attr(not(target_arch = "arm"), allow(dead_code))]
const MEMORY_ORDERS: [u32; 10] = [
    0xc004_7f10,
    0x4004_7f11,
    0xc004_7f13,
    0xc004_7f14,
    0x8004_7f17,
    0x8004_7f18,
    0x8004_7f34,
    0xc004_7f21,
    0x4004_7f02,
    0xc004_7f03,
];

fn say(text: Arguments) {
    static SAID: AtomicU32 = AtomicU32::new(0);
    if SAID.fetch_add(1, Relaxed) >= LINES {
        return;
    }
    // Without any memory from the heap, because `filter` can call this at any time.
    let mut line = [0; 160];
    let mut rest = &mut line[..];
    let _ = writeln!(rest, "lumo-webcrypto: {text}");
    let length = 160 - rest.len();
    // SAFETY: the kernel only reads so many bytes.
    unsafe { libc::write(2, line.as_ptr().cast(), length) };
}

/// The maker's functions that do the work.
trait Maker {
    /// New memory of the chip and its address.
    fn malloc(&mut self, length: usize) -> Option<(*mut u8, u32)>;
    fn free(&mut self, memory: *mut u8);
    fn load(&mut self, address: u32, length: usize, slot: u32) -> u32;
    fn unload(&mut self, slot: u32) -> u32;
    fn send(&mut self, channel: u32, order: &[u32; ORDER]) -> u32;
    fn get(&mut self, channel: u32, reply: &mut [u32; ORDER]) -> u32;
}

struct Piece {
    memory: *mut u8,
    address: u32,
    length: usize,
}

impl Piece {
    /// The place for `length` bytes this far in, if the piece has it.
    fn place(&self, from: u32, length: usize) -> Option<*mut u8> {
        let from = from as usize;
        (from.checked_add(length)? <= self.length).then(|| self.memory.wrapping_add(from))
    }
}

struct Helper<M> {
    maker: M,
    program: Vec<u8>,
    pieces: Vec<Piece>,
    is_loaded: bool,
}

impl<M: Maker> Helper<M> {
    fn new(maker: M, program: Vec<u8>) -> Self {
        Self {
            maker,
            program,
            pieces: Vec::new(),
            is_loaded: false,
        }
    }

    fn piece(&self, address: u32) -> Option<&Piece> {
        self.pieces.iter().find(|piece| piece.address == address)
    }

    fn malloc(&mut self, length: usize) -> u32 {
        let used: usize = self.pieces.iter().map(|piece| piece.length).sum();
        if length == 0
            || length > MOST_ONE
            || used + length > MOST_ALL
            || self.pieces.len() >= PIECES
        {
            return 0;
        }
        let Some((memory, address)) = self.maker.malloc(length) else {
            say(format_args!("Malloc fails"));
            return 0;
        };
        // SAFETY: the memory has this length.
        unsafe { memory.write_bytes(0, length) };
        self.pieces.push(Piece {
            memory,
            address,
            length,
        });
        address
    }

    fn free(&mut self, address: u32) {
        if let Some(at) = self
            .pieces
            .iter()
            .position(|piece| piece.address == address)
        {
            let piece = self.pieces.remove(at);
            self.maker.free(piece.memory);
        }
    }

    fn load(&mut self, slot: u32) -> u32 {
        if slot != SLOT {
            return FAILED;
        }
        let length = self.program.len();
        let Some((memory, address)) = self.maker.malloc(length) else {
            say(format_args!("Malloc fails for the signed program"));
            return FAILED;
        };
        // SAFETY: the memory has this length, and the program is elsewhere.
        unsafe { memory.copy_from_nonoverlapping(self.program.as_ptr(), length) };
        let result = self.maker.load(address, length, slot);
        self.maker.free(memory);
        say(format_args!("load_xtask answers {result}"));
        self.is_loaded = result == OK;
        result
    }

    /// An order is only sent about memory that this process has given out.
    fn send(&mut self, channel: u32, order: &[u8]) -> u32 {
        let Some(order) = wire::words(order) else {
            return FAILED;
        };
        let [first, address, length, last] = order;
        let is_ours = self.pieces.iter().any(|piece| {
            let start = u64::from(piece.address);
            let end = start + piece.length as u64;
            u64::from(address) >= start && u64::from(address) + u64::from(length) <= end
        });
        if channel != SLOT || first != 0 || last != 0 || !is_ours || !self.is_loaded {
            say(format_args!("an order of another form is not sent"));
            return FAILED;
        }
        let result = self.maker.send(channel, &order);
        if result != OK {
            say(format_args!("send_command answers {result}"));
        }
        result
    }

    fn answer(&mut self, question: &[u8]) -> Vec<u8> {
        let word = |number: u32| number.to_le_bytes().to_vec();
        let Some(([what, first, second, third], bytes)) = wire::read(question) else {
            return word(FAILED);
        };
        match what {
            ask::MALLOC => word(self.malloc(first as usize)),
            ask::FREE => {
                self.free(first);
                word(OK)
            }
            ask::WRITE => {
                let place = self
                    .piece(first)
                    .and_then(|it| it.place(second, bytes.len()));
                let Some(place) = place else {
                    return word(FAILED);
                };
                // SAFETY: `place` has room for the bytes, which are elsewhere.
                unsafe { place.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
                word(OK)
            }
            ask::READ => {
                let length = third as usize;
                let place = self.piece(first).and_then(|it| it.place(second, length));
                let Some(place) = place.filter(|_| length <= PART) else {
                    return word(FAILED);
                };
                let mut answer = word(OK);
                // SAFETY: `place` has these bytes.
                answer.extend_from_slice(unsafe { std::slice::from_raw_parts(place, length) });
                answer
            }
            ask::LOAD => word(self.load(first)),
            ask::UNLOAD if first == SLOT => {
                let result = self.maker.unload(first);
                say(format_args!("unload_xtask answers {result}"));
                self.is_loaded = false;
                word(result)
            }
            ask::SEND => word(self.send(first, bytes)),
            ask::GET if first == REPLIES && self.is_loaded => {
                let mut reply = [0; ORDER];
                let result = self.maker.get(first, &mut reply);
                if result != OK && result != NOT_YET {
                    say(format_args!("get_command answers {result}"));
                }
                let mut answer = word(result);
                answer.extend(reply.iter().flat_map(|word| word.to_le_bytes()));
                answer
            }
            _ => word(FAILED),
        }
    }

    /// The program is gone.
    fn end(mut self) {
        if self.is_loaded {
            let result = self.maker.unload(SLOT);
            say(format_args!("unload_xtask answers {result}"));
        }
        while let Some(piece) = self.pieces.pop() {
            self.maker.free(piece.memory);
        }
    }
}

// The first step if the loader starts this library. The kernel leaves the number of arguments and then
// the arguments on the stack. The loader has already taken its own ones away.
#[cfg(target_arch = "arm")]
std::arch::global_asm!(
    ".globl lumo_webcrypto_start",
    ".type lumo_webcrypto_start, %function",
    ".arm",
    "lumo_webcrypto_start:",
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
    let word = |i| (count == 4).then(|| unsafe { CStr::from_ptr(*words.add(i)) });
    let (Some(asked), Some(folder), Some(program)) = (word(1), word(2), word(3)) else {
        say(format_args!(
            "this is a library, and the launcher starts it"
        ));
        return 2;
    };
    if asked != WORD {
        return 2;
    }
    match run(folder, program) {
        Ok(()) => 0,
        Err(error) => {
            say(format_args!("{error}"));
            1
        }
    }
}

fn run(folder: &CStr, program: &CStr) -> Result<()> {
    // The second one keeps other programs of the same user away from the registers in here. With the
    // last one this ends even while the chip is at work.
    // SAFETY: the name ends with a 0, and the calls only change this process.
    unsafe {
        libc::prctl(libc::PR_SET_NAME, NAME.as_ptr(), 0, 0, 0);
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0);
    }
    let program = fs::read(program.to_string_lossy().as_ref())?;
    if program.is_empty() || program.len() > MOST_ONE {
        return Err(Error::other("the signed program has a wrong size"));
    }
    let chip = Chip::open(&folder.to_string_lossy())?;
    // From here on, everything comes from outside.
    #[cfg(target_arch = "arm")]
    filter::begin_also(&MEMORY_ORDERS)?;
    let mut helper = Helper::new(chip, program);
    // One byte more than the longest question shows one that is too long.
    let mut room = vec![0; wire::LONGEST + 1];
    loop {
        // SAFETY: the kernel writes only within the length that it gets.
        let got = unsafe { libc::recv(0, room.as_mut_ptr().cast(), room.len(), 0) };
        let Some(length) = usize::try_from(got).ok().filter(|it| *it != 0) else {
            break;
        };
        let answer = helper.answer(&room[..length.min(wire::LONGEST)]);
        // SAFETY: the kernel only reads so many bytes.
        let sent =
            unsafe { libc::send(0, answer.as_ptr().cast(), answer.len(), libc::MSG_NOSIGNAL) };
        if sent < 0 {
            break;
        }
    }
    helper.end();
    Ok(())
}

/// The signed program's two channels, or 0 for one that has not come in time. It makes them itself when
/// it begins, so there are none before it is loaded.
fn channels(mut look: impl FnMut(u32) -> usize, time: Duration) -> [usize; 2] {
    let start = Instant::now();
    loop {
        let found = [look(SLOT), look(REPLIES)];
        if !found.contains(&0) || start.elapsed() >= time {
            return found;
        }
        sleep(LOOK_AGAIN);
    }
}

type Open0 = unsafe extern "C" fn() -> c_int;

/// The maker's functions, with what was opened for them.
struct Chip {
    gbus: usize,
    file: c_int,
    /// Both are 0 as long as no signed program is loaded.
    channels: [usize; 2],
    lookup: unsafe extern "C" fn(usize, u32) -> usize,
    malloc: unsafe extern "C" fn(usize) -> *mut u8,
    address: unsafe extern "C" fn(*const u8) -> u32,
    free: unsafe extern "C" fn(*mut u8),
    load: unsafe extern "C" fn(c_int, u32, usize, u32) -> u32,
    unload: unsafe extern "C" fn(c_int, u32) -> u32,
    send: unsafe extern "C" fn(usize, usize, *const u32, u32) -> u32,
    get: unsafe extern "C" fn(usize, usize, *mut u32, u32) -> u32,
}

/// Open this library of the maker, for good. With `RTLD_GLOBAL` the ones after it find its functions.
fn open(folder: &str, library: &str, reach: c_int) -> Result<*mut c_void> {
    let path = CString::new(format!("{folder}/{library}"))?;
    // This library has functions with the same names for the program. The maker's have to find their
    // own ones first.
    let how = libc::RTLD_NOW | libc::RTLD_DEEPBIND | reach;
    // SAFETY: the name ends with a 0. The reason is a text of the loader until its next call.
    unsafe {
        let library = libc::dlopen(path.as_ptr(), how);
        if library.is_null() {
            let why = libc::dlerror();
            let why = match why.is_null() {
                true => "a library of the maker does not open".into(),
                false => CStr::from_ptr(why).to_string_lossy(),
            };
            return Err(Error::other(why.into_owned()));
        }
        Ok(library)
    }
}

/// A function of this library of the maker.
///
/// # Safety
/// `F` is the type of a function, and the right one for this name.
unsafe fn find<F>(folder: &str, library: &str, name: &str) -> Result<F> {
    let library = open(folder, library, 0)?;
    let name = CString::new(name)?;
    // SAFETY: the name ends with a 0, and the library stays open.
    let found: *mut c_void = unsafe { libc::dlsym(library, name.as_ptr()) };
    if found.is_null() {
        return Err(Error::other(format!("no {}", name.to_string_lossy())));
    }
    // SAFETY: as the caller says, and both have the size of an address.
    Ok(unsafe { std::mem::transmute_copy(&found) })
}

impl Chip {
    fn open(folder: &str) -> Result<Self> {
        const GATE: &str = "libarmorgate.so";
        const LLAD: &str = "libllad.so";
        const CHANNEL: &str = "librmchannel.so";
        const MEMORY: &str = "libCPUComm.so";
        // The library of the channel uses functions of these without naming them all. The original's
        // program is linked with every one, so there they are always found.
        for library in ["libarmorutil.so", LLAD, "libgbus.so"] {
            open(folder, library, libc::RTLD_GLOBAL)?;
        }
        // SAFETY: each type is what the program passes to this name.
        unsafe {
            let llad_open: unsafe extern "C" fn(*const c_char) -> usize =
                find(folder, LLAD, "llad_open")?;
            let gbus_open: unsafe extern "C" fn(usize) -> usize = find(folder, LLAD, "gbus_open")?;
            let armorgate_open: Open0 = find(folder, GATE, "armorgate_open")?;
            let begin: Open0 = find(folder, MEMORY, "Trid_Util_CPUComm_Init")?;
            let llad = llad_open(c"/dev/hidtvreg".as_ptr());
            let gbus = if llad == 0 { 0 } else { gbus_open(llad) };
            let file = armorgate_open();
            if gbus == 0 || file < 0 {
                return Err(Error::other("the devices of the chip do not open"));
            }
            begin();
            Ok(Self {
                gbus,
                file,
                channels: [0; 2],
                lookup: find(folder, CHANNEL, "channel_lookup")?,
                malloc: find(folder, MEMORY, "Trid_Util_CPUComm_Malloc")?,
                address: find(folder, MEMORY, "Trid_Util_CPUComm_Convert2PhyAddr")?,
                free: find(folder, MEMORY, "Trid_Util_CPUComm_Free")?,
                load: find(folder, GATE, "armorgate_authenticate_and_load_xtask")?,
                unload: find(folder, GATE, "armorgate_unload_xtask")?,
                send: find(folder, CHANNEL, "channel_send_command")?,
                get: find(folder, CHANNEL, "channel_get_command")?,
            })
        }
    }
}

// SAFETY for all of these: the words are what the program passes, and the memory is this process's.
impl Maker for Chip {
    fn malloc(&mut self, length: usize) -> Option<(*mut u8, u32)> {
        let memory = unsafe { (self.malloc)(length) };
        if memory.is_null() {
            return None;
        }
        Some((memory, unsafe { (self.address)(memory) }))
    }
    fn free(&mut self, memory: *mut u8) {
        unsafe { (self.free)(memory) };
    }
    fn load(&mut self, address: u32, length: usize, slot: u32) -> u32 {
        let result = unsafe { (self.load)(self.file, address, length, slot) };
        if result == OK {
            let start = Instant::now();
            let (lookup, gbus) = (self.lookup, self.gbus);
            self.channels = channels(|number| unsafe { lookup(gbus, number) }, BEGINNING);
            let there = self
                .channels
                .map(|it| if it == 0 { "missing" } else { "there" });
            let took = start.elapsed().as_millis();
            say(format_args!(
                "after {took} ms: channel {}, replies {}",
                there[0], there[1]
            ));
        }
        result
    }
    fn unload(&mut self, slot: u32) -> u32 {
        self.channels = [0; 2];
        unsafe { (self.unload)(self.file, slot) }
    }
    // The maker's library takes 0 for a channel at the chip's address 0 and would write there.
    fn send(&mut self, _channel: u32, order: &[u32; ORDER]) -> u32 {
        match self.channels[0] {
            0 => FAILED,
            channel => unsafe { (self.send)(self.gbus, channel, order.as_ptr(), 16) },
        }
    }
    fn get(&mut self, _channel: u32, reply: &mut [u32; ORDER]) -> u32 {
        match self.channels[1] {
            0 => FAILED,
            channel => unsafe { (self.get)(self.gbus, channel, reply.as_mut_ptr(), 16) },
        }
    }
}

#[cfg(test)]
mod tests;
