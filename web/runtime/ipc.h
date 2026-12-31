// SPDX-License-Identifier: GPL-2.0-or-later
// The only item a helper can inherit from the view is its existing WebKit connection.
// The peer must be the UI and the only ancillary data is one Unix sequence-packet socket.
#pragma once
#define _GNU_SOURCE
#include <sys/wait.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/mount.h>
#include <sys/socket.h>
#include <sys/prctl.h>
#include <unistd.h>
#include <grp.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include <errno.h>
#include <signal.h>
#include <sched.h>
#include <fcntl.h>
#include <seccomp.h>
#include <sys/un.h>
#include <stddef.h>
#define ROOT "/data/foreground"
#define MULTI "/usr/lib/arm-linux-gnueabihf"
#define HELPER MULTI "/wpe-webkit-2.0"
#define CHECK(x)                                                                                   \
    do {                                                                                           \
        if ((x) < 0) {                                                                             \
            perror(#x);                                                                            \
            _exit(20);                                                                             \
        }                                                                                          \
    } while (0)

#include <stdint.h>
#include <inttypes.h>
#include <sys/time.h>
#include <sys/poll.h>
#include <sys/syscall.h>
#include <linux/capability.h>
enum { UI, WEB, NET, ROLES };
// Each instance needs consecutive user and group numbers in role order.
// The TV uses 26183..26185. Graphics and its tests occupy 26186..26188.
#define TV_UI_UID 26183
#define DESKTOP_UI_UID 26189
#define DESKTOP_HOME_GID 7349
// The network process instead, when an app opens the website of somebody else. lumo-net lets this user
// reach public addresses and the name servers, and nothing at home (net/src/going.rs).
#define WEBSITE_UID 26204
#ifndef UI_UID
#ifdef LUMO_DESKTOP
#define UI_UID DESKTOP_UI_UID
#else
#define UI_UID TV_UI_UID
#endif
#endif
_Static_assert(UI_UID > 0 && UI_UID <= UINT32_MAX - ROLES, "invalid browser user numbers");
#ifdef LUMO_DESKTOP
_Static_assert(UI_UID >= DESKTOP_UI_UID, "desktop accounts must follow the TV accounts");
#endif

static const char *paths[ROLES] = {NULL, "/run/web", "/run/net"};
static inline struct sockaddr_un where(const char *path) {
    struct sockaddr_un a = {.sun_family = AF_UNIX};
    if (snprintf(a.sun_path, sizeof a.sun_path, "%s", path) >= (int)sizeof a.sun_path)
        _exit(107);
    return a;
}
static uid_t peer_uid(int fd) {
    struct ucred u = {0};
    socklen_t l = sizeof u;
    CHECK(getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &u, &l));
    if (l != sizeof u)
        _exit(108);
    return u.uid;
}
static void check_ipc(int fd) {
    if (fd < 3)
        _exit(111);
    int kind = 0;
    socklen_t l = sizeof kind;
    CHECK(getsockopt(fd, SOL_SOCKET, SO_TYPE, &kind, &l));
    if (kind != SOCK_SEQPACKET || peer_uid(fd) != UI_UID)
        _exit(112);
}
static inline void transfer(int chan, int *ipc, uint64_t *id, int tx) {
    struct iovec buf = {id, sizeof *id};
    union {
        struct cmsghdr align;
        char space[CMSG_SPACE(sizeof(int))];
    } rights = {0};
    struct msghdr msg = {.msg_iov = &buf,
                         .msg_iovlen = 1,
                         .msg_control = rights.space,
                         .msg_controllen = sizeof rights.space};
    struct cmsghdr *ctl;
    if (tx) {
        ctl = CMSG_FIRSTHDR(&msg);
        ctl->cmsg_level = SOL_SOCKET;
        ctl->cmsg_type = SCM_RIGHTS;
        ctl->cmsg_len = CMSG_LEN(sizeof *ipc);
        memcpy(CMSG_DATA(ctl), ipc, sizeof *ipc);
        if (sendmsg(chan, &msg, MSG_NOSIGNAL) != sizeof *id)
            _exit(113);
    } else {
        ssize_t nr = recvmsg(chan, &msg, 0);
        ctl = CMSG_FIRSTHDR(&msg);
        if (nr != sizeof *id || !*id || !ctl || ctl->cmsg_level != SOL_SOCKET ||
            ctl->cmsg_type != SCM_RIGHTS || ctl->cmsg_len != CMSG_LEN(sizeof *ipc) ||
            CMSG_NXTHDR(&msg, ctl) || msg.msg_flags & (MSG_TRUNC | MSG_CTRUNC))
            _exit(114);
        memcpy(ipc, CMSG_DATA(ctl), sizeof *ipc);
        check_ipc(*ipc);
    }
}
