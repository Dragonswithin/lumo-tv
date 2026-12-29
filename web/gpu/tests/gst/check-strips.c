// SPDX-License-Identifier: GPL-2.0-or-later
// The viewer's WPE buffer is invalid after frame(). Drive the same GLib
// timer with a buffer that changes immediately after each paint.
#include <glib.h>
#include <string.h>
#include <errno.h>
#include <sys/uio.h>
#include <unistd.h>

#ifdef LUMO_CAPTION_TEST
#define LUMO_MEDIA_CLOCK 1
#define LUMO_MEDIA_TRACKS 1
#define LUMO_ONE_WEB_NAMESPACE 1
static guint picture_count;
#else
#define LUMO_LITEFIN_TEST 1
#endif
#define LUMO_PLAYER_CONTROLS 1
enum { WIDTH = 1920, HEIGHT = 1080 };
static gboolean test_video_showing;
static GMainLoop *loop;
static GByteArray *output;
static gboolean write_all(const void *data, gsize len) {
    g_byte_array_append(output, data, len);
    return TRUE;
}

// Simulate interruptions, short writes (including mid-pixel) and a closed
// receiver without writing test output to the viewer's real descriptor.
static gsize limit = G_MAXSIZE;
static gboolean interrupt;
static guint calls;
static ssize_t capture(int fd, const struct iovec *rows, int count) {
    g_assert_cmpint(fd, ==, STDOUT_FILENO);
    g_assert_cmpint(count, >, 0);
    g_assert_cmpint(count, <=, 128);
    calls++;
    if (interrupt) {
        interrupt = FALSE;
        errno = EINTR;
        return -1;
    }
    gsize sent = 0;
    for (int i = 0; i < count && sent < limit; i++) {
        g_assert_cmpuint(rows[i].iov_len, >, 0);
        gsize bytes = MIN(rows[i].iov_len, limit - sent);
        write_all(rows[i].iov_base, bytes);
        sent += bytes;
    }
    return (ssize_t)sent;
}
#define writev capture
#include "strips.h"
#undef writev

static guint8 frame[HEIGHT * STRIDE];
static guint8 *row(guint i) {
    return frame + (i < TITLE ? i : HEIGHT - TRANSPORT + i - TITLE) * STRIDE;
}

static guint little(const guint8 *p) {
    return p[0] | ((guint)p[1] << 8);
}

// Independent decoder. Check BGRA including alpha and exact literal
// endpoints, and require the wire to end at the last literal byte.
static guint verify(gboolean compact) {
    g_assert_cmpuint(output->len, >=, 8);
    g_assert_cmpmem(output->data, 4, compact ? "LWO2" : "LWO1", 4);
    g_assert_cmpuint(little(output->data + 4), ==, TITLE);
    g_assert_cmpuint(little(output->data + 6), ==, TRANSPORT);
    guint size = output->len;
    guint pos = 8 + (compact ? 8 * (TITLE + TRANSPORT) : 0);
    g_assert_cmpuint(size, >=, pos);
    if (compact)
        g_assert_cmpuint(size, <, 8 + sizeof player_controls.strips);
    for (guint i = 0; i < TITLE + TRANSPORT; i++) {
        if (!compact) {
            g_assert_cmpuint(pos + STRIDE, <=, size);
            g_assert_cmpmem(output->data + pos, STRIDE, row(i), STRIDE);
            pos += STRIDE;
            continue;
        }
        const guint8 *entry = output->data + 8 + i * 8;
        guint left = little(entry), count = little(entry + 2);
        g_assert_cmpuint(left + count, <=, WIDTH);
        g_assert_cmpuint(pos + count * 4, <=, size);
        g_assert_cmpmem(entry + 4, 4, row(i), 4);
        if (count) {
            g_assert_cmpuint(left, >, 0);
            g_assert_true(memcmp(entry + 4, output->data + pos, 4) != 0);
            g_assert_true(memcmp(entry + 4, output->data + pos + (count - 1) * 4, 4) != 0);
        } else {
            g_assert_cmpuint(left, ==, 0);
        }
        guint8 decoded[STRIDE];
        for (guint x = 0; x < WIDTH; x++)
            memcpy(decoded + x * 4, entry + 4, 4);
        memcpy(decoded + left * 4, output->data + pos, count * 4);
        g_assert_cmpmem(decoded, STRIDE, row(i), STRIDE);
        pos += count * 4;
    }
    g_assert_cmpuint(pos, ==, size);
    g_byte_array_set_size(output, 0);
    return size;
}

