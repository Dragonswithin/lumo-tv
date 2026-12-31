// SPDX-License-Identifier: GPL-2.0-or-later
//! What the process with the sealed part may still ask of the kernel.
//!
//! The maker's library reads licences from the network while it can reach the registers of the chip, and
//! its driver `armorgate` has more orders than this library uses: for fuses, for the guard of the memory
//! and for other registers. None of them has any business here. So after the library is loaded, the kernel
//! refuses every order to a driver that is not in `REQUESTS`, and every call that is not in `CALLS`. There
//! is no way back, for this process and its threads.
//!
//! The lists hold what the maker's libraries and Lumo's own program need: `armorgate_open` starts two threads
//! that wait at the driver and at pipes, one of them on a processor of its own.
//!
//! A refused call fails like one without the right for it, and the log gets its number.
// Only the TV has these calls. On a PC the tests use the first half.
#![cfg_attr(not(target_arch = "arm"), allow(dead_code))]
use std::io::{Error, Result};

/// `seccomp_data` of linux/seccomp.h: where the number of the call is, its kind of processor and the
/// lower half of its first word. Each word has 8 bytes.
const NUMBER: u32 = 0;
const PROCESSOR: u32 = 4;
const WORDS: u32 = 16;

/// A call that is allowed only if this word of it, counted from 0, is in the list.
type Limit<'a> = (u32, u32, &'a [u32]);

/// Allow these calls, the others only within their limit, and stop at everything else.
fn program(processor: u32, calls: &[u32], limits: &[Limit]) -> Vec<libc::sock_filter> {
    let step = |code: u32, jf: usize, k: u32| libc::sock_filter {
        code: code as u16,
        jt: 0,
        jf: jf as u8,
        k,
    };
    let load = |place| step(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, 0, place);
    let end = |answer| step(libc::BPF_RET | libc::BPF_K, 0, answer);
    // Go on with the next step if it is the same, and else leave out so many.
    let same = |value, others| step(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K, others, value);
    let allow = |value: &u32| [same(*value, 1), end(libc::SECCOMP_RET_ALLOW)];
    let mut steps = vec![load(PROCESSOR), same(processor, 1), load(NUMBER)];
    steps.extend(calls.iter().flat_map(allow));
    let stop = end(libc::SECCOMP_RET_TRAP);
    for (call, word, values) in limits {
        // From here on the program no longer knows the number, so each limit has an end of its own.
        steps.push(same(*call, 2 + 2 * values.len()));
        steps.push(load(WORDS + 8 * word));
        steps.extend(values.iter().flat_map(allow));
        steps.push(stop);
    }
    steps.push(stop);
    steps
}

#[cfg(target_arch = "arm")]
#[allow(unused_imports, reason = "each helper takes one of the two")]
pub use chip::{begin, begin_also, begin_with};

/// Only the TV has these calls and orders.
#[cfg(not(target_arch = "arm"))]
pub fn begin() -> Result<()> {
    Err(Error::other("this is not the TV"))
}
#[cfg(not(target_arch = "arm"))]
#[allow(dead_code)]
pub fn begin_with(_: &[u32], _: &[libc::c_long]) -> Result<()> {
    begin()
}

#[cfg(target_arch = "arm")]
mod chip {
    use super::*;
    use crate::sealed::say;
    use std::ffi::{c_int, c_void};

    /// `AUDIT_ARCH_ARM` of linux/audit.h.
    const ARM: u32 = 0x4000_0028;
    /// The first number of `armorgate`.
    const FIRST: u32 = 0xda_bada;
    /// Memory for both sides, the signed program with its begin and end, and questions to it. With the last
    /// one the C library only asks whether its output is a terminal.
    const REQUESTS: [u32; 9] = [
        FIRST + 0x203,
        FIRST + 0x10a,
        FIRST + 0x10b,
        FIRST + 0x10c,
        FIRST + 0x118,
        FIRST + 0x11a,
        FIRST + 0x11b,
        FIRST + 0x11c,
        libc::TCGETS as u32,
    ];
    /// The most frequent ones first, because Linux 3.10 goes through the list for each call.
    const CALLS: [libc::c_long; 51] = [
        libc::SYS_recv,
        libc::SYS_recvfrom,
        libc::SYS_send,
        libc::SYS_sendto,
        libc::SYS_poll,
        libc::SYS__newselect,
        libc::SYS_futex,
        libc::SYS_nanosleep,
        libc::SYS_clock_nanosleep,
        libc::SYS_clock_gettime,
        libc::SYS_gettimeofday,
        libc::SYS_sched_yield,
        libc::SYS_restart_syscall,
        // Its files: two to read, and the table of licences.
        libc::SYS_read,
        libc::SYS_readv,
        libc::SYS_write,
        libc::SYS_writev,
        libc::SYS_open,
        libc::SYS_openat,
        libc::SYS_close,
        libc::SYS_fstat64,
        libc::SYS_stat64,
        libc::SYS_lseek,
        libc::SYS__llseek,
        libc::SYS_fcntl64,
        libc::SYS_access,
        libc::SYS_unlink,
        libc::SYS_pipe2,
        // Memory, also that of the chip.
        libc::SYS_mmap2,
        libc::SYS_munmap,
        libc::SYS_mremap,
        libc::SYS_mprotect,
        libc::SYS_madvise,
        libc::SYS_brk,
        // Threads and the end.
        libc::SYS_clone,
        libc::SYS_set_robust_list,
        libc::SYS_gettid,
        libc::SYS_getpid,
        libc::SYS_getuid32,
        libc::SYS_sched_getaffinity,
        libc::SYS_sched_setaffinity,
        libc::SYS_sched_getparam,
        libc::SYS_sched_getscheduler,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_sigreturn,
        libc::SYS_sigaltstack,
        libc::SYS_tgkill,
        libc::SYS_exit,
        libc::SYS_exit_group,
    ];

