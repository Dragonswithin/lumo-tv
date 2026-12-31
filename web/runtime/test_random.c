// SPDX-License-Identifier: GPL-2.0-or-later
// The two functions of random.c with a kernel that lacks the call, as on the TV, and with one that
// has it. The kernel's answers and the read of the device are replaced here, the device is the real one.
#define _GNU_SOURCE
#include <assert.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/random.h>
#include <unistd.h>

static long kernel(long number, void *to, size_t size, unsigned flags);
static ssize_t device(int fd, void *to, size_t size);
static const char *path = "/dev/urandom";
#define syscall kernel
#define read device
#define open(name, flags) open(path, flags)
#undef _GNU_SOURCE
#include "random.c"
#undef read

static int kernel_error, kernel_most, device_error, device_most, reads;

static long kernel(long number, void *to, size_t size, unsigned flags) {
    assert(number == SYS_getrandom && !flags);
    if (kernel_error) {
        errno = kernel_error;
        // An interrupted call comes once.
        if (kernel_error == EINTR)
            kernel_error = 0;
        return -1;
    }
    size = kernel_most && size > (size_t)kernel_most ? (size_t)kernel_most : size;
    memset(to, 'k', size);
    return (long)size;
}

static ssize_t device(int fd, void *to, size_t size) {
    // First an interruption, then pieces, then the error or the end.
    if (++reads == 1) {
        errno = EINTR;
        return -1;
    }
    if (reads > 3 && device_error) {
        errno = device_error;
        return device_error == EPIPE ? 0 : -1;
    }
    return read(fd, to, device_most && size > (size_t)device_most ? (size_t)device_most : size);
}

static int fails(int error, size_t size) {
    unsigned char to[300];
    reads = errno = 0;
    return getentropy(to, size) == -1 && errno == error;
}

int main(void) {
    unsigned char one[256] = {0}, two[256] = {0}, none[32] = {0};
    // The kernel has the call, also with less than all of it or an interruption.
    kernel_most = 100;
    kernel_error = EINTR;
    assert(!getentropy(one, sizeof one) && !reads);
    for (size_t i = 0; i < sizeof one; i++)
        assert(one[i] == 'k');
    kernel_error = EFAULT;
    assert(fails(EFAULT, 16) && !reads);

    // It has not. All 256 bytes come in pieces of 50, and other ones each time.
    kernel_error = ENOSYS;
    device_most = 50;
    errno = 7;
    assert(!getentropy(one, sizeof one) && errno == 7 && reads == 7);
    assert(getrandom(two, sizeof two, 0) == sizeof two && memcmp(one, two, sizeof one));
    for (size_t i = 0; i < sizeof one; i += sizeof none)
        assert(memcmp(one + i, none, sizeof none) && memcmp(two + i, none, sizeof none));
    assert(fails(EIO, 257) && !reads);

    // An error or an early end stays an error, and nothing else counts as the device.
    device_error = EACCES;
    assert(fails(EACCES, 256));
    device_error = EPIPE;
    assert(fails(EIO, 256));
    device_error = 0;
    path = "/dev/zero";
    assert(fails(ENODEV, 16) && !reads);
    path = "/proc/self/cmdline";
    assert(fails(ENODEV, 16) && !reads);
    path = "/dev/lumo-none";
    assert(fails(ENOENT, 16) && !reads);
    puts("Random numbers come from the kernel or the device, or not at all.");
    return 0;
}
