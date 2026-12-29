// SPDX-License-Identifier: GPL-2.0-or-later
// Native unit tests for the lab-only timing reader. No WebKit or devices.
#define WIDTH 1920
#define HEIGHT 1080
#include "cycle.h"

static void put_time(guint8 *p, guint64 value) {
    value = GUINT64_TO_LE(value);
    memcpy(p, &value, 8);
}

static void put_word(guint8 *p, guint32 value) {
    value = GUINT32_TO_LE(value);
    memcpy(p, &value, 4);
}

static void boundary(struct cycle *session, guint32 seq, guint64 start, gboolean first_pcm) {
    struct test_stamp video = {.sequence = seq, .flags = T_DISCONT, .pts = start};
    struct test_stamp sound = {.sequence = seq + 7, .flags = T_DISCONT, .pts = start + 21333};
    g_assert_cmpint(cycle_packet(session, first_pcm, first_pcm ? &sound : &video), ==, P_BOUNDARY);
    g_assert_cmpint(cycle_packet(session, !first_pcm, first_pcm ? &video : &sound), ==, P_CONTINUE);
    g_assert_cmpint(cycle_packet(session, FALSE, &video), ==, P_REFUSE);
    guint8 header[16], expected[16];
    cycle_header(session, header);
    memcpy(expected, "LPB1", 4);
    put_word(expected + 4, session->generation);
    put_time(expected + 8, start);
    g_assert_cmpmem(header, sizeof header, expected, sizeof expected);
    sound.flags = 0;
    g_assert_cmpint(cycle_packet(session, TRUE, &sound), ==, P_CONTINUE);
    sound.sequence++;
    g_assert_cmpint(cycle_packet(session, TRUE, &sound), ==, P_REFUSE);
}

static void publisher_keys(void) {
    struct cycle play = {0};
    guint step = 0;
    g_assert_cmpint(publisher_key(&play, &step, 'D', TRUE, FALSE, FALSE), ==, C_PASS);
    g_assert_cmpint(publisher_key(&play, &step, 'O', TRUE, FALSE, FALSE), ==, C_PASS);
    g_assert_cmpint(publisher_key(&play, &step, 'O', TRUE, FALSE, FALSE), ==, C_START);
    g_assert_true(cycle_action(&play, C_START));
    boundary(&play, 3, 0, FALSE);

    guint other = step;
    g_assert_cmpint(publisher_key(&play, &other, 'L', TRUE, TRUE, TRUE), ==, C_REWIND);
    other = step;
    g_assert_cmpint(publisher_key(&play, &other, 'O', TRUE, FALSE, TRUE), ==, C_STOP);
    other = step;
    g_assert_cmpint(publisher_key(&play, &other, 'O', TRUE, TRUE, FALSE), ==, C_STOP);
    g_assert_cmpint(publisher_key(&play, &step, 'O', TRUE, TRUE, TRUE), ==, C_HOLD);
    g_assert_true(cycle_action(&play, C_HOLD));
    struct test_stamp late = {.sequence = 3};
    g_assert_cmpint(cycle_packet(&play, FALSE, &late), ==, P_REFUSE);
    late.sequence += 7;
    g_assert_cmpint(cycle_packet(&play, TRUE, &late), ==, P_REFUSE);
    for (int i = 0; i < 2; i++)
        g_assert_cmpint(publisher_key(&play, &step, 'B', TRUE, TRUE, FALSE), ==, C_PASS);
    g_assert_cmpint(play.action, ==, C_HOLD);
    g_assert_cmpint(publisher_key(&play, &step, 'O', TRUE, TRUE, FALSE), ==, C_DISMISS);
    g_assert_false(cycle_action(&play, C_DISMISS));
    g_assert_false(cycle_action(&play, C_RESUME));
}

static void generations(void) {
    struct cycle session = {0};
    struct test_stamp stale = {.sequence = 3, .flags = T_DISCONT};
    g_assert_cmpint(cycle_packet(&session, FALSE, &stale), ==, P_REFUSE);
    g_assert_true(cycle_action(&session, C_START));
    boundary(&session, 3, 0, FALSE);
    g_assert_true(cycle_action(&session, C_HOLD));
    g_assert_cmpint(cycle_packet(&session, FALSE, &stale), ==, P_REFUSE);
    g_assert_true(cycle_action(&session, C_RESUME));
    g_assert_cmpint(cycle_packet(&session, FALSE, &stale), ==, P_REFUSE);
    struct test_stamp wrong = {.sequence = 4, .flags = T_DISCONT, .pts = 1500000};
    g_assert_cmpint(cycle_packet(&session, FALSE, &wrong), ==, P_REFUSE);
    wrong.pts = 1750010;
    g_assert_cmpint(cycle_packet(&session, FALSE, &wrong), ==, P_REFUSE);
    struct cycle mixed = session;
    wrong.pts = 1750000;
    g_assert_cmpint(cycle_packet(&mixed, FALSE, &wrong), ==, P_BOUNDARY);
    wrong.pts = 2021333;
    g_assert_cmpint(cycle_packet(&mixed, TRUE, &wrong), ==, P_REFUSE);
    g_assert_false(cycle_action(&mixed, C_RIGHT));
    boundary(&session, 4, 1750000, TRUE);
    g_assert_true(cycle_action(&session, C_RIGHT));
    g_assert_cmpint(cycle_packet(&session, FALSE, &wrong), ==, P_REFUSE);
    boundary(&session, 5, 8000000, FALSE);
    g_assert_true(cycle_action(&session, C_LEFT));
    boundary(&session, 6, 3000000, TRUE);
    g_assert_cmpuint(session.generation, ==, 4);
    g_assert_false(cycle_action(&session, C_LEFT));
    g_assert_false(cycle_action(&session, C_START));

    // The separate publisher fixture can seek from the first segment
    // back to zero only once. The old sequence must never be reused.
    struct cycle rewind = {0};
    g_assert_true(cycle_action(&rewind, C_START));
    boundary(&rewind, 3, 0, FALSE);
    g_assert_true(cycle_action(&rewind, C_REWIND));
    g_assert_cmpint(cycle_packet(&rewind, FALSE, &stale), ==, P_REFUSE);
    wrong.pts = 3000000;
    g_assert_cmpint(cycle_packet(&rewind, FALSE, &wrong), ==, P_REFUSE);
    boundary(&rewind, 4, 0, TRUE);
    g_assert_cmpuint(rewind.generation, ==, 2);
    g_assert_false(cycle_action(&rewind, C_REWIND));
}

