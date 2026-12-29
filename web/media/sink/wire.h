// SPDX-License-Identifier: GPL-2.0-or-later
// One connection per track in a single, sandboxed Web process. Only
// STREAM_START replaces the track. Pausing never interrupts a record.
#pragma once
#include <errno.h>
#include <poll.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

enum { UI_UID = 26183, WEB_UID = 26184 };
enum {
    DATA = 0, SEGMENT = 1, PLAYING = 2, PAUSED = 3, FLUSH = 4, EOS = 5, STOP = 6,
    GAP = 0x100, DISCONT = 0x200, HEADER = 56, PCM_MAX = 19200
};
#define AUDIO_LEAD (250 * GST_MSECOND)

#ifdef LUMO_MEDIA_CLOCK
typedef struct MediaClock MediaClock;
#endif

typedef struct {
    // State changes and FLUSH_START can run outside the pad stream
    // lock. Never call the parent, emit a signal or lock the element here.
    GMutex mutex;
    int fd;
    gboolean pcm, playing, active, ended, failed, first, flushing;
    guint32 pipeline, group, track, segment, seq;
    GstClockTime next;
    GstBuffer *preroll;
#ifdef LUMO_MEDIA_CLOCK
    GstClock *clock;
    MediaClock *media;
    gboolean resume_video;
    GstClockTime after_resume;
#endif
} Wire;

#ifdef LUMO_MEDIA_CLOCK
#include "clock.h"
#endif

static int connect_ui(gboolean pcm) {
    static const struct sockaddr_un paths[] = {
        {.sun_family = AF_UNIX, .sun_path = "/wire/video"},
        {.sun_family = AF_UNIX, .sun_path = "/wire/pcm"},
    };
    if (getuid() != WEB_UID || geteuid() != WEB_UID)
        return -1;
    int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
    if (fd < 0)
        return -1;
    struct ucred peer = {0};
    socklen_t size = sizeof peer;
    const struct sockaddr_un *path = &paths[!!pcm];
    if (connect(fd, (const struct sockaddr *)path, sizeof *path) ||
        getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &peer, &size) ||
        size != sizeof peer || peer.uid != UI_UID) {
        close(fd);
        return -1;
    }
    return fd;
}

// All writes for a record share one deadline. A paused stream can finish
// its current record. On timeout terminate the connection rather than
// prefixing the next record with bytes from an interrupted payload.
static gboolean deliver(int fd, const guint8 *data, gsize length, gint64 until) {
    while (length) {
        gint64 left = until - g_get_monotonic_time();
        if (left <= 0)
            return FALSE;
        ssize_t n = send(fd, data, length, MSG_DONTWAIT | MSG_NOSIGNAL);
        if (n > 0) {
            data += n;
            length -= (gsize)n;
            continue;
        }
        if (n < 0 && errno == EINTR)
            continue;
        if (!n || (errno != EAGAIN && errno != EWOULDBLOCK))
            return FALSE;
        struct pollfd p = {fd, POLLOUT, 0};
        if (poll(&p, 1, (int)((left + 999) / 1000)) < 0 && errno != EINTR)
            return FALSE;
        if (p.revents & (POLLERR | POLLHUP | POLLNVAL))
            return FALSE;
    }
    return TRUE;
}

static void clear_picture(Wire *w) {
    gst_clear_buffer(&w->preroll);
#ifdef LUMO_MEDIA_CLOCK
    w->resume_video = FALSE;
    w->after_resume = 0;
#endif
}

static void disconnect_ui(Wire *w) {
#ifdef LUMO_MEDIA_CLOCK
    clock_detach(w->media);
#endif
    if (w->fd >= 0)
        close(w->fd);
    w->fd = -1;
    w->active = FALSE;
    clear_picture(w);
}

static gboolean failed(Wire *w) {
    w->failed = TRUE;
    disconnect_ui(w);
    return FALSE;
}

