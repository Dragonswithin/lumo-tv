// SPDX-License-Identifier: GPL-2.0-or-later
// Deterministic reverse-stream tests. Replace only the time used by
// this translation unit. The separate playbin test uses the real clock.
#define _GNU_SOURCE
#include <gst/gst.h>
static gint64 ticks = 1000000;
static gint64 test_time(void) { return ticks; }
#define g_get_monotonic_time test_time
#include "lumomedia.c"
#undef g_get_monotonic_time

static void begin(Wire *w, int *peer) {
    int pair[2];
    g_assert(socketpair(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK | SOCK_CLOEXEC, 0, pair) == 0);
    *peer = pair[1];
    *w = (Wire){.fd = pair[0], .pcm = TRUE, .pipeline = 5, .track = 6, .segment = 7};
    clock_init(w);
    g_assert(clock_record(w, SEGMENT, 0, 0));
    g_assert(clock_record(w, PAUSED, 0, 0));
    g_assert(clock_record(w, PLAYING, 0, 0));
    for (guint i = 0; i < 10; ++i)
        g_assert(clock_record(w, DATA, 100 * i * GST_MSECOND, 100 * GST_MSECOND));
}

static void destroyed(gpointer data, GObject *object) {
    (void)object;
    *(gboolean *)data = TRUE;
}

static void finish(Wire *w, int peer) {
    gboolean freed = FALSE;
    GstClock *extra = gst_object_ref(w->clock);
    g_object_weak_ref(G_OBJECT(extra), destroyed, &freed);
    GstClockTime final = gst_clock_get_time(extra);
    if (!w->media->broken) {
        guint8 retry[32] = {0};
        g_assert(send(peer, retry, sizeof retry, MSG_NOSIGNAL) == sizeof retry);
    }
    disconnect_ui(w);
    guint8 end;
    g_assert(recv(peer, &end, 1, MSG_DONTWAIT) == 0);
    gst_clear_object(&w->clock);
    ticks += 500000;
    g_assert(!freed && gst_clock_get_time(extra) == final);
    gst_clear_object(&extra);
    g_assert(freed);
    close(peer);
}

static void reply(int fd, guint32 segment, guint32 play, guint32 state, guint64 position) {
    guint8 packet[32] = "LCK1";
    guint32 fields[] = {GUINT32_TO_LE(5), GUINT32_TO_LE(6), GUINT32_TO_LE(segment),
                        GUINT32_TO_LE(play), GUINT32_TO_LE(state)};
    guint64 value = GUINT64_TO_LE(position);
    memcpy(packet + 4, fields, sizeof fields);
    memcpy(packet + 24, &value, sizeof value);
    g_assert(send(fd, packet, sizeof packet, MSG_NOSIGNAL) == sizeof packet);
}

static guint64 read_us(Wire *w) {
    return gst_clock_get_time(w->clock) / GST_USECOND;
}

static void transport(void) {
    Wire w;
    int peer;
    begin(&w, &peer);
    guint64 origin = read_us(&w);
    ticks += 235000;
    reply(peer, 7, 1, 1, 250000);
    g_assert(read_us(&w) == origin);
    reply(peer, 7, 1, 2, 30000);
    g_assert(read_us(&w) == origin + 30000);
    ticks += 1000000;
    g_assert(read_us(&w) == origin + 30000);
    // Repeated rapid pauses cannot stack the one-frame resume allowance.
    for (guint play = 1; play <= 2; ++play) {
        g_assert(clock_record(&w, PAUSED, 0, 0));
        reply(peer, 7, play, 2, 900000);
        g_assert(clock_record(&w, PLAYING, 0, 0));
        g_assert(read_us(&w) == origin + 80000);
    }
    reply(peer, 7, 3, 2, 60000);
    g_assert(read_us(&w) == origin + 80000);
    reply(peer, 7, 3, 2, 100000);
    g_assert(read_us(&w) == origin + 100000);
    g_assert(clock_record(&w, FLUSH, 0, 0));
    reply(peer, 7, 3, 2, 950000);
    w.segment++;
    origin += 100000;
    g_assert(clock_record(&w, SEGMENT, 0, 0));
    g_assert(clock_record(&w, PAUSED, 0, 0));
    g_assert(read_us(&w) == origin);
    g_assert(clock_record(&w, PLAYING, 0, 0));
    g_assert(read_us(&w) == origin + 50000);
    for (guint i = 0; i < 10; ++i)
        g_assert(clock_record(&w, DATA, 100 * i * GST_MSECOND, 100 * GST_MSECOND));
    g_assert(clock_record(&w, EOS, 0, 0));
    reply(peer, 8, 1, 3, 250000);
    g_assert(read_us(&w) == origin + 250000);
    ticks += 100000;
    reply(peer, 8, 1, 3, 250000);
    g_assert(read_us(&w) == origin + 350000);
    clock_after_eos(w.media, FALSE);
    ticks += 1000000;
    g_assert(read_us(&w) == origin + 350000);
    clock_after_eos(w.media, TRUE);
    ticks += 250000;
    reply(peer, 8, 1, 3, 900000);
    g_assert(read_us(&w) == origin + 600000);
    ticks += 1000000;
    g_assert(read_us(&w) == origin + 600000);
    finish(&w, peer);
}

