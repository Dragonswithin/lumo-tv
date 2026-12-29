// SPDX-License-Identifier: GPL-2.0-or-later
// Test-only decoder. One known Annex B clip on stdin. Each stdout record
// is width LE16, height LE16, full, sd, then contiguous Y, U and V planes.
// No player, clock, audio, GPU, display or device interface is linked.
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <grp.h>
#include <libavcodec/avcodec.h>
#include <libavutil/mem.h>
#include <libavutil/sha.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <unistd.h>
#include "fixture.h"

int constrain(int online);
void lumo_h264_quiet(void);
AVCodecContext *lumo_h264_open(void);
int lumo_h264_push(AVCodecContext *, const uint8_t *, int, int64_t);
int lumo_h264_next(AVCodecContext *, AVFrame **, int64_t *, int *);
int lumo_h264_copy(const AVFrame *, uint8_t *, int);

enum { WIDTH = 320, HEIGHT = 180, FRAMES = 12, RATE = 24, UID = 26187 };
static uint8_t clip[CLIP_BYTES];
static uint8_t record[6 + WIDTH * HEIGHT * 3 / 2];
_Static_assert(sizeof offsets / sizeof offsets[0] == FRAMES + 1, "wrong clip");

static bool isolate(void) {
    // The lab may start this process with privileges. It needs only two
    // streams and unprivileged threads, even for the first packet.
    if (setrlimit(RLIMIT_CORE, &(struct rlimit){0, 0}) || clearenv())
        return false;
    DIR *fds = opendir("/proc/self/fd");
    if (!fds)
        return false;
    while (true) {
        errno = 0;
        struct dirent *entry = readdir(fds);
        if (!entry) {
            if (errno)
                return false;
            break;
        }
        int fd = atoi(entry->d_name);
        if (fd > 1 && fd != dirfd(fds) && close(fd))
            return false;
    }
    if (closedir(fds) || setrlimit(RLIMIT_NOFILE, &(struct rlimit){2, 2}))
        return false;
    if (!geteuid() && (setgroups(0, NULL) || setresgid(UID, UID, UID) ||
                       setresuid(UID, UID, UID) || getgroups(0, NULL) != 0))
        return false;
    return getuid() && geteuid() && getgid() && getegid() &&
           !prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) && !constrain(0) &&
           prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) == 1 && prctl(PR_GET_SECCOMP) == 2;
}

static bool transfer(int fd, uint8_t *p, size_t n) {
    while (n) {
        ssize_t count = fd ? write(fd, p, n) : read(fd, p, n);
        if (count < 0 && errno == EINTR)
            continue;
        if (count <= 0)
            return false;
        n -= (size_t)count;
        p += count;
    }
    return true;
}

static bool matching_clip(void) {
    uint8_t extra, hash[32];
    if (!transfer(0, clip, sizeof clip) || read(0, &extra, 1) != 0)
        return false;
    struct AVSHA *sha = av_sha_alloc();
    if (!sha)
        return false;
    bool ok = !av_sha_init(sha, 256);
    if (ok) {
        av_sha_update(sha, clip, sizeof clip);
        av_sha_final(sha, hash);
        ok = !memcmp(hash, digest, sizeof hash);
    }
    av_free(sha);
    return ok;
}

static int64_t timestamp(int frame) {
    return (int64_t)frame * 1000000 / RATE;
}

static bool decode(AVCodecContext *decoder) {
    int count = 0;
    // Encoded without B-frames. Flush delayed threaded output on EOF.
    for (int i = 0; i <= FRAMES; i++) {
        int length = i == FRAMES ? 0 : offsets[i + 1] - offsets[i];
        const uint8_t *data = length ? clip + offsets[i] : NULL;
        if (lumo_h264_push(decoder, data, length, timestamp(i)) < 0)
            return false;
        for (;;) {
            int shape[4];
            int64_t pts;
            AVFrame *frame = NULL;
            int got = lumo_h264_next(decoder, &frame, &pts, shape);
            if (!got)
                break;
            if (got != 1 || !frame)
                return false;
            int bytes = sizeof record - 6;
            bool ok = count < FRAMES && pts == timestamp(count) &&
                      shape[0] == WIDTH && shape[1] == HEIGHT && !shape[2] && !shape[3] &&
                      frame->colorspace == AVCOL_SPC_BT709 && frame->color_range == AVCOL_RANGE_MPEG &&
                      lumo_h264_copy(frame, record + 6, bytes) == bytes;
            av_frame_free(&frame);
            if (!ok)
                return false;
            for (int axis = 0; axis < 2; axis++) {
                record[axis * 2] = (uint8_t)shape[axis];
                record[axis * 2 + 1] = (uint8_t)(shape[axis] >> 8);
                record[4 + axis] = (uint8_t)shape[2 + axis];
            }
            if (!transfer(1, record, sizeof record))
                return false;
            count++;
        }
    }
    return count == FRAMES;
}

int main(void) {
    alarm(60);
    if (!isolate())
        return 2;
    if (!matching_clip())
        return 3;
    lumo_h264_quiet();
    AVCodecContext *decoder = lumo_h264_open();
    if (!decoder)
        return 4;
    bool ok = decode(decoder);
    avcodec_free_context(&decoder);
    return ok ? 0 : 5;
}
