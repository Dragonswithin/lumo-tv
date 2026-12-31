// SPDX-License-Identifier: GPL-2.0-or-later
// Random numbers for the libraries of the engine on the TV's kernel.
//
// getrandom() and getentropy() of the C library ask the kernel with a call that Linux 3.17 brought.
// The TV has 3.10, where it fails with ENOSYS. The other libraries have another way then, and WebKit
// always reads /dev/urandom, but libgcrypt ends the process. So a page ended when it made an EC or
// RSA key with crypto.subtle, signed something or encrypted it with RSA.
//
// view.c and worker.c, the programs of all three processes with these libraries, are linked with
// this file and export both functions. The loader looks into the program before the C library, so
// every library gets these, from its start on. A newer kernel still answers by itself. Only after
// ENOSYS the numbers come from /dev/urandom, which launch.c binds into each sandbox. An answer is
// complete or an error, and a file that is not that device gives none.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sys/random.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/sysmacros.h>
#include <unistd.h>

static int read_device(unsigned char *to, size_t size) {
    int fd = open("/dev/urandom", O_RDONLY | O_CLOEXEC | O_NOFOLLOW);
    if (fd < 0)
        return -1;
    struct stat file;
    int error = 0;
    if (fstat(fd, &file) < 0)
        error = errno;
    else if (!S_ISCHR(file.st_mode) || file.st_rdev != makedev(1, 9))
        error = ENODEV;
    while (!error && size) {
        ssize_t got = read(fd, to, size);
        if (got > 0) {
            to += got;
            size -= (size_t)got;
        } else if (!got) {
            error = EIO;
        } else if (errno != EINTR) {
            error = errno;
        }
    }
    close(fd);
    errno = error;
    return error ? -1 : 0;
}

ssize_t getrandom(void *to, size_t size, unsigned int flags) {
    int before = errno;
    ssize_t got = syscall(SYS_getrandom, to, size, flags);
    if (got >= 0 || errno != ENOSYS)
        return got;
    if (read_device(to, size) < 0)
        return -1;
    errno = before;
    return (ssize_t)size;
}

int getentropy(void *to, size_t size) {
    // The limit is part of the function, see getentropy(3).
    if (size > 256) {
        errno = EIO;
        return -1;
    }
    for (unsigned char *at = to; size;) {
        ssize_t got = getrandom(at, size, 0);
        if (got > 0) {
            at += got;
            size -= (size_t)got;
        } else if (!got) {
            errno = EIO;
            return -1;
        } else if (errno != EINTR) {
            return -1;
        }
    }
    return 0;
}
