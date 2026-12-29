// SPDX-License-Identifier: GPL-2.0-or-later
// Include before the renderer's system headers for the ARM stat64 layout.
#pragma once
#ifndef _LARGEFILE64_SOURCE
#define _LARGEFILE64_SOURCE
#endif
#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

enum { CAST_FRAME_BYTES = 1920 * 1080 * 3 / 2 }; // Largest packed I420 picture.
enum { CAST_PAGE_BYTES = 1920 * 1080 * 4 }; // Largest packed BGRA patch.
static const unsigned char *cast_pixels, *cast_patch;

static bool cast_frame_file(int fd, size_t size) {
    int flags = fcntl(fd, F_GETFL);
    if (flags < 0 || (flags & O_ACCMODE) != O_RDONLY)
        return false;
#if defined(__arm__) && defined(__GLIBC__)
    // The TV's glibc 2.27 exports the versioned ARM entry point, as in
    // cast/src/old_libc.rs. The modern fstat64 wrapper is absent there.
    extern int __fxstat64(int, int, struct stat64 *);
    struct stat64 st;
    _Static_assert(sizeof st.st_mtim.tv_sec == 4, "expected ARM time32 stat64");
    int result = __fxstat64(3, fd, &st);
#else
    struct stat st;
    int result = fstat(fd, &st);
#endif
    return result == 0 && S_ISREG(st.st_mode) && !st.st_nlink &&
           st.st_size >= 0 && (uint64_t)st.st_size == size;
}

// The only two startup grants are ordered and individually acknowledged.
// Reject a second transfer or a descriptor for a different kind of slot.
static bool cast_open_slot(int socket_fd, bool *opened, const unsigned char **destination,
                           char expected, size_t size) {
    char tag[2]; // Reject an extra byte in the transfer. The sender waits for K.
    struct iovec data = {tag, sizeof tag};
    union {
        struct cmsghdr align;
        unsigned char bytes[CMSG_SPACE(sizeof(int))];
    } control;
    // Offer just CMSG_LEN. On 64-bit hosts CMSG_SPACE has room for a
    // second descriptor in its padding. Linux closes any excess rights
    // and reports MSG_CTRUNC. Close the one delivered even on rejection.
    struct msghdr msg = {.msg_iov = &data,
                         .msg_iovlen = 1,
                         .msg_control = control.bytes,
                         .msg_controllen = CMSG_LEN(sizeof(int))};
    int flags = 0;
#ifdef MSG_CMSG_CLOEXEC
    flags = MSG_CMSG_CLOEXEC;
#endif
    ssize_t n;
    do {
        n = recvmsg(socket_fd, &msg, flags);
    } while (n < 0 && errno == EINTR);
    if (n < 0)
        return false;
    struct cmsghdr *c = CMSG_FIRSTHDR(&msg);
    if (!c || c->cmsg_level != SOL_SOCKET || c->cmsg_len != CMSG_LEN(sizeof(int)))
        return false;
    int fd;
    memcpy(&fd, CMSG_DATA(c), sizeof fd);
#ifdef SCM_PIDFD
    if (c->cmsg_type == SCM_PIDFD)
        close(fd);
#endif
    if (c->cmsg_type != SCM_RIGHTS)
        return false;
    void *mapping = MAP_FAILED;
    if (!*opened && n == 1 && tag[0] == expected && !(msg.msg_flags & (MSG_TRUNC | MSG_CTRUNC)) &&
        cast_frame_file(fd, size))
        mapping = mmap(NULL, size, PROT_READ, MAP_SHARED, fd, 0);
    close(fd);
    if (mapping == MAP_FAILED)
        return false;
    *destination = mapping;
    *opened = true;
    return true;
}

static bool cast_open_frame(int socket_fd) {
    static bool opened;
    return cast_open_slot(socket_fd, &opened, &cast_pixels, 'F', CAST_FRAME_BYTES);
}

static bool cast_open_patch(int socket_fd) {
    static bool opened;
    return cast_open_slot(socket_fd, &opened, &cast_patch, 'P', CAST_PAGE_BYTES);
}

static void cast_close_frame(void) {
    if (cast_patch) {
        munmap((void *)cast_patch, CAST_PAGE_BYTES);
        cast_patch = NULL;
    }
    if (cast_pixels) {
        munmap((void *)cast_pixels, CAST_FRAME_BYTES);
        cast_pixels = NULL;
    }
}
