// SPDX-License-Identifier: GPL-2.0-or-later
// Standalone Linux host test. Use the project's private scratch wrapper.
#define _GNU_SOURCE
#include "../gpu/reader.h"
#include <assert.h>
#include <dirent.h>
#include <stdlib.h>

static int open_files(void) {
    DIR *dir = opendir("/proc/self/fd");
    assert(dir);
    int count = 0;
    while (readdir(dir))
        count++;
    assert(closedir(dir) == 0);
    return count;
}

static void transfer(const char *tag, int fd, size_t copies, bool credentials, bool expected) {
    int sockets[2];
    assert(socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, sockets) == 0);
    if (credentials) {
        int on = 1;
        assert(setsockopt(sockets[1], SOL_SOCKET, SO_PASSCRED, &on, sizeof on) == 0);
    }
    int before = open_files();
    struct iovec data = {(void *)tag, strlen(tag)};
    struct msghdr msg = {.msg_iov = &data, .msg_iovlen = 1};
    union {
        struct cmsghdr align;
        unsigned char bytes[CMSG_SPACE(32 * sizeof(int))];
    } control = {0};
    if (copies) {
        assert(copies <= 32);
        msg.msg_control = control.bytes;
        msg.msg_controllen = CMSG_SPACE(copies * sizeof fd);
        struct cmsghdr *c = CMSG_FIRSTHDR(&msg);
        c->cmsg_level = SOL_SOCKET;
        c->cmsg_type = SCM_RIGHTS;
        c->cmsg_len = CMSG_LEN(copies * sizeof fd);
        for (size_t i = 0; i < copies; ++i)
            memcpy(CMSG_DATA(c) + i * sizeof fd, &fd, sizeof fd);
    }
    if (*tag)
        assert(sendmsg(sockets[0], &msg, MSG_NOSIGNAL) == (ssize_t)data.iov_len);
    else
        assert(shutdown(sockets[0], SHUT_WR) == 0);
    const unsigned char *original = cast_pixels, *patch = cast_patch;
    bool ok = tag[0] == 'P' ? cast_open_patch(sockets[1]) : cast_open_frame(sockets[1]);
    assert(ok == expected);
    assert(open_files() == before);
    if (!expected)
        assert(cast_pixels == original && cast_patch == patch);
    assert(close(sockets[0]) == 0);
    assert(close(sockets[1]) == 0);
}

int main(void) {
    const char *scratch = getenv("TMPDIR");
    assert(scratch && chdir(scratch) == 0);
    int before = open_files();
    char path[] = "cast-frame.XXXXXX";
    int writer = mkstemp(path);
    int reader = open(path, O_RDONLY);
    int write_only = open(path, O_WRONLY);
    int path_only = open(path, O_PATH);
    assert(writer >= 0 && reader >= 0 && write_only >= 0 && path_only >= 0);
    assert(CAST_FRAME_BYTES == 3110400);
    assert(ftruncate(writer, CAST_FRAME_BYTES) == 0);
    transfer("F", reader, 1, false, false); // Still linked.
    assert(unlink(path) == 0);
    assert(!cast_open_frame(-1));
    transfer("", reader, 0, false, false);
    transfer("F", reader, 0, false, false);
    transfer("X", reader, 1, false, false);
    transfer("FF", reader, 1, false, false);
    transfer("F", reader, 1, true, false);
    transfer("F", reader, 2, false, false);
    transfer("F", reader, 32, false, false);
    transfer("F", writer, 1, false, false);
    transfer("F", write_only, 1, false, false);
    transfer("F", path_only, 1, false, false);
    int ends[2];
    assert(pipe(ends) == 0);
    transfer("F", ends[0], 1, false, false);
    assert(close(ends[0]) == 0 && close(ends[1]) == 0);
    assert(ftruncate(writer, CAST_FRAME_BYTES - 1) == 0);
    transfer("F", reader, 1, false, false);
    assert(ftruncate(writer, CAST_FRAME_BYTES + 1) == 0);
    transfer("F", reader, 1, false, false);
    assert(ftruncate(writer, CAST_FRAME_BYTES) == 0);

    assert(pwrite(writer, "a", 1, 0) == 1);
    transfer("F", reader, 1, false, true);
    assert(cast_pixels && cast_pixels[0] == 'a');
    void *address = (void *)cast_pixels;
    assert(mprotect(address, CAST_FRAME_BYTES, PROT_READ | PROT_WRITE) == -1 && errno == EACCES);
    assert(pwrite(writer, "b", 1, 0) == 1);
    assert(pwrite(writer, "z", 1, CAST_FRAME_BYTES - 1) == 1);
    assert(cast_pixels[0] == 'b' && cast_pixels[CAST_FRAME_BYTES - 1] == 'z');
    transfer("F", reader, 1, false, false);
    transfer("P", reader, 1, false, false); // The frame is shorter than a full overlay.
    char overlay[] = "cast-page.XXXXXX";
    int fill = mkstemp(overlay);
    int view = open(overlay, O_RDONLY);
    assert(fill >= 0 && view >= 0);
    assert(CAST_PAGE_BYTES == 8294400);
    assert(ftruncate(fill, CAST_PAGE_BYTES) == 0);
    transfer("P", view, 1, false, false); // Still linked.
    assert(unlink(overlay) == 0);
    transfer("P", fill, 1, false, false);
    transfer("P", view, 2, false, false);
    transfer("PP", view, 1, false, false);
    assert(ftruncate(fill, CAST_PAGE_BYTES + 1) == 0);
    transfer("P", view, 1, false, false);
    assert(ftruncate(fill, CAST_PAGE_BYTES) == 0);
    transfer("P", view, 1, false, true);
    assert(cast_patch && cast_patch != cast_pixels);
    void *controls = (void *)cast_patch;
    assert(mprotect(controls, CAST_PAGE_BYTES, PROT_READ | PROT_WRITE) == -1 && errno == EACCES);
    assert(pwrite(fill, "p", 1, 0) == 1 && pwrite(fill, "q", 1, CAST_PAGE_BYTES - 1) == 1);
    assert(cast_patch[0] == 'p' && cast_patch[CAST_PAGE_BYTES - 1] == 'q' && cast_pixels[0] == 'b');
    transfer("P", view, 1, false, false);
    cast_close_frame();
    unsigned char resident;
    assert(!cast_patch && mincore(controls, 1, &resident) == -1 && errno == ENOMEM);
    transfer("P", view, 1, false, false);
    assert(close(fill) == 0 && close(view) == 0);
    assert(!cast_pixels && mincore(address, 1, &resident) == -1 && errno == ENOMEM);
    cast_close_frame();
    transfer("F", reader, 1, false, false); // One installation for this process.
    assert(close(reader) == 0 && close(writer) == 0);
    assert(close(write_only) == 0 && close(path_only) == 0);
    assert(open_files() == before);
    return 0;
}
