// SPDX-License-Identifier: GPL-2.0-or-later
/* Private link to the open guest. The listener and client sockets are
 * created inside an unshared network namespace. Only connected streams
 * travel back over the local socket pair. No route to the owner's LAN. */
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>
#include "lumo-slirp.h"

enum { REMOTE = 7345 };

static ssize_t deliver(const void *data, size_t size, void *opaque)
{
    SX7Net *link = opaque;
    if (sx7_enqueue(&link->to_device, data, size))
        link->replies++;
    else
        link->missed++;
    return size;
}

/* A single command opens a connection to the one fixed endpoint. */
static bool connect_phone(int channel, const struct sockaddr_in *local)
{
    char request;
    if (recv(channel, &request, 1, 0) != 1 || request != 'C')
        return false;
    int fd = socket(AF_INET, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (fd < 0)
        return false;
    bool ok = connect(fd, (const struct sockaddr *)local, sizeof(*local)) == 0;
    if (ok) {
        union {
            struct cmsghdr align;
            char bytes[CMSG_SPACE(sizeof(fd))];
        } control = {0};
        struct iovec data = { &request, 1 };
        struct msghdr msg = { .msg_iov = &data, .msg_iovlen = 1, .msg_control = control.bytes,
                               .msg_controllen = sizeof(control.bytes) };
        struct cmsghdr *cmsg = CMSG_FIRSTHDR(&msg);
        cmsg->cmsg_level = SOL_SOCKET;
        cmsg->cmsg_type = SCM_RIGHTS;
        cmsg->cmsg_len = CMSG_LEN(sizeof(fd));
        memcpy(CMSG_DATA(cmsg), &fd, sizeof(fd));
        ok = sendmsg(channel, &msg, MSG_NOSIGNAL) == 1;
    }
    close(fd);
    return ok;
}

int main(int argc, char **argv)
{
    if (argc != 3)
        return 1;
    int fd = atoi(argv[1]), channel = atoi(argv[2]);
    struct stat st;
    if (fd < 3 || channel < 3 || fstat(fd, &st) || !S_ISREG(st.st_mode) ||
        st.st_size != SX7_NET_SIZE || fcntl(fd, F_GET_SEALS) != (F_SEAL_SHRINK | F_SEAL_GROW) ||
        fstat(channel, &st) || !S_ISSOCK(st.st_mode))
        return 1;
    SX7Net *link = mmap(NULL, SX7_NET_SIZE, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    if (link == MAP_FAILED)
        return 1;
    signal(SIGPIPE, SIG_IGN);
    SlirpConfig cfg = {
        .version = 6, .restricted = 1, .in_enabled = true, .disable_host_loopback = true,
        .disable_dns = true, .vnetwork.s_addr = htonl(0x0a000200), .vnetmask.s_addr = htonl(0xffffff00),
        .vhost.s_addr = htonl(0x0a000202), .vdhcp_start.s_addr = htonl(0x0a00020f),
    };
    SlirpCb callbacks = { .send_packet = deliver, .guest_error = guest_error, .clock_get_ns = clock_ns,
                         .register_poll_socket = socket_changed, .unregister_poll_socket = socket_changed,
                         .notify = notify };
    Slirp *slirp = slirp_new(&cfg, &callbacks, link);
    struct sockaddr_in local = { .sin_family = AF_INET, .sin_port = htons(REMOTE),
                                 .sin_addr.s_addr = htonl(INADDR_LOOPBACK) };
    if (!slirp || slirp_add_hostfwd(slirp, 0, local.sin_addr, REMOTE, cfg.vdhcp_start, REMOTE))
        return 1;
    __atomic_store_n(&link->active, 1, __ATOMIC_RELEASE);
    for (;;) {
        SX7Packet frame;
        for (int i = 0; i < SX7_SLOTS && sx7_dequeue(&link->to_host, &frame); i++) {
            link->packets++;
            slirp_input(slirp, frame.bytes, frame.size);
        }
        uint32_t timeout = 2;
        used = 0;
        add_socket(channel, SLIRP_POLL_IN, NULL);
        slirp_pollfds_fill_socket(slirp, &timeout, add_socket, NULL);
        int n = poll(fds, used, (int)timeout);
        if (n < 0 && errno == EINTR)
            continue;
        if (n < 0 || (fds[0].revents && !connect_phone(channel, &local)))
            break;
        slirp_pollfds_poll(slirp, false, results, NULL);
    }
    __atomic_store_n(&link->active, 0, __ATOMIC_RELEASE);
    slirp_cleanup(slirp);
    return 0;
}