static void preroll_seek(void) {
    Wire w;
    int peer;
    begin(&w, &peer);
    guint64 origin = read_us(&w);
    g_assert(clock_record(&w, STOP, 0, 0));
    // A replacement player may seek to the saved position while it
    // is still preparing its first picture. It has never run.
    w.track = 8;
    for (w.segment = 9;; ++w.segment) {
        g_assert(clock_record(&w, SEGMENT, 0, 0));
        g_assert(clock_record(&w, PAUSED, 0, 0));
        if (w.segment == 11)
            break;
        g_assert(clock_record(&w, FLUSH, 0, 0));
    }
    g_assert(clock_record(&w, PLAYING, 0, 0));
    g_assert(read_us(&w) == origin);
    // After actual playback even repeated flushing seeks get exactly
    // one bounded advance for the fresh presentation needed on resume.
    for (guint i = 0; i < 2; ++i) {
        g_assert(clock_record(&w, FLUSH, 0, 0));
        w.segment++;
        g_assert(clock_record(&w, SEGMENT, 0, 0));
        g_assert(clock_record(&w, PAUSED, 0, 0));
    }
    g_assert(clock_record(&w, PLAYING, 0, 0));
    g_assert(read_us(&w) == origin + 50000);
    finish(&w, peer);
}

static void boundary(void) {
    const GstClockTime seek = 183 * GST_SECOND, last = 12010666666;
    GstBaseSink *sink = GST_BASE_SINK(g_object_new(lumo_pcm_get_type(), NULL));
    Wire *w = wire_for(sink);
    gst_segment_init(&sink->segment, GST_FORMAT_TIME);
    sink->segment.start = seek;
    sink->segment.base = 23 * GST_MSECOND;
    sink->have_newsegment = TRUE;
    w->next = last + sink->segment.base;
    w->active = w->playing = TRUE;
    w->first = FALSE;
    GstEvent *gap = gst_event_new_gap(seek + last, GST_CLOCK_TIME_NONE);
    g_assert(at_pcm_boundary(sink, gap));
    g_assert(wait_event(sink, gap) == GST_FLOW_OK);
    g_assert(!w->ended && w->active && w->next == last + sink->segment.base);
    w->flushing = TRUE;
    g_assert(!at_pcm_boundary(sink, gap));
    w->flushing = FALSE;
    w->first = TRUE;
    g_assert(!at_pcm_boundary(sink, gap));
    w->first = FALSE;
    w->playing = FALSE;
    g_assert(!at_pcm_boundary(sink, gap));
    w->playing = TRUE;
    w->next++;
    g_assert(!at_pcm_boundary(sink, gap));
    w->next -= 2;
    g_assert(!at_pcm_boundary(sink, gap));
    w->next++;
    gst_event_set_gap_flags(gap, GST_GAP_FLAG_MISSING_DATA);
    g_assert(!at_pcm_boundary(sink, gap));
    gst_event_unref(gap);
    gap = gst_event_new_gap(seek + last, 1);
    g_assert(!at_pcm_boundary(sink, gap));
    gst_event_unref(gap);
    GstEvent *end = gst_event_new_eos();
    g_assert(!at_pcm_boundary(sink, end));
    gst_event_unref(end);
    w->active = w->playing = FALSE;
    gst_object_unref(sink);
}

