// SPDX-License-Identifier: GPL-2.0-or-later
// Opt-in guest tests for Litefin controls and WebKit's native subtitles.
// WPE owns its backing buffer. Copy pending pixels before frame returns.
#pragma once
#if !defined(LUMO_PLAYER_CONTROLS) || (!defined(LUMO_LITEFIN_TEST) && !defined(LUMO_CAPTION_TEST))
#error "Player strips require an isolated player fixture"
#endif
#if defined(LUMO_CAPTION_TEST) && (!defined(LUMO_MEDIA_CLOCK) || !defined(LUMO_MEDIA_TRACKS) || \
    !defined(LUMO_ONE_WEB_NAMESPACE) || defined(LUMO_LITEFIN_TEST))
#error "Captions require the clocked offline film-lab fixture"
#endif
#include <errno.h>
#include <sys/uio.h>
#include <unistd.h>
#include "trace.h"

// The measured title occupies the first 176 rows and transport the last
// 352. Round up to the next 90-row boundary on this 1080-line player.
// The remaining half belongs only to video. No arbitrary app coordinates.
enum { TITLE = 180, TRANSPORT = 360, STRIDE = WIDTH * 4 };
static struct {
    gboolean visible, saved, sent, await_picture;
    guint pending;
    guint8 strips[(TITLE + TRANSPORT) * STRIDE];
} player_controls;

// LWO2 has a fixed table followed by the literal spans in row order.
// Each background is the exact leftmost pixel, including its alpha.
struct strip_row {
    guint16 left, count;
    guint8 background[4];
};
G_STATIC_ASSERT(sizeof(struct strip_row) == 8);

static gboolean test_player_spans(struct iovec *rows, int count) {
    while (count) {
        ssize_t sent = writev(STDOUT_FILENO, rows, count);
        if (sent < 0 && errno == EINTR)
            continue;
        if (sent <= 0)
            return FALSE;
        while (count && (gsize)sent >= rows->iov_len) {
            sent -= (ssize_t)rows->iov_len;
            rows++;
            count--;
        }
        if (sent && count) {
            rows->iov_base = (guint8 *)rows->iov_base + sent;
            rows->iov_len -= sent;
        }
    }
    return TRUE;
}

static gboolean test_player_send(void) {
    const guint16 heights[] = {GUINT16_TO_LE(TITLE), GUINT16_TO_LE(TRANSPORT)};
    struct strip_row table[TITLE + TRANSPORT];
    gsize size = sizeof table;
    for (guint i = 0; i < G_N_ELEMENTS(table); i++) {
        const guint8 *row = player_controls.strips + i * STRIDE;
        guint left = 1, right = WIDTH;
        while (left < right && !memcmp(row, row + left * 4, 4))
            left++;
        while (right > left && !memcmp(row, row + (right - 1) * 4, 4))
            right--;
        guint count = right - left;
        size += count * 4;
        // Neither format can change after the first byte is sent.
        if (size >= sizeof player_controls.strips)
            return write_all("LWO1", 4) && write_all(heights, sizeof heights) &&
                   write_all(player_controls.strips, sizeof player_controls.strips);
        table[i].left = GUINT16_TO_LE(count ? left : 0);
        table[i].count = GUINT16_TO_LE(count);
        memcpy(table[i].background, row, 4);
    }
    if (!write_all("LWO2", 4) || !write_all(heights, sizeof heights) ||
        !write_all(table, sizeof table))
        return FALSE;
    // Gather spans from the saved strips without a second pixel buffer.
    struct iovec span[128];
    guint n = 0;
    for (guint i = 0; i < G_N_ELEMENTS(table); i++) {
        guint count = GUINT16_FROM_LE(table[i].count);
        if (!count)
            continue;
        guint offset = i * STRIDE + GUINT16_FROM_LE(table[i].left) * 4;
        span[n++] = (struct iovec){player_controls.strips + offset, count * 4};
        if (n == G_N_ELEMENTS(span)) {
            if (!test_player_spans(span, n))
                return FALSE;
            n = 0;
        }
    }
    return test_player_spans(span, n);
}

