// SPDX-License-Identifier: GPL-2.0-or-later
// Native host harness. Compile only against the disposable test copy.
#define _GNU_SOURCE
#include <glib.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/socket.h>

// The host has no guest PID namespaces. Test the zero-PID exception
// while retaining the real Unix socket and kernel-supplied user ID.
static const char *mode;
static guint peers;
static int test_cred(int fd, int level, int opt, void *out, socklen_t *length) {
    int result = getsockopt(fd, level, opt, out, length);
    if (!result && level == SOL_SOCKET && opt == SO_PEERCRED && *length == sizeof(struct ucred)) {
        struct ucred *cred = out;
        ++peers;
        if (g_str_equal(mode, "zero") || (g_str_equal(mode, "switch") && peers == 1))
            cred->pid = 0;
        if (g_str_equal(mode, "baduid"))
            ++cred->uid;
    }
    return result;
}
#define getsockopt test_cred
#include "receiver.h"
#undef getsockopt

static guint received, broken;

static gboolean media_forward(const guint8 header[56], const guint8 *data, gsize size) {
    g_assert(!broken && !!data == !!size && size == mr_u32(header + 28));
    // Fixed-size evidence for the test driver. No payloads leave the process.
    gchar *digest = g_compute_checksum_for_data(G_CHECKSUM_SHA256, data, size);
    g_assert(fwrite(header, 1, 56, stdout) == 56 && fwrite(digest, 1, 64, stdout) == 64);
    g_assert(!fflush(stdout));
    g_free(digest);
    ++received;
    return !g_str_equal(mode, "reject");
}

static void media_broken(void) {
    g_assert(!broken++);
    for (guint i = 0; i < G_N_ELEMENTS(mr_tracks); ++i) {
        struct mr_reader *r = &mr_tracks[i];
        g_assert(r->fd == -1 && r->listener == -1 && !r->timer && !r->input && !r->accepts);
    }
}

int main(int argc, char **argv) {
    g_assert(argc == 3);
    mode = argv[1];
    guint expected = (guint)atoi(argv[2]);
    if (!media_listen())
        return 12;
    g_assert(!media_listen());
    g_assert(putchar('R') == 'R' && !fflush(stdout));
    // Permit final bytes, HUP and a replacement to be queued together.
    g_assert(getchar() == 'G');
    while (!broken && (!expected || received < expected || mr_tracks[0].fd >= 0 ||
                       mr_tracks[1].fd >= 0))
        g_main_context_iteration(NULL, TRUE);
    if (!broken)
        mr_shutdown();
    return broken ? 11 : 0;
}