static void deadlines(void) {
    // A flushing seek with a nonzero starting offset. The requested
    // device deadline may move, never the record on the wire.
    const GstClockTime start = 183 * GST_SECOND;
    const GstClockTime first = start + 30 * GST_MSECOND;
    const GstClockTime duration = 20 * GST_MSECOND;
    for (guint video = 0; video < 2; ++video) {
        GType type = video ? lumo_frames_get_type() : lumo_pcm_get_type();
        GstBaseSink *sink = GST_BASE_SINK(g_object_new(type, NULL));
        GstClockTime lead = video ? LUMO_VIDEO_LEAD_MS * GST_MSECOND : AUDIO_LEAD;
        gst_segment_init(&sink->segment, GST_FORMAT_TIME);
        sink->segment.start = start;
        sink->segment.offset = first - start;
        sink->segment.stop = first + GST_SECOND;
        GstBuffer *b = gst_buffer_new();
        GST_BUFFER_DURATION(b) = duration;
        for (guint i = 0; i <= 1000; ++i) {
            const GstClockTime offset = i * GST_MSECOND;
            const GstClockTime pts = first + offset;
            GST_BUFFER_PTS(b) = pts;
            GstClockTime a = GST_CLOCK_TIME_NONE, z = GST_CLOCK_TIME_NONE;
            GST_BASE_SINK_GET_CLASS(sink)->get_times(sink, b, &a, &z);
            g_assert(GST_BUFFER_PTS(b) == pts && GST_BUFFER_DURATION(b) == duration);
            if (!lead || i == 1000) {
                g_assert(a == pts && z == pts + duration);
            } else {
                g_assert(a == (offset > lead ? pts - lead : first));
                g_assert(z == MAX(first + 1, MIN(pts + duration, sink->segment.stop) - lead));
                g_assert(a < z);
            }
        }
        GST_BUFFER_PTS(b) = first + GST_SECOND / 2;
        GST_BUFFER_DURATION(b) = GST_CLOCK_TIME_NONE;
        GstClockTime a = GST_CLOCK_TIME_NONE, z = GST_CLOCK_TIME_NONE;
        delivery(sink, b, &a, &z);
        g_assert(a == GST_BUFFER_PTS(b) - lead && z == GST_CLOCK_TIME_NONE);
        gst_buffer_unref(b);
        gst_object_unref(sink);
    }
}

