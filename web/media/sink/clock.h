// SPDX-License-Identifier: GPL-2.0-or-later
// Private clock experiment. The clock can outlive its sink. Its callback
// never refers to the element or takes the streaming mutex.
#pragma once
#include <gst/audio/gstaudioclock.h>
#include <sys/uio.h>

#ifndef LUMO_VIDEO_LEAD_MS
#define LUMO_VIDEO_LEAD_MS 0
#endif
#if LUMO_VIDEO_LEAD_MS < 0 || LUMO_VIDEO_LEAD_MS > 40
#error "Video lead must be between 0 and 40 ms"
#endif

enum { CLOCK_RECORD = 32, CLOCK_FRAME_US = 50000, CLOCK_TAIL_US = 350000 };

struct MediaClock {
    GMutex mutex;
    int fd; // Borrowed under this mutex, detached before close.
    gboolean playing, broken, after_seek, paused;
    guint32 pipeline, track, segment, play;
    guint8 packet[CLOCK_RECORD];
    guint used;
    // Unsigned microseconds on a monotonic private device timeline.
    guint64 value, origin, base, end, proven;
    gint64 partial, tail, held;
};

static void clock_release(gpointer data) {
    MediaClock *c = data;
    g_mutex_clear(&c->mutex);
    g_free(c);
}

static void clock_detach(MediaClock *c) {
    if (!c)
        return;
    g_mutex_lock(&c->mutex);
    int fd = c->fd;
    c->fd = -1;
    c->playing = FALSE;
    c->used = 0;
    c->partial = c->tail = c->held = 0;
    g_mutex_unlock(&c->mutex);
    // Unread feedback makes an otherwise clean Unix stream close look
    // like ECONNRESET after STOP or EOS. Prevent further writes, then
    // discard already queued replies without waiting for another byte.
    if (fd >= 0) {
        shutdown(fd, SHUT_RD);
        guint8 queued[1024];
        for (guint i = 0; i < 16; ++i)
            if (recv(fd, queued, sizeof queued, MSG_DONTWAIT) <= 0)
                break;
    }
}

static gboolean clock_sample(MediaClock *c, gint64 now) {
    guint32 words[5];
    guint64 position;
    memcpy(words, c->packet + 4, sizeof words);
    memcpy(&position, c->packet + 24, sizeof position);
    guint32 pipeline = GUINT32_FROM_LE(words[0]), track = GUINT32_FROM_LE(words[1]);
    guint32 segment = GUINT32_FROM_LE(words[2]), play = GUINT32_FROM_LE(words[3]);
    guint32 state = GUINT32_FROM_LE(words[4]);
    position = GUINT64_FROM_LE(position);
    if (memcmp(c->packet, "LCK1", 4) || !pipeline || !track || !segment || !play ||
        state < 1 || state > 3)
        return FALSE;
    // Rewind can leave a partial old reply in the same stream. Complete
    // the record, then ignore an earlier track, segment or play.
    if (track < c->track || (track == c->track &&
        (segment < c->segment || (segment == c->segment && play < c->play))))
        return TRUE;
    if (pipeline != c->pipeline || track != c->track || segment != c->segment ||
        play != c->play || position > c->end + 22)
        return FALSE;
    // A retry of the terminal observation is not a new clock anchor.
    // In particular it cannot restart or prolong the bounded tail.
    if (c->tail)
        return TRUE;
    position = MIN(position, c->end);
    if (state == 3 && c->end)
        c->tail = now;
    if (state != 1)
        c->proven = MAX(c->proven, position);
    return TRUE;
}

// Read only bytes that are ready now. Bound the work even if replies
// arrive faster than GStreamer polls. No worker thread, pipeline calls,
// waits for a full record or reads of the clock from inside itself.
static gboolean clock_poll(MediaClock *c, gint64 now) {
    for (guint i = 0; i < 8; ++i) {
        struct iovec iov = {c->packet + c->used, CLOCK_RECORD - c->used};
        struct msghdr msg = {.msg_iov = &iov, .msg_iovlen = 1};
        ssize_t n = recvmsg(c->fd, &msg, MSG_DONTWAIT);
        if (n < 0 && errno == EINTR)
            continue;
        if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK))
            return !c->partial || now - c->partial <= G_USEC_PER_SEC / 2;
        if (n <= 0 || (msg.msg_flags & (MSG_TRUNC | MSG_CTRUNC)))
            return FALSE;
        if (!c->used)
            c->partial = now;
        c->used += (guint)n;
        if (c->used != CLOCK_RECORD)
            continue;
        c->used = 0;
        c->partial = 0;
        if (!clock_sample(c, now))
            return FALSE;
    }
    return TRUE;
}