#if defined(LUMO_CAPTION_TEST) && !defined(LUMO_CAPTION_COALESCE)
static void immediate(void) {
    player_controls.visible = TRUE;
    test_player_paint(frame);
    g_assert_cmpuint(output->len, ==, 0);
    test_video_showing = TRUE;
    picture_count++;
    test_player_present();
    verify(TRUE);
    for (unsigned n = 0; n < 3; ++n) {
        // Same line on both sides, then a different line and a clear.
        test_player_segment();
        test_player_paint(frame);
        g_assert_false(player_controls.saved);
        g_assert_cmpuint(output->len, ==, 0);
        picture_count++;
        player_controls.await_picture = FALSE;
        test_player_present();
        g_assert_cmpuint(output->len, ==, 0);
        if (n)
            row(TITLE)[7] = n == 1 ? 127 : 0;
        test_player_paint(frame);
        g_assert_cmpuint(player_controls.pending, ==, 0);
        verify(TRUE);
        test_player_paint(frame);
        g_assert_cmpuint(output->len, ==, 0);
    }
    g_assert_cmpuint(calls, ==, 1);
    test_player_hide(TRUE);
    g_assert_cmpuint(output->len, ==, 0);
}
#else
static void dispatch(void) {
    GSource *timer = g_main_context_find_source_by_id(NULL, player_controls.pending);
    g_assert_nonnull(timer);
    g_source_set_ready_time(timer, 0);
    g_assert_true(g_main_context_iteration(NULL, FALSE));
    g_assert_cmpuint(player_controls.pending, ==, 0);
}

static void timing(void) {
    test_player_paint(frame);
    g_assert_false(player_controls.saved);
    player_controls.visible = TRUE;
    // Only alpha differs from the rest of each row.
    row(0)[3] = 11;
    row(TITLE)[3] = 33;
    test_player_paint(frame);
    g_assert_cmpuint(player_controls.pending, ==, 0);
    row(0)[3] = 22;
    test_video_showing = TRUE;
    test_player_present();
    dispatch();
    row(0)[3] = 11;
    verify(TRUE);

    row(0)[3] = 22;
    test_player_paint(frame);
    guint timer = player_controls.pending;
    row(0)[3] = 44;
    test_player_paint(frame);
    g_assert_cmpuint(player_controls.pending, ==, timer);
    row(0)[3] = 55;
    dispatch();
    row(0)[3] = 44;
    verify(TRUE);
    frame[TITLE * STRIDE]++;
    test_player_paint(frame);
    g_assert_cmpuint(player_controls.pending, ==, 0);

    frame[1]++;
    test_player_paint(frame);
    timer = player_controls.pending;
    test_player_hide(FALSE);
    test_player_hide(FALSE);
    g_assert_null(g_main_context_find_source_by_id(NULL, timer));
    g_assert_cmpmem(output->data, output->len, "LWO1\0\0\0\0", 8);
    g_byte_array_set_size(output, 0);

    player_controls.visible = TRUE;
    test_player_paint(frame);
    test_player_hide(TRUE);
    test_player_present();
    g_assert_false(player_controls.saved);
    g_assert_cmpuint(player_controls.pending, ==, 0);
    g_assert_cmpuint(output->len, ==, 0);
}

static void seek(void) {
    player_controls.visible = test_video_showing = TRUE;
    test_player_paint(frame);
    dispatch();
    verify(TRUE);
    test_player_paint(frame);
    g_assert_cmpuint(player_controls.pending, ==, 0);

    // An unfinished repaint from the old segment must never overwrite
    // the new one. A flush and a new segment can both arrive.
    frame[0]++;
    test_player_paint(frame);
    guint timer = player_controls.pending;
    g_assert_cmpuint(timer, !=, 0);
    test_player_segment();
    test_player_segment();
    g_assert_null(g_main_context_find_source_by_id(NULL, timer));
    test_player_paint(frame);
    g_assert_false(player_controls.saved);
    g_assert_cmpuint(player_controls.pending, ==, 0);
    g_assert_cmpuint(output->len, ==, 0);

    // Back at the original cue, require a new paint, even if identical.
    frame[0]--;
    player_controls.await_picture = FALSE;
    test_player_present();
    g_assert_cmpuint(player_controls.pending, ==, 0);
    test_player_paint(frame);
    dispatch();
    verify(TRUE);
    test_player_paint(frame);
    g_assert_cmpuint(player_controls.pending, ==, 0);
    test_player_segment();
    test_player_hide(TRUE);
    g_assert_false(player_controls.await_picture);
    g_assert_cmpuint(output->len, ==, 0);
}

