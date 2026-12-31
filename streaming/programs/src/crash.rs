// SPDX-License-Identifier: GPL-2.0-or-later
//! Says where a program stopped, before the program's own handler gets the signal.
//!
//! Both programs only name the signal and one address, and nobody can look into them on a TV. They set
//! their handlers with `sigaction`. This library comes before the C library in their order, so they
//! find the one in here. For the signals of a crash it keeps the program's handler, puts `stopped` in
//! its place and passes the signal on. Everything else goes to the C library as it is.
//!
//! The line has places in files, each as the distance from the file's beginning in memory, and what the
//! memory there may be used for. It has nothing of what is in the memory. `stopped` can come in the
//! middle of anything, so it takes no memory and waits for no lock.
use libc::sigaction as Action;
use std::cell::UnsafeCell;
use std::ffi::c_int;
use std::fmt::{Display, Formatter, Result, Write};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// The signals of a crash.
const WATCHED: [c_int; 5] = [
    libc::SIGSEGV,
    libc::SIGBUS,
    libc::SIGILL,
    libc::SIGFPE,
    libc::SIGABRT,
];

/// A handler can go on after a signal, and the log is small.
const LINES: u32 = 4;
static TOLD: AtomicU32 = AtomicU32::new(0);

/// The program's own handler for one of them.
struct Theirs(UnsafeCell<Option<Action>>);
// SAFETY: a program sets its handlers once at its start, while it has one thread.
unsafe impl Sync for Theirs {}
static THEIRS: [Theirs; WATCHED.len()] = [const { Theirs(UnsafeCell::new(None)) }; WATCHED.len()];

unsafe extern "C" {
    /// The C library's own name for the same function.
    fn __sigaction(signal: c_int, new: *const Action, old: *mut Action) -> c_int;
}

#[cfg_attr(target_arch = "arm", unsafe(no_mangle))]
unsafe extern "C" fn sigaction(signal: c_int, new: *const Action, old: *mut Action) -> c_int {
    let slot = WATCHED.iter().position(|it| *it == signal);
    // SAFETY: the program passes one action or none in both places. See `Theirs` for the slot.
    unsafe {
        let Some(theirs) = slot.map(|at| THEIRS[at].0.get()) else {
            return __sigaction(signal, new, old);
        };
        let before = *theirs;
        let handler = new.as_ref().map(|new| new.sa_sigaction);
        let result = match handler {
            None => __sigaction(signal, new, old),
            Some(libc::SIG_DFL | libc::SIG_IGN) => {
                *theirs = None;
                __sigaction(signal, new, old)
            }
            Some(_) => {
                *theirs = Some(*new);
                let mut ours = *new;
                ours.sa_sigaction = stopped as *const () as usize;
                ours.sa_flags |= libc::SA_SIGINFO;
                __sigaction(signal, &raw const ours, old)
            }
        };
        // The program gets back what it has set itself.
        if let (0, Some(old), Some(before)) = (result, old.as_mut(), before) {
            *old = before;
        }
        result
    }
}

unsafe extern "C" fn stopped(
    signal: c_int,
    info: *mut libc::siginfo_t,
    context: *mut libc::c_void,
) {
    // SAFETY: the kernel passes both. The program's handler gets what it asked for.
    unsafe {
        #[cfg(target_arch = "arm")]
        {
            let error = *libc::__errno_location();
            let at = &(*context.cast::<libc::ucontext_t>()).uc_mcontext;
            tell(
                signal,
                [
                    at.arm_pc as usize,
                    at.arm_lr as usize,
                    (*info).si_addr() as usize,
                ],
            );
            *libc::__errno_location() = error;
        }
        let slot = WATCHED.iter().position(|it| *it == signal);
        let Some(theirs) = slot.and_then(|at| *THEIRS[at].0.get()) else {
            return;
        };
        if theirs.sa_flags & libc::SA_SIGINFO != 0 {
            let call: unsafe extern "C" fn(c_int, *mut libc::siginfo_t, *mut libc::c_void) =
                std::mem::transmute(theirs.sa_sigaction);
            call(signal, info, context);
        } else {
            let call: unsafe extern "C" fn(c_int) = std::mem::transmute(theirs.sa_sigaction);
            call(signal);
        }
    }
}

/// Write one line about these three places: the step, the one it goes back to, and the memory it wanted.
#[cfg_attr(not(target_arch = "arm"), expect(dead_code))]
fn tell(signal: c_int, places: [usize; 3]) {
    if TOLD.fetch_add(1, Relaxed) >= LINES {
        return;
    }
    let mut maps = Maps::new(places);
    // SAFETY: the name ends with a 0, and the kernel writes only within the length of the part.
    unsafe {
        let file = libc::open(
            c"/proc/self/maps".as_ptr(),
            libc::O_RDONLY | libc::O_CLOEXEC,
        );
        let mut part = [0; 512];
        while let Ok(length @ 1..) =
            usize::try_from(libc::read(file, part.as_mut_ptr().cast(), part.len()))
        {
            part[..length].iter().for_each(|byte| maps.take(*byte));
        }
        libc::close(file);
    }
    let [step, back, memory] = maps.found;
    let mut line = Text::<400>::default();
    let _ = writeln!(
        line,
        "lumo-programs: signal {signal}: step {step}, back to {back}, memory {memory}"
    );
    // SAFETY: the kernel reads only so many bytes.
    unsafe { libc::write(2, line.bytes.as_ptr().cast(), line.length) };
}

