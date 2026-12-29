// SPDX-License-Identifier: GPL-2.0-or-later
// Single-visit, default GLib context. No WebKit or device dependencies.
// Only the optional clock bridge can answer, on the current PCM socket.
#pragma once
#include <errno.h>
#include <glib-unix.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/uio.h>
#include <sys/un.h>
#include <unistd.h>

static gboolean media_forward(const guint8 header[56], const guint8 *data, gsize size);
static void media_broken(void);

enum { MR_UI = 26183, MR_WEB = 26184 };
enum {
    MR_SEGMENT = 1, MR_PLAYING, MR_PAUSED, MR_FLUSH, MR_EOS, MR_STOP,
    MR_GAP = 0x100, MR_DISCONT = 0x200,
    MR_HEADER = 56, MR_VIDEO = 10 + 1920 * 1080 * 3 / 2, MR_PCM = 19200
};
enum mr_state { MR_EMPTY, MR_WAIT, MR_RUN, MR_HOLD, MR_FLUSHED, MR_ENDED, MR_STOPPED };

struct mr_reader {
    int listener, fd;
    guint accepts, input, timer;
    gboolean pcm, bound, first, clipped;
    enum mr_state state;
    guint32 group, pipeline, track, segment, seq;
    guint64 pts, running, end;
    gint64 deadline;
    guint8 header[MR_HEADER], *data;
    guint32 used, bytes, flags;
};

// Lazy zero pages. Never allocate or size an array from a wire field.
static guint8 mr_picture[MR_VIDEO], mr_sound[MR_PCM];
static struct mr_reader mr_tracks[2] = {
    {.listener = -1, .fd = -1, .data = mr_picture},
    {.listener = -1, .fd = -1, .pcm = TRUE, .data = mr_sound},
};
static const char *const mr_paths[] = {"/wire/video", "/wire/pcm"};
static pid_t mr_pid = -1;
static gboolean mr_started, mr_failed, mr_forwarding;

static void mr_remove(guint *source) {
    if (*source)
        g_source_remove(*source);
    *source = 0;
}

static void mr_close(struct mr_reader *r) {
    mr_remove(&r->input);
    mr_remove(&r->timer);
    if (r->fd >= 0)
        close(r->fd);
    r->fd = -1;
    r->state = MR_EMPTY;
    r->deadline = r->used = r->bytes = 0;
    // Retain the last issued track and segment to reject stale replacements.
}

static void mr_shutdown(void) {
    for (guint i = 0; i < G_N_ELEMENTS(mr_tracks); ++i) {
        struct mr_reader *r = &mr_tracks[i];
        mr_close(r);
        mr_remove(&r->accepts);
        if (r->listener >= 0)
            close(r->listener);
        r->listener = -1;
        if (r->bound)
            unlink(mr_paths[i]);
        r->bound = FALSE;
    }
}

static gboolean mr_fail(void) {
    if (!mr_failed) {
        mr_failed = TRUE;
        mr_shutdown();
        media_broken();
    }
    return G_SOURCE_REMOVE;
}

static guint32 mr_u32(const guint8 *p) {
    guint32 value;
    memcpy(&value, p, sizeof value);
    return GUINT32_FROM_LE(value);
}

static guint64 mr_u64(const guint8 *p) {
    guint64 value;
    memcpy(&value, p, sizeof value);
    return GUINT64_FROM_LE(value);
}