static void layouts(void) {
    player_controls.visible = TRUE;
    for (guint i = 0; i < TITLE + TRANSPORT; i++) {
        guint8 alpha = i % 256;
        guint8 pixel[4] = {alpha / 3, alpha / 2, alpha, alpha};
        for (guint x = 0; x < WIDTH; x++)
            memcpy(row(i) + 4 * x, pixel, 4);
    }
    calls = 0;
    test_player_paint(frame);
    dispatch();
    g_assert_cmpuint(verify(TRUE), ==, 8 + 8 * (TITLE + TRANSPORT));
    g_assert_cmpuint(calls, ==, 0);

    // Vary both boundaries, including an internal background run, a
    // singleton at the last column and a span wider than 255 pixels.
    const guint8 accent[] = {1, 0, 0, 1};
    guint pixels = 0;
    for (guint i = 0; i < TITLE + TRANSPORT; i++) {
        if (i % 9 == 0)
            continue;
        guint left = i == 1 ? WIDTH - 1 : 1 + (i * 73) % 1400;
        guint count = i == 1 ? 1 : i == TITLE - 1 ? 386 : 192;
        memcpy(row(i) + left * 4, accent, 4);
        memcpy(row(i) + (left + count - 1) * 4, accent, 4);
        pixels += count;
    }
    test_player_paint(frame);
    dispatch();
    g_assert_cmpuint(calls, ==, 4);
    guint bytes = verify(TRUE);
    g_assert_cmpuint(bytes, ==, 8 + 8 * (TITLE + TRANSPORT) + pixels * 4);
    g_print("Synthetic spans omitted %.2f%% of pixels, %u bytes including headers.\n",
            100.0 * (1.0 - (double)pixels / ((TITLE + TRANSPORT) * WIDTH)), bytes);
    limit = 1001;
    interrupt = TRUE;
    g_assert_true(test_player_send());
    g_assert_false(interrupt);
    g_assert_cmpuint(verify(TRUE), ==, bytes);
    limit = 0;
    g_assert_false(test_player_send());
    g_byte_array_set_size(output, 0);
    limit = G_MAXSIZE;

    // One leftover pixel per row costs more with descriptors. Two tie
    // exactly. The first four-byte saving selects the compact format.
    calls = 0;
    for (guint i = 0; i < TITLE + TRANSPORT; i++)
        for (guint x = 1; x < WIDTH; x++)
            memcpy(row(i) + x * 4, accent, 4);
    test_player_paint(frame);
    dispatch();
    verify(FALSE);
    for (guint i = 0; i < TITLE + TRANSPORT; i++)
        memcpy(row(i) + 4, row(i), 4);
    test_player_paint(frame);
    dispatch();
    verify(FALSE);
    g_assert_cmpuint(calls, ==, 0);
    memcpy(row(0) + 8, row(0), 4);
    test_player_paint(frame);
    dispatch();
    g_assert_cmpuint(verify(TRUE), ==, 8 + sizeof player_controls.strips - 4);
    test_player_hide(TRUE);
    g_assert_cmpuint(output->len, ==, 0);
}

#endif

int main(void) {
    output = g_byte_array_new();
#if defined(LUMO_CAPTION_TEST) && !defined(LUMO_CAPTION_COALESCE)
    immediate();
    g_print("Immediate caption paints passed repeat, paused seek, change and clear.\n");
#else
    timing();
    seek();
    layouts();
    g_print("Player strips passed exact decode, dense fallback, timer, seek, buffer reuse, hide and exit.\n");
#endif
    g_byte_array_unref(output);
}
