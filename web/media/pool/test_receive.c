// SPDX-License-Identifier: GPL-2.0-or-later
// Host only. Use an anonymous tmpfs file in place of the guest producer.
#include "receive.h"
#include <assert.h>
#include <dirent.h>
#include <inttypes.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>

_Static_assert(WEB_POOL_SLOTS == 4 && WEB_POOL_STRIDE == 1382400, "unexpected I420 layout");
static int channel[2];

static int descriptors(void) {
    DIR *d = opendir("/proc/self/fd");
    assert(d);
    int count = 0;
    while (readdir(d))
        ++count;
    assert(!closedir(d));
    return count;
}

// Every attempt must consume the marker and leave no received fd open,
// including a repeated pool or multiple rights in a single message.
static void offer(int file, unsigned rights, const char *marker, bool expected) {
    int before = descriptors();
    struct iovec data = {(void *)marker, strlen(marker)};
    struct msghdr msg = {.msg_iov = &data, .msg_iovlen = 1};
    union {
        struct cmsghdr align;
        unsigned char bytes[CMSG_SPACE(4 * sizeof(int))];
    } control = {0};
    if (rights) {
        assert(rights <= 4);
        msg.msg_control = control.bytes;
        msg.msg_controllen = CMSG_SPACE(rights * sizeof(int));
        struct cmsghdr *c = CMSG_FIRSTHDR(&msg);
        c->cmsg_level = SOL_SOCKET;
        c->cmsg_type = SCM_RIGHTS;
        c->cmsg_len = CMSG_LEN(rights * sizeof(int));
        for (unsigned i = 0; i < rights; ++i)
            memcpy(CMSG_DATA(c) + i * sizeof(int), &file, sizeof file);
    }
    assert(sendmsg(channel[0], &msg, 0) == (ssize_t)data.iov_len);
    assert(web_receive_pool(channel[1]) == expected);
    assert(descriptors() == before);
    char extra;
    assert(recv(channel[1], &extra, 1, MSG_DONTWAIT) == -1 && errno == EAGAIN);
}

static int reopen(int file, int flags) {
    char path[64];
    snprintf(path, sizeof path, "/proc/self/fd/%d", file);
    int fd = open(path, flags | O_CLOEXEC);
    assert(fd >= 0);
    return fd;
}

static void reject_named(void) {
    const char *scratch = getenv("TMPDIR");
    char path[PATH_MAX];
    assert(scratch && scratch[0] == '/');
    int n = snprintf(path, sizeof path, "%s/pool.XXXXXX", scratch);
    assert(n > 0 && (size_t)n < sizeof path);
    int writer = mkstemp(path);
    assert(writer >= 0 && !ftruncate(writer, WEB_POOL_BYTES));
    int reader = reopen(writer, O_RDONLY);
    offer(reader, 1, "P", false);
    assert(!unlink(path));
    struct statfs fs;
    assert(!fstatfs(reader, &fs));
    if (fs.f_type != TMPFS_MAGIC)
        offer(reader, 1, "P", false);
    assert(!close(reader) && !close(writer));
}

// Inspect only the test mapping's permissions, without attempting a write.
static bool mapped(uintptr_t base) {
    FILE *maps = fopen("/proc/self/maps", "r");
    assert(maps);
    bool found = false;
    char line[1024], access[5];
    uintptr_t first, end;
    while (fgets(line, sizeof line, maps)) {
        if (sscanf(line, "%" SCNxPTR "-%" SCNxPTR " %4s", &first, &end, access) == 3 &&
            first <= base && base < end) {
            assert(first == base && end - first >= WEB_POOL_BYTES && !strcmp(access, "r--s"));
            found = true;
            break;
        }
    }
    assert(!fclose(maps));
    return found;
}

int main(void) {
    int initial = descriptors();
    assert(!socketpair(AF_UNIX, SOCK_STREAM, 0, channel));
    assert(!web_frame(0, 1280, 720));
    reject_named();
    int writer = memfd_create("web-video", MFD_CLOEXEC);
    assert(writer >= 0);
    int reader = reopen(writer, O_RDONLY);
    assert(!ftruncate(writer, WEB_POOL_BYTES - 1));
    offer(reader, 1, "P", false);
    assert(!ftruncate(writer, WEB_POOL_BYTES + 1));
    offer(reader, 1, "P", false);
    assert(!ftruncate(writer, WEB_POOL_BYTES));
    offer(writer, 1, "P", false);
    int write_only = reopen(writer, O_WRONLY), path = reopen(writer, O_PATH);
    offer(write_only, 1, "P", false);
    offer(path, 1, "P", false);
    assert(!close(write_only) && !close(path));
    offer(reader, 0, "P", false);
    offer(reader, 1, "F", false);
    offer(reader, 1, "PP", false);
    offer(reader, 2, "P", false);
    offer(reader, 4, "P", false);
    // The kernel can attach other control records. A truncated
    // credential message must never be interpreted as an fd.
    int extra = 1;
    assert(!setsockopt(channel[1], SOL_SOCKET, SO_PASSCRED, &extra, sizeof extra));
    offer(reader, 1, "P", false);
    extra = 0;
    assert(!setsockopt(channel[1], SOL_SOCKET, SO_PASSCRED, &extra, sizeof extra));
    assert(!web_frame(0, 2, 2));
    offer(reader, 1, "P", true);
    const uint8_t *base = web_frame(0, 1280, 720);
    assert(base && mapped((uintptr_t)base));
    offer(reader, 1, "P", false);
    assert(!web_frame(4, 2, 2) && !web_frame(UINT_MAX, 2, 2));
    assert(!web_frame(0, 0, 2) && !web_frame(0, 2, 0));
    assert(!web_frame(0, 3, 2) && !web_frame(0, 2, 3));
    assert(!web_frame(0, 1282, 720) && !web_frame(0, 1280, 722));
    assert(!web_frame(0, UINT_MAX - 1, UINT_MAX - 1));

    static uint8_t sample[WEB_POOL_STRIDE];
    for (unsigned slot = 0; slot < 4; ++slot) {
        memset(sample, 31 + slot, sizeof sample);
        assert(pwrite(writer, sample, sizeof sample, slot * sizeof sample) == (ssize_t)sizeof sample);
    }
    assert(!close(writer));
    for (unsigned slot = 0; slot < 4; ++slot) {
        const uint8_t *p = base + slot * sizeof sample;
        assert(web_frame(slot, 2, 2) == p && web_frame(slot, 1280, 720) == p);
        memset(sample, 31 + slot, sizeof sample);
        assert(!memcmp(p, sample, sizeof sample));
    }
    uintptr_t address = (uintptr_t)base;
    web_close_pool();
    assert(!web_frame(0, 1280, 720) && !mapped(address));
    web_close_pool();
    offer(reader, 1, "P", false);
    assert(!close(reader) && !close(channel[0]));
    assert(!web_receive_pool(channel[1]) && !close(channel[1]));
    assert(descriptors() == initial);
    puts("Web movie pool descriptor, mapping and slot checks passed.");
}