int main(void) {
    publisher_keys();
    generations();
    struct test_stamp stamp = {0};
    struct test_track track = {0};
    // An intentionally unaligned packet. All offsets are wire offsets.
    guint8 storage[STAMP_SIZE + 1] = {0}, *header = storage + 1;
    memcpy(header, "LPC1", 4);
    put_word(header + 4, 42);
    put_word(header + 12, 4096);
    put_time(header + 16, 21333);
    put_time(header + 32, 21333);
#define ACCEPT(pcm) test_stamp_read(header, pcm, &track, &stamp)
    g_assert_false(ACCEPT(TRUE)); // first packet needs a discontinuity
    put_word(header + 8, T_DISCONT);
    g_assert_false(ACCEPT(FALSE));
    g_assert_true(ACCEPT(TRUE));
    test_track_add(&track, &stamp, TRUE);
    g_assert_cmpuint(track.start, ==, 0);
    g_assert_cmpuint(track.end, ==, 21333);
    put_word(header + 8, T_GAP);
    put_time(header + 24, 21333);
    g_assert_true(ACCEPT(TRUE));
    test_track_add(&track, &stamp, TRUE);
    g_assert_cmpuint(track.gaps, ==, 1);
    g_assert_cmpuint(track.bytes, ==, 8192);
    put_time(header + 24, 0);
    g_assert_false(ACCEPT(TRUE)); // timestamp regressed in the same segment
    put_word(header + 4, 43);
    g_assert_false(ACCEPT(TRUE));
    put_word(header + 8, T_DISCONT);
    put_time(header + 24, G_MAXUINT64);
    g_assert_false(ACCEPT(TRUE));
    put_time(header + 24, 0);
    put_time(header + 16, G_MAXUINT64);
    g_assert_false(ACCEPT(TRUE));
    put_time(header + 16, 250000);
    put_time(header + 32, G_MAXUINT64);
    g_assert_false(ACCEPT(TRUE));
    put_time(header + 32, 250000);
    put_word(header + 12, PCM_MAX);
    g_assert_true(ACCEPT(TRUE));
    test_track_add(&track, &stamp, TRUE);
    g_assert_cmpuint(track.sequence, ==, 43);
    g_assert_cmpuint(track.bytes, ==, PCM_MAX);
    for (unsigned i = 0; i < 4; i++) {
        put_word(header + 12, (guint32[]){0, 1, 4096, PCM_MAX + 4}[i]);
        g_assert_false(ACCEPT(TRUE));
    }
    put_word(header + 8, T_END);
    g_assert_false(ACCEPT(TRUE));
    memset(header + 12, 0, STAMP_SIZE - 12);
    g_assert_true(ACCEPT(TRUE));
    put_word(header + 8, T_END | T_GAP);
    g_assert_false(ACCEPT(TRUE));
    put_word(header + 8, T_END);
    put_word(header + 4, 42);
    g_assert_false(ACCEPT(TRUE));
    test_track_report(&track, TRUE, TRUE);
    g_assert_false(ACCEPT(TRUE));

    memcpy(header, "LWT1", 4);
    put_word(header + 8, T_DISCONT);
    put_word(header + 12, 10 + WIDTH * HEIGHT * 3 / 2);
    g_assert_false(ACCEPT(TRUE));
    g_assert_true(ACCEPT(FALSE));
    put_word(header + 12, 11 + WIDTH * HEIGHT * 3 / 2);
    g_assert_false(ACCEPT(FALSE));
    put_word(header + 12, 15);
    g_assert_false(ACCEPT(FALSE));
    put_word(header + 12, 16);
    g_assert_true(ACCEPT(FALSE));
    put_word(header + 8, 8);
    g_assert_false(ACCEPT(FALSE));
    put_word(header + 8, T_DISCONT);
    put_word(header + 4, 0);
    g_assert_false(ACCEPT(FALSE));
    return 0;
}
