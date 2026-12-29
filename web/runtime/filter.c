// SPDX-License-Identifier: GPL-2.0-or-later
// Linux 3.10 understands seccomp via prctl. Every omitted call returns ENOSYS.
// No IP sockets, new namespaces, device management, ptrace or module loading.
#define _GNU_SOURCE
#include <errno.h>
#include <sched.h>
#include <seccomp.h>
#include <string.h>
#include <sys/socket.h>
int constrain(int online) {
    if (seccomp_api_set(1) < 0)
        return -1;
    scmp_filter_ctx c = seccomp_init(SCMP_ACT_ERRNO(ENOSYS));
    if (!c)
        return -1;
    // Linux 3.10 interprets the program again for every call of every browser
    // process. A tree reaches its answer in a few steps instead of comparing
    // the number with the whole list. The answers are the same.
    if (seccomp_attr_set(c, SCMP_FLTATR_CTL_OPTIMIZE, 2) < 0)
        return -1;
    char allowed[] =
        "read write open close stat fstat lstat stat64 lstat64 fstat64 fstatat64 openat access "
        "faccessat readlink readlinkat lseek _llseek pread64 pwrite64 preadv pwritev readv writev "
        "rt_sigreturn rt_sigaction rt_sigprocmask rt_sigtimedwait rt_sigsuspend rt_sigpending "
        "sigpending sigaltstack sigreturn tkill tgkill kill exit exit_group restart_syscall "
        "execve wait4 waitid getpid getppid gettid getpgrp setpgid getpgid setsid set_tid_address "
        "set_robust_list get_robust_list getuid getgid geteuid getegid getuid32 geteuid32 getgid32 "
        "getegid32 getresuid32 getresgid32 getgroups getgroups32 uname sysinfo times getcwd chdir "
        "fchdir prctl getpriority setpriority getcpu "
        "clock_gettime clock_getres clock_nanosleep gettimeofday nanosleep time getitimer "
        "setitimer timer_create timer_settime timer_gettime timer_delete timerfd_settime "
        "timerfd_gettime timerfd_create alarm "
        "sched_getparam sched_getaffinity sched_getscheduler sched_yield sched_get_priority_max "
        "sched_get_priority_min umask ugetrlimit prlimit64 getrlimit setrlimit getrusage "
        "mmap mmap2 munmap mremap brk mprotect madvise mincore msync futex membarrier cacheflush "
        "set_tls "
        "fcntl fcntl64 ftruncate ftruncate64 fchmod fchmodat chmod truncate truncate64 fsync "
        "fdatasync flock fstatfs fstatfs64 statfs statfs64 fadvise64_64 arm_fadvise64_64 getdents "
        "getdents64 mkdir mkdirat rmdir unlink unlinkat rename renameat link linkat utimensat "
        "getxattr fgetxattr lgetxattr listxattr flistxattr sendfile sendfile64 "
        "epoll_create epoll_create1 epoll_wait epoll_pwait epoll_ctl ppoll pselect6 select "
        "_newselect poll eventfd eventfd2 signalfd signalfd4 pipe pipe2 splice dup dup2 dup3 "
        "connect accept accept4 shutdown send sendto sendmsg recv recvfrom recvmsg recvmmsg "
        "sendmmsg getpeername getsockname getsockopt setsockopt "
        "inotify_init inotify_init1 inotify_add_watch inotify_rm_watch ioctl getrandom";
    for (char *p = strtok(allowed, " "); p; p = strtok(NULL, " ")) {
        int nr = seccomp_syscall_resolve_name(p);
        if (nr < 0)
            continue; // Legacy and modern ARM spellings in one list.
        if (seccomp_rule_add(c, SCMP_ACT_ALLOW, nr, 0) < 0)
            return -1;
    }
    // Only the optional network helper can create outbound IP sockets.
    // No raw sockets or listening services on the TV's network.
    if (online) {
        int families[] = {AF_INET, AF_INET6};
        int types[] = {SOCK_STREAM, SOCK_DGRAM};
        for (int i = 0; i < 2; ++i)
            for (int j = 0; j < 2; ++j)
                if (seccomp_rule_add(c, SCMP_ACT_ALLOW, SCMP_SYS(socket), 2,
                                     SCMP_A0(SCMP_CMP_EQ, families[i], 0),
                                     SCMP_A1(SCMP_CMP_MASKED_EQ, 0xf, types[j])) < 0)
                    return -1;
    } else if (seccomp_rule_add(c, SCMP_ACT_ALLOW, SCMP_SYS(bind), 0) < 0 ||
               seccomp_rule_add(c, SCMP_ACT_ALLOW, SCMP_SYS(listen), 0) < 0)
        return -1;
    if (seccomp_rule_add(c, SCMP_ACT_ALLOW, SCMP_SYS(clone), 1,
                         SCMP_A0(SCMP_CMP_MASKED_EQ,
                                 CLONE_NEWUSER | CLONE_NEWNS | CLONE_NEWPID | CLONE_NEWUTS |
                                     CLONE_NEWNET | CLONE_NEWIPC,
                                 0)) < 0)
        return -1;
    if (seccomp_rule_add(c, SCMP_ACT_ALLOW, SCMP_SYS(socket), 1, SCMP_A0(SCMP_CMP_EQ, AF_UNIX, 0)) <
            0 ||
        seccomp_rule_add(c, SCMP_ACT_ALLOW, SCMP_SYS(socketpair), 1,
                         SCMP_A0(SCMP_CMP_EQ, AF_UNIX, 0)) < 0 ||
        seccomp_load(c) < 0)
        return -1;
    seccomp_release(c);
    return 0;
}
