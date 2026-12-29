// SPDX-License-Identifier: GPL-2.0-or-later
// Optional lab-only records. The wire never accepts a command or an address.
#pragma once
#include "../trace.h"

enum { GAP = 1, DISCONT = 2, END = 4, TIME_HEADER = 40, PCM_LIMIT = 48000 };

static void stamp(guint8 *header, enum Endpoint channel, guint32 seqnum, guint32 flags,
                  guint32 length, guint64 pts, guint64 running, guint64 duration) {
    guint32 fields[] = {GUINT32_TO_LE(seqnum), GUINT32_TO_LE(flags), GUINT32_TO_LE(length)};
    guint64 times[] = {GUINT64_TO_LE(pts / GST_USECOND), GUINT64_TO_LE(running / GST_USECOND),
                       GUINT64_TO_LE(duration / GST_USECOND)};
    memcpy(header, channel == VIDEO_FRAME ? "LWT1" : "LPC1", 4);
    memcpy(header + 4, fields, sizeof fields);
    memcpy(header + 16, times, sizeof times);
}

// FLUSH_START may race the streaming thread. Interrupt writes atomically,
// then close only on a serialized boundary. A cancelled write never shares
// its remaining bytes with a subsequent presentation.
static gboolean timed_event(Wire *wire, GstBaseSink *sink, GstEvent *event,
                            GstBaseSinkClass *parent) {
    GstEventType type = GST_EVENT_TYPE(event);
    guint32 seqnum = GST_SEQNUM_INVALID;
    if (type == GST_EVENT_FLUSH_START)
        g_atomic_int_set(&wire->cancel, TRUE);
    if (type == GST_EVENT_SEGMENT)
        seqnum = gst_event_get_seqnum(event);
#ifdef LUMO_LITEFIN_SEEK
    if (type == GST_EVENT_SEGMENT || type == GST_EVENT_FLUSH_START || type == GST_EVENT_FLUSH_STOP)
        test_mark(GST_IS_VIDEO_SINK(sink) ? "video" : "audio", type >> GST_EVENT_NUM_SHIFT);
#endif
    gboolean ok = parent->event(sink, event);
    if (type == GST_EVENT_FLUSH_STOP || type == GST_EVENT_STREAM_START) {
        close_wire(wire);
        g_atomic_int_set(&wire->cancel, FALSE);
    } else if (type == GST_EVENT_SEGMENT) {
        wire->seqnum = ok ? seqnum : GST_SEQNUM_INVALID;
        wire->first = TRUE;
    }
    return ok;
}

static void timed_end(Wire *wire, enum Endpoint channel) {
    if (wire->fd < 0 || !wire->last_sent)
        return;
    guint8 header[TIME_HEADER];
    stamp(header, channel, wire->last_sent, END, 0, 0, 0, 0);
    deliver(wire->fd, header, sizeof header, &wire->cancel);
}

static gboolean timed_send(Wire *wire, enum Endpoint channel, GstBaseSink *sink,
                           GstBuffer *buffer, GstClockTime offset, GstClockTime duration,
                           const guint8 *payload, guint32 length, gint64 deadline) {
    if (wire->detached || g_atomic_int_get(&wire->cancel))
        return FALSE;
    // The serialized segment event and GstBaseSink's current segment
    // belong to the same stream lock. Never use a buffer or EOS seqnum.
    if (!wire->seqnum || !sink->have_newsegment || sink->segment.format != GST_FORMAT_TIME ||
        !(sink->segment.rate > 0) || GST_BUFFER_PTS(buffer) >= GST_CLOCK_TIME_NONE - offset)
        return FALSE;
    GstClockTime pts = GST_BUFFER_PTS(buffer) + offset;
    GstClockTime running = gst_segment_to_running_time(&sink->segment, GST_FORMAT_TIME, pts);
    if (!GST_CLOCK_TIME_IS_VALID(running))
        return FALSE;
    guint32 flags = GST_BUFFER_FLAG_IS_SET(buffer, GST_BUFFER_FLAG_GAP) ? GAP : 0;
    if (wire->first || (!offset && GST_BUFFER_IS_DISCONT(buffer)))
        flags |= DISCONT;
    guint8 header[TIME_HEADER];
    stamp(header, channel, wire->seqnum, flags, length, pts, running, duration);
#ifdef LUMO_LITEFIN_SEEK
    if (wire->first) {
        test_mark("first", channel);
        g_printerr("lab sink %u sync %d qos %d late-ns %" G_GINT64_FORMAT "\n",
                   (guint)channel, gst_base_sink_get_sync(sink),
                   gst_base_sink_is_qos_enabled(sink), gst_base_sink_get_max_lateness(sink));
    }
#endif
    if (wire->fd < 0)
        wire->fd = connect_ui(channel);
    if (wire->fd < 0 ||
        !deliver_before(wire->fd, header, sizeof header, &wire->cancel, deadline) ||
        !deliver_before(wire->fd, payload, length, &wire->cancel, deadline)) {
        guint32 segment = wire->seqnum;
        close_wire(wire);
        wire->seqnum = segment;
        wire->detached = !g_atomic_int_get(&wire->cancel);
        return FALSE;
    }
    wire->first = FALSE;
    wire->last_sent = wire->seqnum;
    return TRUE;
}

