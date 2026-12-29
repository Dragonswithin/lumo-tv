// SPDX-License-Identifier: GPL-2.0-or-later
// Host-only clock and key multiplexing. No filesystem listener, WebKit,
// device, display or sound server.
#define _GNU_SOURCE
#include <glib.h>
#include "receiver.h"
#include "feedback.h"

static int failures;

static gboolean media_forward(const guint8 *header, const guint8 *data, gsize size) {
    g_assert_not_reached();
}

static void media_broken(void) {
    g_assert(mr_failed && mr_tracks[1].fd < 0);
    ++failures;
}

static void message(guint8 *bytes) {
    g_assert(media_clock_byte(0xff));
    for (int i = 0; i < 32; ++i)
        g_assert(media_clock_byte(bytes[i]));
}

static void empty(int fd) {
    guint8 byte;
    g_assert(recv(fd, &byte, 1, MSG_DONTWAIT) == -1 && errno == EAGAIN);
}

int main(void) {
    (void)media_listen;
    int fd[2], video[2];
    g_assert(!socketpair(AF_UNIX, SOCK_STREAM, 0, fd));
    g_assert(!socketpair(AF_UNIX, SOCK_STREAM, 0, video));
    mr_tracks[0].fd = video[0];
    struct mr_reader *r = &mr_tracks[1];
    r->fd = fd[0];
    r->pipeline = 1;
    r->track = 3;
    r->segment = 5;
    // Valid numeric fields can contain both the marker and key bytes.
    guint8 bytes[32] = "LCK1", received[32];
    bytes[4] = 1;
    bytes[8] = 3;
    bytes[12] = 5;
    bytes[16] = 1;
    bytes[20] = 2;
    bytes[24] = 0xff;
    bytes[25] = 'O';
    bytes[26] = 'R';
    g_assert(!media_clock_byte('O'));
    for (int state = MR_EMPTY; state <= MR_STOPPED; ++state) {
        r->state = state;
        g_assert(media_clock_byte(0xff));
        for (int i = 0; i < 32; ++i) {
            empty(fd[1]);
            g_assert(media_clock_byte(bytes[i]));
        }
        if (state == MR_RUN || state == MR_ENDED) {
            g_assert(recv(fd[1], received, 32, MSG_DONTWAIT) == 32);
            g_assert(!memcmp(received, bytes, 32));
        }
        empty(fd[1]);
        empty(video[1]);
        g_assert(!media_clock_byte('B'));
    }
    // A queued reply cannot cross a seek. Full buffers must not block
    // the remote or leave a fragment for the next reply.
    r->state = MR_RUN;
    ++r->segment;
    message(bytes);
    empty(fd[1]);
    --r->segment;
    int count = 0;
    while (send(fd[0], bytes, 32, MSG_DONTWAIT | MSG_NOSIGNAL) == 32)
        ++count;
    g_assert(count > 0 && errno == EAGAIN);
    message(bytes);
    g_assert(!failures && !media_clock_byte('L'));
    for (int i = 0; i < count; ++i)
        g_assert(recv(fd[1], received, 32, MSG_DONTWAIT) == 32);
    empty(fd[1]);
    r->state = MR_ENDED;
    close(fd[1]);
    message(bytes);
    g_assert(!failures);
    // Any malformed record, even after an orderly disconnect, closes
    // both streams. No byte of the bad payload reaches key handling.
    bytes[20] = 4;
    message(bytes);
    g_assert(failures == 1 && mr_tracks[0].fd == -1);
    close(video[1]);
    return 0;
}
