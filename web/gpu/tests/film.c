// SPDX-License-Identifier: GPL-2.0-or-later
// A disposable substitute for /view. The real launcher still provides
// isolation and a read-only app mount. Only this fixed offline app works.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <glib.h>
#include <poll.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/stat.h>
#include <unistd.h>

enum { UI_UID = 26183, WIDTH = 1920, HEIGHT = 1080, RATE = 24, COUNT = 12 };
static uint8_t frames[COUNT][6 + 320 * 180 * 3 / 2];
static const char expected[] =
    "b178cb936c8babd65f106bbd3f7c47769351bdcf7b33aefee19d35ddbeff2bf1";

static bool verified(int fd) {
    struct stat st;
    if (fstat(fd, &st) || !S_ISREG(st.st_mode) || st.st_size != (off_t)sizeof frames)
        return false;
    uint8_t *data = (uint8_t *)&frames;
    for (size_t used = 0; used < sizeof frames;) {
        ssize_t n = read(fd, data + used, sizeof frames - used);
        if (n < 0 && errno == EINTR)
            continue;
        if (n <= 0)
            return false;
        used += (size_t)n;
    }
    uint8_t extra;
    if (read(fd, &extra, 1) != 0)
        return false;
    char *digest = g_compute_checksum_for_data(G_CHECKSUM_SHA256, data, sizeof frames);
    bool ok = digest && !strcmp(digest, expected);
    g_free(digest);
    return ok;
}

static bool send_bytes(const void *bytes, size_t length) {
    const uint8_t *p = bytes;
    while (length) {
        ssize_t n = write(STDOUT_FILENO, p, length);
        if (n < 0 && errno == EINTR)
            continue;
        if (n <= 0)
            return false;
        p += n;
        length -= (size_t)n;
    }
    return true;
}

static bool page(void) {
    // Four opaque quadrants. Distinct corners check channel order,
    // orientation and exact restoration of the covered page.
    static const uint8_t colors[4][4] = {
        {48, 32, 16, 255}, {72, 104, 24, 255},
        {96, 40, 80, 255}, {128, 88, 56, 255},
    };
    uint8_t row[WIDTH][4];
    if (!send_bytes("LWE1", 4))
        return false;
    for (int half = 0; half < 2; half++) {
        for (int x = 0; x < WIDTH; x++)
            memcpy(row[x], colors[half * 2 + (x >= WIDTH / 2)], 4);
        for (int y = 0; y < HEIGHT / 2; y++)
            if (!send_bytes(row, sizeof row))
                return false;
    }
    return true;
}

static bool show(int frame) {
    return send_bytes("LWV1", 4) && send_bytes(frames[frame], sizeof frames[frame]);
}

static gint64 offset(int frame) {
    return (gint64)frame * G_USEC_PER_SEC / RATE;
}

static int replay(void) {
    if (!page())
        return 5;
    bool visible = false, playing = false, paused = false;
    int next = 0;
    gint64 start = 0;
    for (;;) {
        int timeout = -1;
        if (playing) {
            gint64 wait = start + offset(next) - g_get_monotonic_time();
            if (wait <= 0) {
                if (!show(next))
                    return 5;
                visible = true;
                next = (next + 1) % COUNT;
                playing = next != 0;
                continue;
            }
            timeout = (int)((wait + 999) / 1000);
        }
        struct pollfd input = {STDIN_FILENO, POLLIN, 0};
        int ready = poll(&input, 1, timeout);
        if (!ready || (ready < 0 && errno == EINTR))
            continue;
        if (ready < 0)
            return 4;
        uint8_t key;
        ssize_t n = read(STDIN_FILENO, &key, 1);
        if (!n)
            return 0;
        if (n < 0 && errno == EINTR)
            continue;
        if (n < 0)
            return 4;
        switch (key) {
        case 'R':
            playing = paused = false;
            if (!show(next))
                return 5;
            visible = true;
            next = (next + 1) % COUNT;
            break;
        case 'L':
            if (visible && !send_bytes("LWX1", 4))
                return 5;
            visible = playing = paused = false;
            next = 0;
            break;
        case 'O':
            if (playing) {
                playing = false;
                paused = true;
            } else {
                if (!paused)
                    next = 0;
                start = g_get_monotonic_time() - offset(next);
                paused = false;
                playing = true;
            }
            break;
        case 'B':
        case 'U':
        case 'D':
        case 'C':
            break;
        default:
            return 4;
        }
    }
}

int main(int argc, char **argv) {
    if (argc != 3 || strcmp(argv[1], "film-test") ||
        (strcmp(argv[2], "full") && strcmp(argv[2], "regions") && strcmp(argv[2], "motion")) ||
        getpid() != 2 || getppid() != 1 || getuid() != UI_UID || geteuid() != UI_UID ||
        getgid() != UI_UID || getegid() != UI_UID || getgroups(0, NULL) ||
        prctl(PR_GET_SECCOMP) != 2 || prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) != 1)
        return 2;
    signal(SIGPIPE, SIG_IGN);
    int fd = open("/app/frames.bin", O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
    if (fd < 0)
        return 3;
    bool valid = verified(fd);
    if (close(fd) || !valid)
        return 3;
    return replay();
}