static gboolean mr_header(struct mr_reader *r) {
    const guint8 *h = r->header;
    guint32 group = mr_u32(h + 4), pipeline = mr_u32(h + 8), track = mr_u32(h + 12);
    guint32 segment = mr_u32(h + 16), seq = mr_u32(h + 20);
    guint32 op = mr_u32(h + 24), bytes = mr_u32(h + 28);
    guint64 pts = mr_u64(h + 32), running = mr_u64(h + 40), duration = mr_u64(h + 48);
    // Times are derived from unsigned nanoseconds. Reject impossible
    // clocks without putting a fixed limit on playback length.
    const guint64 limit = G_MAXUINT64 / 1000;
    if (memcmp(h, r->pcm ? "LPC2" : "LWT2", 4) ||
        !group || !pipeline || !track || !segment || !seq ||
        duration > limit || pts > limit - duration || running > limit - duration)
        return FALSE;
    if (r->state != MR_EMPTY && (group != r->group || pipeline != r->pipeline || track != r->track))
        return FALSE;
    if (op == MR_SEGMENT) {
        // The sink assigns non-wrapping process-local serials. Compare
        // each stream to its own history. The Gst seqnum may repeat.
        struct mr_reader *other = &mr_tracks[!r->pcm];
        if (bytes || duration || (r->state != MR_EMPTY && r->state != MR_FLUSHED) ||
            (r->state == MR_EMPTY && track <= r->track) || segment <= r->segment)
            return FALSE;
        if (other->state != MR_EMPTY && other->state != MR_ENDED && other->state != MR_STOPPED &&
            (group != other->group || pipeline != other->pipeline ||
             track == other->track || segment == other->segment))
            return FALSE;
        r->group = group;
        r->pipeline = pipeline;
        r->track = track;
        r->segment = segment;
        r->seq = seq;
        r->pts = pts;
        r->running = r->end = running;
        r->first = TRUE;
        r->state = MR_WAIT;
        return TRUE;
    }
    if (r->state == MR_EMPTY || segment != r->segment || seq != r->seq)
        return FALSE;
    if (!bytes) {
        if (pts || running || duration)
            return FALSE;
        gboolean active = r->state == MR_RUN || r->state == MR_HOLD;
        if (op == MR_PLAYING && (r->state == MR_WAIT || r->state == MR_HOLD))
            r->state = MR_RUN;
        else if (op == MR_PAUSED && (r->state == MR_WAIT || r->state == MR_RUN))
            r->state = MR_HOLD;
        else if (op == MR_FLUSH && (active || r->state == MR_ENDED))
            r->state = MR_FLUSHED;
        else if (op == MR_EOS && active)
            r->state = MR_ENDED;
        else if (op == MR_STOP && (active || r->state == MR_FLUSHED))
            r->state = MR_STOPPED;
        else
            return FALSE;
        return TRUE;
    }

    if ((op & ~(MR_DISCONT | MR_GAP)) || (r->first && !(op & MR_DISCONT)) ||
        (r->state != MR_RUN && !(r->state == MR_HOLD && !r->pcm && r->first)) ||
        pts < r->pts || running < r->running)
        return FALSE;
    // At 1x, PTS and running time advance together. Only the rounding
    // from nanoseconds to whole microseconds can differ between them.
    if (!r->first) {
        guint64 a = pts - r->pts, b = running - r->running;
        if (MAX(a, b) - MIN(a, b) > 1)
            return FALSE;
    }
    if (r->pcm) {
        // One retained sample pair at a clipped AAC boundary plus rounding.
        if (bytes > MR_PCM || bytes % 4 || duration != (guint64)(bytes / 4) * 1000000 / 48000 ||
            (!r->first && (running <= r->running || running + (r->clipped ? 22 : 1) < r->end)))
            return FALSE;
        r->clipped = r->first && pts && pts == r->pts;
    } else if (bytes < 16 || bytes > MR_VIDEO || (bytes - 10) % 6) {
        return FALSE;
    }
    r->flags = op;
    r->bytes = bytes;
    r->pts = pts;
    r->running = running;
    r->end = running + duration;
    r->first = FALSE;
    return TRUE;
}

static gboolean mr_payload(const struct mr_reader *r) {
    const guint8 *p = r->data;
    if (r->pcm) {
        if (r->flags & MR_GAP)
            for (guint i = 0; i < r->bytes; ++i)
                if (p[i])
                    return FALSE;
        return TRUE;
    }
    guint w = p[4] | (p[5] << 8), h = p[6] | (p[7] << 8);
    if (memcmp(p, "LWV1", 4) || !w || !h || w > 1920 || h > 1080 || ((w | h) & 1) ||
        p[8] > 1 || p[9] > 1 || r->bytes != 10 + w * h * 3 / 2)
        return FALSE;
    if (r->flags & MR_GAP)
        for (guint i = 10; i < r->bytes; ++i)
            if (p[i] != (i < 10 + w * h ? (p[8] ? 0 : 16) : 128))
                return FALSE;
    return TRUE;
}

static gboolean mr_expired(gpointer data) {
    struct mr_reader *r = data;
    r->timer = 0;
    return mr_fail();
}

static gboolean mr_wait(struct mr_reader *r) {
    if (r->deadline && !r->timer) {
        gint64 left = r->deadline - g_get_monotonic_time();
        if (left <= 0)
            return mr_fail();
        r->timer = g_timeout_add((guint)((left + 999) / 1000), mr_expired, r);
        if (!r->timer)
            return mr_fail();
    }
    return G_SOURCE_CONTINUE;
}