/// A text that takes no memory from the heap. What has no room is left out.
#[derive(Clone, Copy)]
struct Text<const ROOM: usize> {
    bytes: [u8; ROOM],
    length: usize,
}
impl<const ROOM: usize> Default for Text<ROOM> {
    fn default() -> Self {
        Self {
            bytes: [0; ROOM],
            length: 0,
        }
    }
}
impl<const ROOM: usize> Text<ROOM> {
    fn push(&mut self, byte: u8) {
        if let Some(place) = self.bytes.get_mut(self.length) {
            *place = byte;
            self.length += 1;
        }
    }
    fn bytes(&self) -> &[u8] {
        &self.bytes[..self.length]
    }
}
impl<const ROOM: usize> Write for Text<ROOM> {
    fn write_str(&mut self, text: &str) -> Result {
        text.bytes().for_each(|byte| self.push(byte));
        Ok(())
    }
}

/// Where an address belongs.
#[derive(Clone, Copy)]
struct Place {
    address: usize,
    /// How far into the file, its name without the folder, and what the memory is for, as in `r-xp`.
    found: Option<(usize, Text<40>, [u8; 4])>,
}
impl Display for Place {
    fn fmt(&self, to: &mut Formatter) -> Result {
        let Some((from, name, rights)) = &self.found else {
            return write!(to, "{:#x} nowhere", self.address);
        };
        let [name, rights] =
            [name.bytes(), rights].map(|it| std::str::from_utf8(it).unwrap_or("?"));
        match name {
            "" => write!(to, "{:#x} of no file ({rights})", self.address),
            _ => write!(to, "{name} {from:#x} ({rights})"),
        }
    }
}

/// Goes through the kernel's list of what is where, byte by byte.
struct Maps {
    line: Text<256>,
    /// The file of the line before and where its first part begins.
    file: (Text<40>, usize),
    found: [Place; 3],
}
impl Maps {
    fn new(places: [usize; 3]) -> Self {
        Self {
            line: Text::default(),
            file: Default::default(),
            found: places.map(|address| Place {
                address,
                found: None,
            }),
        }
    }

    fn take(&mut self, byte: u8) {
        if byte != b'\n' {
            return self.line.push(byte);
        }
        let line = std::mem::take(&mut self.line);
        let _ = self.look(line.bytes());
    }

    /// `START-END RIGHTS OFFSET DEVICE NUMBER   PATH`, the first two and the offset in hexadecimal digits.
    fn look(&mut self, line: &[u8]) -> Option<()> {
        let mut parts = std::str::from_utf8(line).ok()?.split_ascii_whitespace();
        let (start, end) = parts.next()?.split_once('-')?;
        let [start, end] = [start, end].map(|it| usize::from_str_radix(it, 16).ok());
        let (start, end) = (start?, end?);
        let rights = parts.next()?.as_bytes().try_into().ok()?;
        let path = parts.nth(3).unwrap_or("");
        let mut name = Text::default();
        name.write_str(path.rsplit('/').next()?).ok()?;
        if name.bytes().is_empty() || name.bytes() != self.file.0.bytes() {
            self.file = (name, start);
        }
        for place in &mut self.found {
            if (start..end).contains(&place.address) {
                place.found = Some((place.address - self.file.1, name, rights));
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_gets_the_name_of_its_file_and_the_distance_from_its_beginning() {
        let mut maps = Maps::new([0xb628_6ae4, 0x0040_1000, 0xbeef_0010]);
        let list = "00400000-00500000 r-xp 00000000 b3:05 12         /system/bin/a/netflix\n\
            b627b000-b628c000 r--p 00000000 b3:06 77         /x/programs/libprograms.so\n\
            b628c000-b630d000 r-xp 00011000 b3:06 77         /x/programs/libprograms.so\n\
            b630d000-b630e000 rw-p 00000000 00:00 0 \n\
            beef0000-bef11000 rw-p 00000000 00:00 0          [stack]\n";
        list.bytes().for_each(|byte| maps.take(byte));
        let [step, back, memory] = maps.found.map(|place| place.to_string());
        assert_eq!(step, "libprograms.so 0xbae4 (r--p)");
        assert_eq!(back, "netflix 0x1000 (r-xp)");
        assert_eq!(memory, "[stack] 0x10 (rw-p)");
        // A later part of the same file counts from its first one.
        let mut maps = Maps::new([0xb628_d010, 0xb630_d004, 0x10]);
        list.bytes().for_each(|byte| maps.take(byte));
        let [step, back, memory] = maps.found.map(|place| place.to_string());
        assert_eq!(step, "libprograms.so 0x12010 (r-xp)");
        assert_eq!(back, "0xb630d004 of no file (rw-p)");
        assert_eq!(memory, "0x10 nowhere");
    }

    static HEARD: AtomicU32 = AtomicU32::new(0);
    extern "C" fn heard(signal: c_int) {
        HEARD.store(signal as u32, Relaxed);
    }

    #[test]
    fn the_programs_own_handler_still_gets_the_signal_and_is_still_its_own() {
        // SAFETY: the test sets the handler of one signal, raises it, and sets the old one again.
        unsafe {
            let mut new: Action = std::mem::zeroed();
            new.sa_sigaction = heard as *const () as usize;
            let (mut old, mut now): (Action, Action) = std::mem::zeroed();
            assert_eq!(sigaction(libc::SIGFPE, &raw const new, &raw mut old), 0);
            assert_eq!(sigaction(libc::SIGFPE, std::ptr::null(), &raw mut now), 0);
            assert_eq!((now.sa_sigaction, now.sa_flags), (new.sa_sigaction, 0));
            libc::raise(libc::SIGFPE);
            assert_eq!(HEARD.load(Relaxed) as c_int, libc::SIGFPE);
            assert_eq!(
                sigaction(libc::SIGFPE, &raw const old, std::ptr::null_mut()),
                0
            );
        }
    }
}