// A late pause on picture 49 can make both 50 and 51 due on the
// one 50 ms advance. Use the real PCM clock without wall-time sleeps.
static void resume_picture(void) {
    Wire pcm;
    int peer, pair[2];
    begin(&pcm, &peer);
    for (guint i = 10; i < 25; ++i)
        g_assert(clock_record(&pcm, DATA, 100 * i * GST_MSECOND, 100 * GST_MSECOND));
    const GstClockTime lead = LUMO_VIDEO_LEAD_MS * GST_MSECOND;
    const GstClockTime start = 183 * GST_SECOND;
    const GstClockTime now = 2128167 * GST_USECOND - lead;
    const GstClockTime origin = gst_clock_get_time(pcm.clock);
    GstBaseSink *sink = GST_BASE_SINK(g_object_new(lumo_frames_get_type(), NULL));
    g_assert(gst_element_set_clock(GST_ELEMENT(sink), pcm.clock));
    gst_element_set_base_time(GST_ELEMENT(sink), origin);
    gst_segment_init(&sink->segment, GST_FORMAT_TIME);
    sink->segment.start = start;
    sink->have_newsegment = TRUE;
    Wire *w = wire_for(sink);
    g_assert(socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, pair) == 0);
    w->fd = pair[0];
    w->pipeline = w->group = w->track = 1;
    g_assert(new_segment(w, 1, &sink->segment));
    // GAP synthesizes a black 2x2 picture without a decoder.
    ((LumoFrames *)sink)->packet = g_malloc0(16);
    ((LumoFrames *)sink)->size = 16;
    GstBuffer *b = gst_buffer_new();
    GST_BUFFER_FLAG_SET(b, GST_BUFFER_FLAG_GAP);
    GST_BUFFER_DURATION(b) = GST_SECOND / 24;
    GST_BUFFER_PTS(b) = start + 49 * GST_SECOND / 24;
    g_assert(preroll_video(sink, b) == GST_FLOW_OK && play_state(w, TRUE));
    g_assert(render(sink, b) == GST_FLOW_OK && !w->resume_video && !w->after_resume);
    reply(peer, 7, 1, 2, now / GST_USECOND - 50000);
    g_assert(gst_clock_get_time(pcm.clock) == origin + now - 50 * GST_MSECOND);
    g_assert(play_state(w, FALSE) && clock_record(&pcm, PAUSED, 0, 0));
    g_assert(play_state(w, TRUE) && clock_record(&pcm, PLAYING, 0, 0));

    GstClockTime a, z;
    GST_BUFFER_PTS(b) = start + 50 * GST_SECOND / 24;
    delivery(sink, b, &a, &z);
    g_assert(a == GST_BUFFER_PTS(b) - lead && render(sink, b) == GST_FLOW_OK);
    GST_BUFFER_PTS(b) = start + 51 * GST_SECOND / 24;
    delivery(sink, b, &a, &z);
    g_assert(a == GST_BUFFER_PTS(b) - lead && z == a + GST_SECOND / 24);
    g_assert(resume_barrier(sink, b) == now + GST_USECOND);
    g_assert(GST_BUFFER_PTS(b) == start + 51 * GST_SECOND / 24);
    GST_BUFFER_DURATION(b) = GST_CLOCK_TIME_NONE;
    a = z = GST_CLOCK_TIME_NONE;
    delivery(sink, b, &a, &z);
    g_assert(resume_barrier(sink, b) == now + GST_USECOND && z == GST_CLOCK_TIME_NONE);
    sink->segment.stop = start + now + GST_USECOND;
    GST_BUFFER_PTS(b) = start + now;
    delivery(sink, b, &a, &z);
    g_assert(a == GST_BUFFER_PTS(b) - lead && z == GST_CLOCK_TIME_NONE);
    g_assert(resume_barrier(sink, b) == GST_CLOCK_TIME_NONE);
    sink->segment.stop = GST_CLOCK_TIME_NONE;
    GST_BUFFER_PTS(b) = GST_CLOCK_TIME_NONE;
    a = z = GST_CLOCK_TIME_NONE;
    delivery(sink, b, &a, &z);
    g_assert(a == GST_CLOCK_TIME_NONE && z == GST_CLOCK_TIME_NONE);
    g_assert(resume_barrier(sink, b) == GST_CLOCK_TIME_NONE);
    GST_BUFFER_PTS(b) = start - 1;
    g_assert(resume_barrier(sink, b) == GST_CLOCK_TIME_NONE);
    GST_BUFFER_PTS(b) = start + now + lead + 1;
    a = z = GST_CLOCK_TIME_NONE;
    delivery(sink, b, &a, &z);
    g_assert(a == start + now + 1 && z == GST_CLOCK_TIME_NONE);
    g_assert(resume_barrier(sink, b) == GST_CLOCK_TIME_NONE);
    GST_BUFFER_PTS(b) = start + 51 * GST_SECOND / 24;
    g_assert(resume_barrier(sink, b) == now + GST_USECOND);
    g_assert(play_state(w, FALSE) && !w->after_resume);
    g_assert(clock_record(&pcm, PAUSED, 0, 0) && clock_record(&pcm, PLAYING, 0, 0));
    g_assert(gst_clock_get_time(pcm.clock) == origin + now);
    g_assert(play_state(w, TRUE) && w->resume_video);
    g_assert(resume_barrier(sink, b) == GST_CLOCK_TIME_NONE);
    g_assert(render(sink, b) == GST_FLOW_OK && w->next == 51 * GST_SECOND / 24);
    g_assert(new_segment(w, 2, &sink->segment) && !w->resume_video && !w->after_resume);
    g_assert(play_state(w, FALSE) && new_segment(w, 3, &sink->segment));
    g_assert(preroll_video(sink, b) == GST_FLOW_OK && play_state(w, TRUE));
    g_assert(render(sink, b) == GST_FLOW_OK && !w->resume_video && !w->after_resume);
    g_assert(play_state(w, FALSE) && play_state(w, TRUE) && w->resume_video);
    g_assert(stop(sink) && !w->resume_video && !w->after_resume);
    close(pair[1]);
    gst_buffer_unref(b);
    gst_object_unref(sink);
    finish(&pcm, peer);
}

int main(void) {
    gst_init(NULL, NULL);
    boundary();
    deadlines();
    resume_picture();
    transport();
    preroll_seek();
    for (guint test = 0; test < 6; ++test) {
        Wire w;
        int peer;
        begin(&w, &peer);
        guint64 frozen = read_us(&w);
        if (test == 0) {
            g_assert(send(peer, "LCK", 3, MSG_NOSIGNAL) == 3);
            g_assert(read_us(&w) == frozen && !w.media->broken);
            ticks += 500001;
        } else if (test == 1) {
            g_assert(shutdown(peer, SHUT_WR) == 0);
        } else if (test == 2) {
            reply(peer, 7, 1, 2, G_MAXUINT64);
        } else if (test == 3) {
            reply(peer, 7, 1, 0, 1);
        } else if (test == 4) {
            reply(peer, 8, 1, 2, 2);
        } else {
            reply(peer, 7, 2, 2, 2);
        }
        g_assert(read_us(&w) == frozen && w.media->broken);
        finish(&w, peer);
    }
    return 0;
}