// HUP can accompany the last complete records. Drain through zero, even
// across several dispatches. Bound work so a busy sender cannot starve
// the viewer. A deadline starts with the first byte and never resets on
// a short read. An idle visit or a paused stream needs no timer.
static gboolean mr_receive(int fd, GIOCondition cond, gpointer data) {
    struct mr_reader *r = data;
    if (fd != r->fd || mr_forwarding || (cond & (G_IO_ERR | G_IO_NVAL)))
        return mr_fail();
    for (guint i = 0; i < 32; ++i) {
        if (r->deadline && g_get_monotonic_time() >= r->deadline)
            return mr_fail();
        guint8 *target = r->bytes ? r->data : r->header;
        guint32 need = r->bytes ? r->bytes : MR_HEADER;
        struct iovec iov = {target + r->used, need - r->used};
        struct msghdr msg = {.msg_iov = &iov, .msg_iovlen = 1};
        ssize_t n = recvmsg(fd, &msg, MSG_DONTWAIT);
        if (n < 0 && errno == EINTR)
            continue;
        if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK))
            return cond & G_IO_HUP ? mr_fail() : mr_wait(r);
        if (n < 0 || (msg.msg_flags & (MSG_TRUNC | MSG_CTRUNC)))
            return mr_fail();
        if (!n) {
            if (r->deadline || (r->state != MR_STOPPED && r->state != MR_ENDED))
                return mr_fail();
            mr_close(r);
            return G_SOURCE_REMOVE;
        }
        if (!r->deadline)
            r->deadline = g_get_monotonic_time() + G_USEC_PER_SEC / 2;
        r->used += (guint32)n;
        if (r->used < need)
            continue;
        r->used = 0;
        if (!r->bytes) {
            if (!mr_header(r))
                return mr_fail();
            if (r->bytes)
                continue;
        } else if (!mr_payload(r)) {
            return mr_fail();
        }
        if (g_get_monotonic_time() >= r->deadline)
            return mr_fail();
        mr_remove(&r->timer);
        r->deadline = 0;
        mr_forwarding = TRUE;
        gboolean ok = media_forward(r->header, r->bytes ? r->data : NULL, r->bytes);
        mr_forwarding = FALSE;
        if (!ok || mr_failed)
            return mr_fail();
        r->bytes = 0;
    }
    return mr_wait(r);
}

static gboolean mr_peer(int fd) {
    struct ucred cred = {0};
    socklen_t size = sizeof cred;
    if (getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &cred, &size) ||
        size != sizeof cred || cred.uid != MR_WEB || cred.pid < 0)
        return FALSE;
#if !defined(LUMO_ONE_WEB_NAMESPACE) || !LUMO_ONE_WEB_NAMESPACE
    // Sibling PID namespaces report zero. Only the isolated harness can
    // assert that exactly one Web sandbox has this visit's read-only mount.
    if (!cred.pid)
        return FALSE;
#endif
    if (mr_pid == -1)
        mr_pid = cred.pid;
    return cred.pid == mr_pid;
}

static gboolean mr_accept(int listener, GIOCondition cond, gpointer data) {
    struct mr_reader *r = data;
    if (listener != r->listener || mr_forwarding || cond & (G_IO_ERR | G_IO_HUP | G_IO_NVAL))
        return mr_fail();
    int fd = accept4(listener, NULL, NULL, SOCK_NONBLOCK | SOCK_CLOEXEC);
    if (fd < 0) {
        if (errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR)
            return G_SOURCE_CONTINUE;
        return mr_fail();
    }
    // A queued replacement can wake the listener before the final old
    // STOP and EOF wake its reader. Never transfer ownership of a live fd.
    if (!mr_peer(fd) || (r->fd >= 0 && mr_receive(r->fd, G_IO_IN, r)) || mr_failed) {
        close(fd);
        return mr_fail();
    }
    r->fd = fd;
    r->input = g_unix_fd_add(fd, G_IO_IN | G_IO_HUP | G_IO_ERR, mr_receive, r);
    return r->input ? G_SOURCE_CONTINUE : mr_fail();
}

static gboolean media_listen(void) {
    if (mr_started || getuid() != MR_UI || geteuid() != MR_UI)
        return FALSE;
    mr_started = TRUE;
    for (guint i = 0; i < G_N_ELEMENTS(mr_tracks); ++i) {
        struct mr_reader *r = &mr_tracks[i];
        struct sockaddr_un addr = {.sun_family = AF_UNIX};
        g_strlcpy(addr.sun_path, mr_paths[i], sizeof addr.sun_path);
        r->listener = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
        if (r->listener < 0 || bind(r->listener, (struct sockaddr *)&addr, sizeof addr))
            goto fail;
        r->bound = TRUE;
        if (chmod(mr_paths[i], 0666) || listen(r->listener, 1))
            goto fail;
        r->accepts = g_unix_fd_add(r->listener, G_IO_IN | G_IO_HUP | G_IO_ERR, mr_accept, r);
        if (!r->accepts)
            goto fail;
    }
    return TRUE;

fail:
    mr_shutdown();
    return FALSE;
}
