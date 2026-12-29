// SPDX-License-Identifier: GPL-2.0-or-later
// Private lab viewer only. Every duration and timestamp below is in
// microseconds. A track's sequence number is local to that track.
#pragma once
#include <glib.h>
#include <string.h>

enum { STAMP_SIZE = 40, PCM_MAX = 48000, T_GAP = 1, T_DISCONT = 2, T_END = 4 };

struct test_stamp {
    guint32 sequence, flags, bytes;
    guint64 pts, running, duration;
};

struct test_track {
    guint32 sequence, count, gaps;
    guint64 start, end, bytes, last;
    gint64 arrival, last_arrival;
};

static gboolean test_stamp_read(const guint8 *p, gboolean pcm, const struct test_track *track,
                                struct test_stamp *out) {
    guint32 words[3];
    guint64 times[3];
    if (memcmp(p, pcm ? "LPC1" : "LWT1", 4))
        return FALSE;
    memcpy(words, p + 4, sizeof words);
    memcpy(times, p + 16, sizeof times);
    struct test_stamp s = {
        GUINT32_FROM_LE(words[0]), GUINT32_FROM_LE(words[1]), GUINT32_FROM_LE(words[2]),
        GUINT64_FROM_LE(times[0]), GUINT64_FROM_LE(times[1]), GUINT64_FROM_LE(times[2]),
    };
    if (!s.sequence)
        return FALSE;
    if (s.flags == T_END) {
        if (s.sequence != track->sequence || s.bytes || s.pts || s.running || s.duration)
            return FALSE;
    } else {
        // The fixtures are 3 or 12 seconds long. Allow seeks and repeats
        // while ruling out invalid clocks or arithmetic near overflow.
        if ((s.flags & ~(T_GAP | T_DISCONT)) ||
            (!(s.flags & T_DISCONT) &&
             (track->sequence != s.sequence || s.running < track->last)) ||
            s.running > 60 * G_USEC_PER_SEC || s.pts > 60 * G_USEC_PER_SEC ||
            s.duration > G_USEC_PER_SEC)
            return FALSE;
        if (pcm) {
            if (!s.bytes || s.bytes % 4 || s.bytes > PCM_MAX ||
                s.duration != (guint64)(s.bytes / 4) * G_USEC_PER_SEC / 48000)
                return FALSE;
        } else if (s.bytes < 16 || s.bytes > 10 + WIDTH * HEIGHT * 3 / 2)
            return FALSE;
    }
    *out = s;
    return TRUE;
}

static void test_track_report(struct test_track *track, gboolean pcm, gboolean eos) {
    if (track->count)
        g_printerr("lab track %u %u %u %u %" G_GUINT64_FORMAT " %" G_GUINT64_FORMAT
                   " %" G_GUINT64_FORMAT " %" G_GINT64_FORMAT " %u\n",
                   pcm, track->sequence, eos, track->count, track->bytes,
                   track->start, track->end, track->last_arrival - track->arrival, track->gaps);
    *track = (struct test_track){0};
}

static void test_track_add(struct test_track *track, const struct test_stamp *s, gboolean pcm) {
    gint64 now = g_get_monotonic_time();
    if (s->flags & T_DISCONT) {
        test_track_report(track, pcm, FALSE);
        track->sequence = s->sequence;
        track->start = s->running;
        track->arrival = now;
        g_printerr("lab start %u %u %" G_GUINT64_FORMAT " %" G_GUINT64_FORMAT " %"
                   G_GINT64_FORMAT "\n", pcm, s->sequence, s->pts, s->running, now);
    }
    track->count++;
    if (s->flags & T_GAP)
        track->gaps++;
    track->bytes += s->bytes;
    track->last = s->running;
    track->end = s->running + s->duration;
    track->last_arrival = now;
}
