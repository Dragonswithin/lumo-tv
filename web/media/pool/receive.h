// SPDX-License-Identifier: GPL-2.0-or-later
// Offline Web renderer only. Include before system headers for ARM stat64.
#pragma once
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <errno.h>
#include <fcntl.h>
#include <linux/magic.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/statfs.h>
#include <unistd.h>

enum {
    WEB_POOL_SLOTS = 4,
    WEB_POOL_STRIDE = 1280 * 720 * 3 / 2,
    WEB_POOL_BYTES = WEB_POOL_SLOTS * WEB_POOL_STRIDE
};
static const uint8_t *web_pool;

static bool web_pool_file(int file) {
    struct statfs fs;
    int flags = fcntl(file, F_GETFL);
    if (flags < 0 || (flags & (O_PATH | O_ACCMODE)) != O_RDONLY ||
        fstatfs(file, &fs) || fs.f_type != TMPFS_MAGIC)
        return false;
#if defined(__arm__) && defined(__GLIBC__)
    // The guest uses ARM glibc 2.27, as in cast/gpu/reader.h.
    extern int __fxstat64(int, int, struct stat64 *);
    struct stat64 st;
    _Static_assert(sizeof st.st_mtim.tv_sec == 4, "expected ARM time32 stat64");
    int status = __fxstat64(3, file, &st);
#else
    struct stat st;
    int status = fstat(file, &st);
#endif
    return !status && S_ISREG(st.st_mode) && st.st_nlink == 0 && st.st_size == WEB_POOL_BYTES;
}

static bool web_receive_pool(int fd) {
    static bool opened;
    char marker[2];
    struct iovec bytes = {marker, sizeof marker};
    // Offer CMSG_LEN only. The alignment padding in CMSG_SPACE can fit
    // another fd. Linux closes excess rights and reports MSG_CTRUNC.
    union {
        struct cmsghdr align;
        unsigned char buffer[CMSG_SPACE(sizeof(int))];
    } control;
    struct msghdr msg = {.msg_iov = &bytes, .msg_iovlen = 1, .msg_control = control.buffer,
                         .msg_controllen = CMSG_LEN(sizeof(int))};
    ssize_t n;
    do {
        n = recvmsg(fd, &msg, MSG_CMSG_CLOEXEC);
    } while (n < 0 && errno == EINTR);
    if (n < 0)
        return false;
    struct cmsghdr *c = CMSG_FIRSTHDR(&msg);
    if (!c || c->cmsg_level != SOL_SOCKET || c->cmsg_len != CMSG_LEN(sizeof(int)))
        return false;
    int file;
    memcpy(&file, CMSG_DATA(c), sizeof file);
    if (c->cmsg_type != SCM_RIGHTS) {
#ifdef SCM_PIDFD
        if (c->cmsg_type == SCM_PIDFD)
            close(file);
#endif
        return false;
    }
    void *addr = MAP_FAILED;
    if (!opened && n == 1 && marker[0] == 'P' && !(msg.msg_flags & (MSG_TRUNC | MSG_CTRUNC)) &&
        web_pool_file(file))
        addr = mmap(NULL, WEB_POOL_BYTES, PROT_READ, MAP_SHARED, file, 0);
    close(file);
    if (addr == MAP_FAILED)
        return false;
    if (!addr) {
        munmap(addr, WEB_POOL_BYTES);
        return false;
    }
    web_pool = addr;
    opened = true;
    return true;
}

// The producer keeps the size fixed and waits for release before reuse.
static const uint8_t *web_frame(unsigned slot, unsigned w, unsigned h) {
    if (!web_pool || slot >= WEB_POOL_SLOTS || !w || !h || ((w | h) & 1) || w > 1280 || h > 720)
        return NULL;
    return web_pool + slot * WEB_POOL_STRIDE;
}

static void web_close_pool(void) {
    if (web_pool) {
        munmap((void *)web_pool, WEB_POOL_BYTES);
        web_pool = NULL;
    }
}