    /// The kernel comes here for each refused call. It then goes on as if the kernel had said no.
    unsafe extern "C" fn refused(_: c_int, about: *mut libc::siginfo_t, state: *mut c_void) {
        // SAFETY: with this signal, the fifth word is the number of the call. The rest is what the
        // process had in its registers, and gets back.
        let (number, registers) = unsafe {
            let number = about.cast::<c_int>().add(4).read();
            (number, &mut (*state.cast::<libc::ucontext_t>()).uc_mcontext)
        };
        let (first, second) = (registers.arm_r0, registers.arm_r1);
        say(format_args!(
            "the call {number} with {first:#x} and {second:#x} is not in the list"
        ));
        registers.arm_r0 = -libc::EPERM as libc::c_ulong;
    }

    pub fn begin() -> Result<()> {
        begin_also(&[])
    }

    /// With these orders to drivers besides `REQUESTS`, for a helper with other libraries of the maker.
    pub fn begin_also(more: &[u32]) -> Result<()> {
        begin_with(more, &[])
    }

    /// With these calls besides `CALLS` too.
    pub fn begin_with(more: &[u32], more_calls: &[libc::c_long]) -> Result<()> {
        let requests = [&REQUESTS[..], more].concat();
        let calls = [&CALLS[..], more_calls].concat();
        let calls: Vec<u32> = calls.into_iter().map(|call| call as u32).collect();
        // A thread may take a name, and nothing else about the process changes any more.
        let name = [libc::PR_SET_NAME as u32];
        let limits: [Limit; 2] = [
            (libc::SYS_ioctl as u32, 1, &requests),
            (libc::SYS_prctl as u32, 0, &name),
        ];
        let mut steps = program(ARM, &calls, &limits);
        let list = libc::sock_fprog {
            len: steps.len() as u16,
            filter: steps.as_mut_ptr(),
        };
        // SAFETY: the kernel copies the list, and `refused` does only what is allowed between any two
        // steps of a program.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = refused as *const () as usize;
            action.sa_flags = libc::SA_SIGINFO | libc::SA_NODEFER;
            let is_ready = libc::sigaction(libc::SIGSYS, &action, std::ptr::null_mut()) == 0
                && libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
                && libc::prctl(
                    libc::PR_SET_SECCOMP,
                    libc::SECCOMP_MODE_FILTER,
                    &raw const list,
                    0,
                    0,
                ) == 0;
            if !is_ready {
                return Err(Error::last_os_error());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARM: u32 = 0x4000_0028;
    const IOCTL: u32 = 54;
    const PRCTL: u32 = 172;

    /// What the kernel does with such a list and a call.
    fn run(steps: &[libc::sock_filter], (number, processor, words): (u32, u32, [u32; 2])) -> u32 {
        let (mut at, mut value) = (0, 0);
        loop {
            let step = &steps[at];
            at += 1;
            match u32::from(step.code) {
                0x20 => {
                    value = match step.k {
                        0 => number,
                        4 => processor,
                        16 => words[0],
                        24 => words[1],
                        other => panic!("{other}"),
                    }
                }
                0x15 if value == step.k => at += usize::from(step.jt),
                0x15 => at += usize::from(step.jf),
                0x06 => return step.k,
                other => panic!("{other:#x}"),
            }
        }
    }

    #[test]
    fn only_what_is_in_the_lists_gets_through() {
        let calls = [3, 4, 162];
        let limits: [Limit; 2] = [(IOCTL, 1, &[0xdabbe4, 0xdabcdd]), (PRCTL, 0, &[15])];
        let steps = program(ARM, &calls, &limits);
        let allows = |call| run(&steps, call) == libc::SECCOMP_RET_ALLOW;
        for call in [
            (3, ARM, [0, 0]),
            (162, ARM, [7, 7]),
            (IOCTL, ARM, [9, 0xdabbe4]),
            (IOCTL, ARM, [9, 0xdabcdd]),
            (PRCTL, ARM, [15, 0xdabbe5]),
        ] {
            assert!(allows(call), "{call:x?}");
        }
        // The words count only with their own call, and nothing counts from another processor.
        for call in [
            (5, ARM, [0, 0]),
            (5, ARM, [15, 0xdabbe4]),
            (IOCTL, ARM, [9, 0xdabbe5]),
            (IOCTL, ARM, [9, 3]),
            (IOCTL, ARM, [0xdabbe4, 0]),
            // An order that looks like the number of another call.
            (IOCTL, ARM, [15, PRCTL]),
            (PRCTL, ARM, [4, 15]),
            (PRCTL, ARM, [22, 0xdabbe4]),
            (3, ARM + 1, [0, 0]),
            (IOCTL, 0, [9, 0xdabbe4]),
        ] {
            assert_eq!(run(&steps, call), libc::SECCOMP_RET_TRAP, "{call:x?}");
        }
        assert!(steps.len() <= 4096);
    }
}
