/* SPDX-License-Identifier: GPL-2.0-or-later */
/* Shared libslirp poll callbacks. The two runners own their separate
 * network policies. This header does not create or expose a socket. */
#ifndef LUMO_SLIRP_H
#define LUMO_SLIRP_H
#include <poll.h>
#include <time.h>
#include "lumo-net.h"
#include <slirp/libslirp.h>
static struct pollfd fds[2048];
static int used;

static int add_socket(int fd, int events, void *opaque)
{
    (void)opaque;
    if (used == (int)(sizeof(fds) / sizeof(fds[0]))) {
        return -1;
    }
    fds[used] = (struct pollfd) { .fd = fd,
        .events = (events & SLIRP_POLL_IN ? POLLIN : 0) | (events & SLIRP_POLL_OUT ? POLLOUT : 0)
            | (events & SLIRP_POLL_PRI ? POLLPRI : 0) };
    return used++;
}

static int results(int n, void *opaque)
{
    (void)opaque;
    if (n < 0 || n >= used) {
        return SLIRP_POLL_ERR;
    }
    short r = fds[n].revents;
    return (r & POLLIN ? SLIRP_POLL_IN : 0) | (r & POLLOUT ? SLIRP_POLL_OUT : 0)
        | (r & POLLPRI ? SLIRP_POLL_PRI : 0) | (r & POLLHUP ? SLIRP_POLL_HUP : 0)
        | (r & (POLLERR | POLLNVAL) ? SLIRP_POLL_ERR : 0);
}

static int64_t clock_ns(void *opaque)
{
    (void)opaque;
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (int64_t)now.tv_sec * 1000000000 + now.tv_nsec;
}

static void notify(void *opaque)
{
    (void)opaque;
}

static void socket_changed(int fd, void *opaque)
{
    (void)fd;
    (void)opaque;
}

static void guest_error(const char *message, void *opaque)
{
    (void)message;
    ((SX7Net *)opaque)->filtered++;
}

#endif