static gboolean timed_video(Wire *wire, GstBaseSink *sink, GstBuffer *buffer,
                            guint8 *packet, guint32 size) {
    if (GST_BUFFER_FLAG_IS_SET(buffer, GST_BUFFER_FLAG_GAP)) {
        // GAP payload bytes are unspecified. Send black at the declared range.
        guint y = (size - 10) * 2 / 3;
        memset(packet + 10, packet[8] ? 0 : 16, y);
        memset(packet + 10 + y, 128, y / 2);
    }
    GstClockTime span = GST_BUFFER_DURATION_IS_VALID(buffer) ? GST_BUFFER_DURATION(buffer) : 0;
    return timed_send(wire, VIDEO_FRAME, sink, buffer, 0, span, packet, size,
                      g_get_monotonic_time() + G_USEC_PER_SEC / 4);
}

#ifdef LUMO_AUDIO_AHEAD
#define AUDIO_LEAD (250 * GST_MSECOND)

// A 250 ms head start plus at most 100 ms of PCM in one render.
// Restrict this experiment to the clocked 1x synthetic clip. Reject
// overlapping timestamps so one deadline cannot release a burst.
static gboolean check_ahead(Wire *wire, GstBaseSink *sink, GstBuffer *buffer, gsize size) {
    if (size > 4800 * 4 || !wire->seqnum || !sink->have_newsegment ||
        sink->segment.format != GST_FORMAT_TIME || sink->segment.rate != 1.0 ||
        sink->segment.applied_rate != 1.0 || !GST_BUFFER_PTS_IS_VALID(buffer) ||
        !GST_BUFFER_DURATION_IS_VALID(buffer) || !gst_base_sink_get_sync(sink))
        return FALSE;
    GstClockTime pts = GST_BUFFER_PTS(buffer);
    GstClockTime running = gst_segment_to_running_time(&sink->segment, GST_FORMAT_TIME, pts);
    GstClockTime now = gst_element_get_current_running_time(GST_ELEMENT(sink));
    GstClockTime span = gst_util_uint64_scale(size / 4, GST_SECOND, 48000);
    GstClockTime duration = GST_BUFFER_DURATION(buffer);
    // GStreamer can keep an extra pair at a clipped AAC boundary.
    // Seeking to 0.5 s retains 577 pairs for a 576-pair interval.
    // The 12 s clip ends with 513 pairs for a 512-pair interval.
    // Whole buffers differ by at most one nanosecond due to rounding.
    GstClockTime stop = sink->segment.stop;
    gboolean clipped = (!wire->next_start && !running && sink->segment.start > 0) ||
        (GST_CLOCK_TIME_IS_VALID(stop) && pts < stop && stop - pts == duration);
    GstClockTime tolerance = clipped ? GST_SECOND / 48000 + 2 : 1;
    if (!duration || !GST_CLOCK_TIME_IS_VALID(now) || running >= GST_CLOCK_TIME_NONE - span ||
        (running > now && running - now > AUDIO_LEAD) ||
        wire->next_start > running + 1 || MAX(duration, span) - MIN(duration, span) > tolerance)
        return FALSE;
    wire->next_start = running + MIN(duration, span);
    return TRUE;
}
#endif

static gboolean timed_audio(Wire *wire, GstBaseSink *sink, GstBuffer *buffer,
                            gsize size, gboolean *nonzero) {
    // Accept at most one second per input buffer. Extract at most a
    // quarter second at once. All parts share one backpressure deadline.
    if (size > 4 * PCM_LIMIT)
        return FALSE;
    g_autofree guint8 *chunk = g_try_malloc(MIN(size, PCM_LIMIT));
    if (!chunk)
        return FALSE;
    gint64 deadline = g_get_monotonic_time() + G_USEC_PER_SEC / 4;
    gboolean gap = GST_BUFFER_FLAG_IS_SET(buffer, GST_BUFFER_FLAG_GAP);
    gboolean sending = TRUE;
    for (gsize at = 0; at < size; at += PCM_LIMIT) {
        guint32 length = MIN(size - at, PCM_LIMIT);
        if (gap)
            memset(chunk, 0, length);
        else if (gst_buffer_extract(buffer, at, chunk, length) != length)
            return FALSE;
        if (!gap && !*nonzero) {
            for (guint32 i = 0; i < length; i++) {
                if (chunk[i]) {
                    *nonzero = TRUE;
                    break;
                }
            }
        }
        if (sending) {
            GstClockTime offset = gst_util_uint64_scale(at / 4, GST_SECOND, 48000);
            GstClockTime duration = gst_util_uint64_scale(length / 4, GST_SECOND, 48000);
            sending = timed_send(wire, PCM_BLOCK, sink, buffer, offset, duration, chunk,
                                 length, deadline);
        }
    }
    // Counting is independent of whether the optional reader kept up.
    return TRUE;
}