static GstClockTime clock_read(GstClock *clock, gpointer data) {
    (void)clock;
    MediaClock *c = data;
    g_mutex_lock(&c->mutex);
    if (c->playing && c->fd >= 0 && !c->broken) {
        gint64 now = g_get_monotonic_time();
        if (!clock_poll(c, now)) {
            c->broken = TRUE;
            shutdown(c->fd, SHUT_WR);
        } else {
            guint64 position = c->proven;
            if (c->tail) {
                guint64 elapsed = (guint64)(now - c->tail);
                position = MIN(c->end + CLOCK_FRAME_US,
                               position + MIN(elapsed, CLOCK_TAIL_US));
            }
            c->value = MAX(c->value, c->origin + position);
        }
    }
    GstClockTime value = c->value * GST_USECOND;
    g_mutex_unlock(&c->mutex);
    return value;
}

// Audio EOS can arrive while the last pictures are still clocked. The
// track is ended, so no more PAUSED or PLAYING records go on that wire.
static void clock_after_eos(MediaClock *c, gboolean playing) {
    if (!c)
        return;
    g_mutex_lock(&c->mutex);
    if (playing != c->playing) {
        gint64 now = g_get_monotonic_time();
        if (!playing)
            c->held = now;
        else if (c->tail && c->held)
            c->tail += now - c->held;
        c->playing = playing;
    }
    g_mutex_unlock(&c->mutex);
}

static gboolean clock_record(Wire *w, guint32 op, guint64 running, guint64 duration) {
    MediaClock *c = w->media;
    if (!c)
        return TRUE;
    g_mutex_lock(&c->mutex);
    if (op == SEGMENT) {
        c->fd = w->fd;
        c->pipeline = w->pipeline;
        // A new player can seek to a saved time before first PLAYING.
        // Base already has that preroll. Advancing now would replace it
        // with later pictures while the sound route is still closed.
        c->after_seek = c->track == w->track && c->segment != 0 && (c->play || c->after_seek);
        c->track = w->track;
        c->segment = w->segment;
        c->origin = c->value;
        c->base = running / GST_USECOND;
        c->proven = c->end = 0;
        c->play = 0;
        c->playing = c->paused = FALSE;
        c->tail = c->held = 0;
        if (c->origin > G_MAXUINT64 / GST_USECOND - CLOCK_FRAME_US)
            c->broken = TRUE;
    } else if (op == PLAYING) {
        if (++c->play == 0)
            c->broken = TRUE;
        // Base needs a distinct picture after resume or a paused seek
        // before it grants sound. Never stack unconfirmed advances.
        if (c->paused && (c->play > 1 || c->after_seek))
            c->value = MAX(c->value, c->origin + c->proven + CLOCK_FRAME_US);
        c->playing = TRUE;
        c->paused = FALSE;
    } else if (op == PAUSED || op == FLUSH || op == STOP) {
        c->playing = FALSE;
        c->paused = op == PAUSED;
        c->tail = 0;
    } else if (op != EOS) {
        guint64 end = running / GST_USECOND + duration / GST_USECOND;
        if (end >= c->base)
            c->end = MAX(c->end, end - c->base);
        if (c->end + CLOCK_FRAME_US > (G_MAXUINT64 / GST_USECOND) - c->origin)
            c->broken = TRUE;
    }
    gboolean ok = !c->broken;
    g_mutex_unlock(&c->mutex);
    return ok;
}

static void clock_init(Wire *w) {
    MediaClock *c = g_new0(MediaClock, 1);
    g_mutex_init(&c->mutex);
    c->fd = -1;
    c->value = (guint64)g_get_monotonic_time();
    w->media = c;
    w->clock = gst_audio_clock_new("lumo-media-clock", clock_read, c, clock_release);
}