static gboolean test_player_flush(gpointer data) {
    (void)data;
    player_controls.pending = 0;
    if (test_video_showing && player_controls.visible && player_controls.saved) {
        test_mark("send", 0);
        player_controls.sent = test_player_send();
#ifdef LUMO_CAPTION_TEST
        g_printerr("lab caption submit %u %u\n", picture_count, player_controls.sent);
#endif
        test_mark("sent", player_controls.sent);
        if (!player_controls.sent)
            g_main_loop_quit(loop);
    }
    return G_SOURCE_REMOVE;
}

static void test_player_cancel_paint(void) {
    if (player_controls.pending)
        g_source_remove(player_controls.pending);
    player_controls.pending = 0;
    player_controls.saved = FALSE;
}

static void test_player_segment(void) {
    // A seek drops the old upper layer. Even when a subtitle spans
    // both positions its next paint must reach the new picture once.
    // Discard any queued paint instead of replaying the previous line.
    test_player_cancel_paint();
    player_controls.await_picture = TRUE;
}

static void test_player_hide(gboolean leaving) {
    test_player_cancel_paint();
    // LWX1 also clears controls. Send an explicit clear only when the
    // app hides them while keeping the same video sample on screen.
    if (!leaving && test_video_showing && player_controls.sent &&
        !write_all("LWO1\0\0\0\0", 8))
        g_main_loop_quit(loop);
    player_controls.sent = player_controls.visible = FALSE;
    if (leaving)
        player_controls.await_picture = FALSE;
}

// The first WPE paint can arrive before the first movie sample. Wait
// for that sample. Unchanged video must never reschedule an overlay.
static void test_player_present(void) {
    if (!test_video_showing || !player_controls.visible || !player_controls.saved ||
        player_controls.pending)
        return;
#if defined(LUMO_CAPTION_TEST) && !defined(LUMO_CAPTION_COALESCE)
    // Each changed paint in this fixture is a timed cue edge.
    test_player_flush(NULL);
#else
    // Coalesce repeated opacity and progress paints, even when paused.
    player_controls.pending = g_timeout_add(125, test_player_flush, NULL);
#endif
}

static void test_player_paint(const guint8 *pixels) {
    if (!player_controls.visible || player_controls.await_picture)
        return;
    const guint8 *bottom = pixels + (HEIGHT - TRANSPORT) * STRIDE;
    guint8 *saved = player_controls.strips;
    if (player_controls.saved && !memcmp(saved, pixels, TITLE * STRIDE) &&
        !memcmp(saved + TITLE * STRIDE, bottom, TRANSPORT * STRIDE))
        return;
#ifdef LUMO_CAPTION_TEST
    // Count only changed WPE paints. The generated movie has no colored
    // pixels in this crop. Also diagnose unstyled text or an opaque hole.
    guint yellow = 0, cyan = 0, white = 0, alpha = 0;
    for (guint y = 0; y < TRANSPORT; y += 3) {
        for (guint x = WIDTH / 8; x < WIDTH * 7 / 8; x += 3) {
            const guint8 *p = bottom + y * STRIDE + x * 4;
            yellow += p[1] > 180 && p[2] > 180 && p[0] < 80;
            cyan += p[1] > 180 && p[0] > 180 && p[2] < 80;
            white += p[1] > 180 && p[0] > 180 && p[2] > 180;
            alpha += p[3] != 0;
        }
    }
    g_printerr("lab caption paint %u %u %u %u %u\n", picture_count, yellow, cyan, white, alpha);
#endif
    memcpy(saved, pixels, TITLE * STRIDE);
    memcpy(saved + TITLE * STRIDE, bottom, TRANSPORT * STRIDE);
    player_controls.saved = TRUE;
    test_player_present();
}
