// SPDX-License-Identifier: GPL-2.0-or-later
//! Install before spawning a thread or reading the first radio packet.
//! Only control, bulk and the three queue operations on fd 3 reach usbfs.
//! Seccomp cannot inspect the contents of a control transfer behind
//! a pointer or an indirect URB. The transport fixes the endpoints and
//! transfer sizes, and checks HCI commands.
//! The launcher isolates writable storage, removes privileges, closes
//! unrelated descriptors and gives the worker its private channel.
use std::io::{self, Error};

#[cfg(target_arch = "arm")]
fn calls() -> Vec<u32> {
    use libc::*;
    [
        SYS_read,
        SYS_write,
        SYS_futex,
        SYS_clock_gettime,
        SYS_gettimeofday,
        SYS_recv,
        SYS_send,
        SYS_recvfrom,
        SYS_sendto,
        SYS_poll,
        SYS_ppoll,
        SYS_close,
        SYS_readv,
        SYS_writev,
        SYS_fcntl,
        SYS_fcntl64,
        SYS_shutdown,
        SYS_setsockopt,
        SYS_getsockopt,
        SYS_open,
        SYS_openat,
        SYS_stat64,
        SYS_fstat64,
        SYS_fstatat64,
        SYS_lstat64,
        SYS__llseek,
        SYS_lseek,
        SYS_fsync,
        SYS_fdatasync,
        SYS_rename,
        SYS_renameat,
        SYS_unlink,
        SYS_unlinkat,
        SYS_getrandom,
        SYS_mmap2,
        SYS_munmap,
        SYS_mprotect,
        SYS_madvise,
        SYS_mremap,
        SYS_brk,
        SYS_gettid,
        SYS_getpid,
        SYS_getuid32,
        SYS_geteuid32,
        SYS_getgid32,
        SYS_getegid32,
        SYS_rt_sigaction,
        SYS_rt_sigprocmask,
        SYS_rt_sigreturn,
        SYS_sigreturn,
        SYS_sigaltstack,
        SYS_set_tid_address,
        SYS_set_robust_list,
        SYS_clock_nanosleep,
        SYS_nanosleep,
        SYS_sched_yield,
        SYS_restart_syscall,
        SYS_sched_getaffinity,
        SYS_exit,
        SYS_exit_group,
    ]
    .into_iter()
    .map(|v| v as u32)
    .collect()
}

#[cfg(any(target_arch = "arm", test))]
fn filter(allowed: &[u32]) -> Vec<libc::sock_filter> {
    use libc::*;
    let step = |code: u32, jt, jf, k| sock_filter {
        code: code as u16,
        jt,
        jf,
        k,
    };
    let load = |offset| step(BPF_LD | BPF_W | BPF_ABS, 0, 0, offset);
    let same = |k, jt, jf| step(BPF_JMP | BPF_JEQ | BPF_K, jt, jf, k);
    let end = |k| step(BPF_RET | BPF_K, 0, 0, k);
    let allow = end(SECCOMP_RET_ALLOW);
    let deny = end(SECCOMP_RET_ERRNO | EPERM as u32);
    // seccomp_data: syscall number, audit architecture, instruction
    // pointer, and six 64-bit arguments. The TV is little-endian ARM.
    const ARM: u32 = 0x4000_0028;
    let mut rules = vec![
        load(4),
        same(ARM, 1, 0),
        deny,
        load(0),
        same(SYS_ioctl as u32, 0, 10),
        load(16),
        same(3, 0, 6),
        load(24),
        same(crate::usb::CONTROL, 5, 0),
        same(crate::usb::BULK, 4, 0),
        same(crate::usb::SUBMIT, 3, 0),
        same(crate::usb::DISCARD, 2, 0),
        same(crate::usb::REAP, 1, 0),
        deny,
        allow,
        // musl needs clone to create threads. Only threads of this process.
        same(SYS_clone as u32, 0, 4),
        load(16),
        step(BPF_JMP | BPF_JSET | BPF_K, 1, 0, CLONE_THREAD as u32),
        deny,
        allow,
    ];
    for &call in allowed {
        rules.extend([same(call, 0, 1), allow]);
    }
    // ENOSYS also lets musl fall back to the time calls on kernel 3.10.
    rules.push(end(SECCOMP_RET_ERRNO | ENOSYS as u32));
    rules
}

#[cfg(target_arch = "arm")]
pub fn begin() -> io::Result<()> {
    let mut code = filter(&calls());
    let program = libc::sock_fprog {
        len: code.len() as u16,
        filter: code.as_mut_ptr(),
    };
    // SAFETY: called once before threads. The kernel copies the live, initialized slice.
    let installed = unsafe {
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER,
                &raw const program,
                0,
                0,
            ) == 0
    };
    if !installed {
        return Err(Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(target_arch = "arm"))]
pub fn begin() -> io::Result<()> {
    Err(Error::other("Bluetooth requires the TV sandbox"))
}

#[cfg(test)]
mod tests {
    use super::*;
    // Interpret the generated instructions over synthetic calls. No
    // driver, descriptor or actual system call is involved.
    fn run(arch: u32, call: libc::c_long, fd: u32, request: u32) -> u32 {
        let data = [call as u32, arch, 0, 0, fd, 0, request];
        let p = filter(&[libc::SYS_read as u32]);
        let (mut n, mut a) = (0, 0);
        while n < p.len() {
            let i = &p[n];
            n += 1;
            let yes = match i.code as u32 {
                0x20 => {
                    a = data[i.k as usize / 4];
                    continue;
                }
                0x06 => return i.k,
                0x15 => a == i.k,
                0x45 => a & i.k != 0,
                _ => panic!(),
            };
            n += usize::from(if yes { i.jt } else { i.jf });
        }
        panic!()
    }

    #[test]
    fn only_the_five_transfers_on_the_inherited_descriptor() {
        use libc::*;
        let arm = 0x4000_0028;
        let ok = SECCOMP_RET_ALLOW;
        use crate::usb::{BULK, CONTROL, DISCARD, REAP, SUBMIT};
        for request in [CONTROL, BULK, SUBMIT, DISCARD, REAP] {
            assert_eq!(run(arm, SYS_ioctl, 3, request), ok);
            assert_ne!(run(arm, SYS_ioctl, 0, request), ok);
            assert_ne!(run(arm, SYS_ioctl, 4, request), ok);
            assert_ne!(run(0, SYS_ioctl, 3, request), ok);
        }
        for request in [0x5514, 0x8004_550f, 0x8004_5505, 0x4004_550c] {
            assert_eq!(
                run(arm, SYS_ioctl, 3, request),
                SECCOMP_RET_ERRNO | EPERM as u32
            );
        }
        assert_eq!(run(arm, SYS_read, 0, 0), ok);
        assert_eq!(run(arm, SYS_clone, CLONE_THREAD as u32, 0), ok);
        for nr in [
            SYS_clone,
            SYS_socket,
            SYS_socketpair,
            SYS_execve,
            SYS_ptrace,
        ] {
            assert_ne!(run(arm, nr, 0, 0), ok);
        }
    }
}