// Do not use an unaligned C struct as the ABI on ARM.
static gboolean record(Wire *w, guint32 op, guint64 pts, guint64 running,
                       guint64 duration, const guint8 *data, guint32 length) {
    guint8 header[HEADER];
    guint32 fields[] = {
        GUINT32_TO_LE(w->group), GUINT32_TO_LE(w->pipeline), GUINT32_TO_LE(w->track),
        GUINT32_TO_LE(w->segment), GUINT32_TO_LE(w->seq), GUINT32_TO_LE(op),
        GUINT32_TO_LE(length)
    };
    guint64 times[] = {GUINT64_TO_LE(pts / GST_USECOND), GUINT64_TO_LE(running / GST_USECOND),
                       GUINT64_TO_LE(duration / GST_USECOND)};
    G_STATIC_ASSERT(4 + sizeof fields + sizeof times == HEADER);
    memcpy(header, w->pcm ? "LPC2" : "LWT2", 4);
    memcpy(header + 4, fields, sizeof fields);
    memcpy(header + 32, times, sizeof times);
    gint64 until = g_get_monotonic_time() + G_USEC_PER_SEC / 4;
    if (w->failed || w->fd < 0 || !w->group || !w->pipeline || !w->track ||
        !w->segment || !w->seq || !deliver(w->fd, header, sizeof header, until) ||
        !deliver(w->fd, data, length, until))
        return failed(w);
#ifdef LUMO_MEDIA_CLOCK
    if (!clock_record(w, op, running, duration))
        return failed(w);
#endif
    return TRUE;
}

static gboolean notice(Wire *w, guint32 op) {
    return record(w, op, 0, 0, 0, NULL, 0);
}

// Gst segment sequence numbers may differ across tracks. Neither they
// nor a decoder's group alone identify a player or distinguish a replay.
G_LOCK_DEFINE_STATIC(identity);
static guint32 serial;

static guint32 fresh(void) {
    G_LOCK(identity);
    guint32 value = serial == G_MAXUINT32 ? 0 : ++serial;
    G_UNLOCK(identity);
    return value;
}

static guint32 owner_id(GstBaseSink *sink) {
    GQuark key = g_quark_from_static_string("lumo-private-pipeline");
    GstObject *object = gst_object_get_parent(GST_OBJECT(sink));
    while (object && !GST_IS_PIPELINE(object)) {
        GstObject *parent = gst_object_get_parent(object);
        gst_object_unref(object);
        object = parent;
    }
    if (!object)
        return 0;
    // Concurrent first segments through autoaudiosink/autovideosink must
    // use the same value. No stream names or process pointers go on wire.
    G_LOCK(identity);
    guint32 id = GPOINTER_TO_UINT(g_object_get_qdata(G_OBJECT(object), key));
    if (!id && serial != G_MAXUINT32) {
        id = ++serial;
        g_object_set_qdata(G_OBJECT(object), key, GUINT_TO_POINTER(id));
    }
    G_UNLOCK(identity);
    gst_object_unref(object);
    return id;
}

static gboolean stop_track(Wire *w) {
    if (w->fd >= 0 && !w->ended && !notice(w, STOP))
        return FALSE;
    disconnect_ui(w);
    w->group = w->pipeline = w->track = w->segment = w->seq = 0;
    w->ended = FALSE;
    return !w->failed;
}

static gboolean flush_track(Wire *w) {
    if ((w->active || w->ended) && !notice(w, FLUSH))
        return FALSE;
    w->active = w->ended = FALSE;
    clear_picture(w);
    return !w->failed;
}

static gboolean new_segment(Wire *w, guint32 seq, const GstSegment *s) {
    if (w->failed || !w->track || !seq || s->format != GST_FORMAT_TIME ||
        s->rate != 1.0 || s->applied_rate != 1.0 || !GST_CLOCK_TIME_IS_VALID(s->start) ||
        !GST_CLOCK_TIME_IS_VALID(s->base) || !flush_track(w))
        return failed(w);
    w->segment = fresh();
    w->seq = seq;
    w->next = 0;
    w->first = TRUE;
    if (w->fd < 0)
        w->fd = connect_ui(w->pcm);
    w->active = record(w, SEGMENT, s->start, s->base, 0, NULL, 0) &&
                notice(w, w->playing ? PLAYING : PAUSED);
    return w->active;
}
