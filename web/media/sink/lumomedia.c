// SPDX-License-Identifier: GPL-2.0-or-later
// Private evaluation only. No device, network or receiver API.
#define _GNU_SOURCE
#include <gst/base/gstbasesink.h>
#include <gst/video/gstvideosink.h>
#include <gst/video/video.h>
#include <stdint.h>
#include <string.h>
#include "wire.h"

typedef struct {
    GstVideoSink parent;
    GstVideoInfo info;
    guint8 *packet;
    gsize size;
    Wire wire;
} LumoFrames;
typedef GstVideoSinkClass LumoFramesClass;
G_DEFINE_TYPE(LumoFrames, lumo_frames, GST_TYPE_VIDEO_SINK)
static guint sample_signal;

#include "pixels.h"

typedef struct {
    GstBaseSink parent;
    Wire wire;
    guint8 packet[PCM_MAX];
} LumoPcm;
typedef GstBaseSinkClass LumoPcmClass;
G_DEFINE_TYPE(LumoPcm, lumo_pcm, GST_TYPE_BASE_SINK)

static GstStaticPadTemplate audio_pad = GST_STATIC_PAD_TEMPLATE(
    "sink", GST_PAD_SINK, GST_PAD_ALWAYS, GST_STATIC_CAPS(
        "audio/x-raw, format=(string)S16LE, layout=(string)interleaved, "
        "channels=(int)2, rate=(int)48000"));

static Wire *wire_for(GstBaseSink *sink) {
    return GST_IS_VIDEO_SINK(sink) ? &((LumoFrames *)sink)->wire : &((LumoPcm *)sink)->wire;
}

static GstBaseSinkClass *parent_for(GstBaseSink *sink) {
    return GST_BASE_SINK_CLASS(GST_IS_VIDEO_SINK(sink)
                               ? lumo_frames_parent_class : lumo_pcm_parent_class);
}

// WebKit can reset the public ts-offset while a stream is playing.
// Schedule the handoff to Base here instead. Keep the decoded PTS,
// duration and the buffers published to the page unchanged.
static void delivery(GstBaseSink *sink, GstBuffer *buffer, GstClockTime *start, GstClockTime *end) {
    parent_for(sink)->get_times(sink, buffer, start, end);
    const GstSegment *segment = &sink->segment;
    if (segment->format != GST_FORMAT_TIME || segment->rate != 1 || segment->applied_rate != 1 ||
        !GST_CLOCK_TIME_IS_VALID(*start) || *start < segment->start ||
        *start >= segment->stop || segment->offset > *start - segment->start)
        return;
    GstClockTime lead = 0;
    if (!GST_IS_VIDEO_SINK(sink))
        lead = AUDIO_LEAD;
#ifdef LUMO_MEDIA_CLOCK
    else
        lead = LUMO_VIDEO_LEAD_MS * GST_MSECOND;
#endif
    if (!lead)
        return;
    // Initial handoffs can be immediate. Never move a deadline outside
    // the active segment or before the playback position after a seek.
    GstClockTime first = segment->start + segment->offset;
    // GstBaseSink waits for the end of the final handoff before EOS.
    // Advancing both ends lets Base drain its queued audio in time.
    // Keep a positive interval when the entire handoff is due at once.
    if (GST_CLOCK_TIME_IS_VALID(*end) && *end > *start) {
        *end = MIN(*end, segment->stop);
        *end -= MIN(lead, *end - first - 1);
    }
    *start -= MIN(lead, *start - first);
}

static void report_error(GstBaseSink *sink) {
    GST_ELEMENT_ERROR(sink, STREAM, FAILED, ("Private media stream rejected"), (NULL));
}

// A pause does not revoke a segment or abandon a split write. Serialize
// announcements around the parent's change so no audio is sent while
// PAUSED. On a flushing seek, retire that segment before any more data.
static gboolean play_state(Wire *w, gboolean playing) {
    g_mutex_lock(&w->mutex);
    gboolean ok = !w->failed && (w->playing == playing || !w->active ||
                                 notice(w, playing ? PLAYING : PAUSED));
#ifdef LUMO_MEDIA_CLOCK
    if (w->ended)
        clock_after_eos(w->media, playing);
    if (!w->pcm && w->playing != playing) {
        w->resume_video = playing && w->active && !w->first && !w->preroll;
        w->after_resume = 0;
    }
#endif
    w->playing = playing;
    g_mutex_unlock(&w->mutex);
    return ok;
}

static GstStateChangeReturn change_state(GstElement *element, GstStateChange change) {
    GstBaseSink *sink = GST_BASE_SINK(element);
    Wire *w = wire_for(sink);
    if (change == GST_STATE_CHANGE_PAUSED_TO_PLAYING && !play_state(w, TRUE)) {
        report_error(sink);
        return GST_STATE_CHANGE_FAILURE;
    }
    GstStateChangeReturn result = GST_ELEMENT_CLASS(parent_for(sink))->change_state(element, change);
#ifdef LUMO_MEDIA_CLOCK
    // WebKit can add an audio bin before autoaudiosink chooses its child.
    // Notify every enclosing bin that a provider is now available.
    if (change == GST_STATE_CHANGE_READY_TO_PAUSED && result != GST_STATE_CHANGE_FAILURE && w->pcm)
        gst_element_post_message(element,
            gst_message_new_clock_provide(GST_OBJECT(element), w->clock, TRUE));
#endif
    if (change == GST_STATE_CHANGE_PAUSED_TO_PLAYING && result == GST_STATE_CHANGE_FAILURE) {
        g_mutex_lock(&w->mutex);
        failed(w);
        g_mutex_unlock(&w->mutex);
    }
    if (change == GST_STATE_CHANGE_PLAYING_TO_PAUSED && !play_state(w, FALSE))
        report_error(sink);
    if (change == GST_STATE_CHANGE_PAUSED_TO_READY) {
        g_mutex_lock(&w->mutex);
        gboolean ok = stop_track(w);
        // READY can reuse this sink after a stop in the middle of a flush.
        w->flushing = w->playing = FALSE;
        g_mutex_unlock(&w->mutex);
        if (!ok)
            report_error(sink);
    }
    return result;
}

static gboolean on_event(GstBaseSink *sink, GstEvent *event) {
    GstEventType type = GST_EVENT_TYPE(event);
    Wire *w = wire_for(sink);
    GstSegment segment;
    guint32 group = 0, pipeline = 0, seq = 0;
    gboolean ok = TRUE;
    if (type == GST_EVENT_STREAM_START) {
        pipeline = owner_id(sink);
        ok = pipeline && gst_event_parse_group_id(event, &group) && group;
    } else if (type == GST_EVENT_SEGMENT) {
        gst_event_copy_segment(event, &segment);
        seq = gst_event_get_seqnum(event);
        // Auto sinks can reset these at startup. Keep all timestamps in
        // the pipeline's time base. Offset only their scheduling.
        gst_base_sink_set_sync(sink, TRUE);
        gst_base_sink_set_max_lateness(sink, -1);
    } else if (type == GST_EVENT_FLUSH_START) {
        g_mutex_lock(&w->mutex);
        w->flushing = TRUE;
        ok = flush_track(w);
        g_mutex_unlock(&w->mutex);
    }
    // Even a lost UI peer must not prevent GstBaseSink from releasing
    // threads waiting for a flush.
    if (!ok && type != GST_EVENT_FLUSH_START) {
        gst_event_unref(event);
    } else if (!parent_for(sink)->event(sink, event)) {
        return FALSE;
    }
    g_mutex_lock(&w->mutex);
    if (!ok) {
        failed(w);
    } else if (type == GST_EVENT_FLUSH_STOP) {
        w->flushing = FALSE;
    } else if (type == GST_EVENT_STREAM_START) {
        ok = stop_track(w);
        w->pipeline = pipeline;
        w->group = group;
        w->track = fresh();
        if (!w->track)
            ok = failed(w);
    } else if (type == GST_EVENT_SEGMENT && !w->flushing) {
        ok = new_segment(w, seq, &segment);
    }
    g_mutex_unlock(&w->mutex);
    if (!ok)
        report_error(sink);
    return ok;
}

#ifdef LUMO_MEDIA_CLOCK
// A decoder can follow its last PCM buffer with a durationless GAP
// exactly at the first unsubmitted pair. The worker reports measured
// microseconds. Waiting for the nanosecond boundary can block the actual
// EOS behind the last fraction of a microsecond. This event supplies
// neither samples nor a new deadline. It never ends the stream.
static gboolean at_pcm_boundary(GstBaseSink *sink, GstEvent *event) {
    if (GST_EVENT_TYPE(event) != GST_EVENT_GAP || GST_IS_VIDEO_SINK(sink) ||
        !sink->have_newsegment || sink->segment.format != GST_FORMAT_TIME ||
        sink->segment.rate != 1 || sink->segment.applied_rate != 1)
        return FALSE;
    GstClockTime pts, duration;
    GstGapFlags flags = 0;
    gst_event_parse_gap(event, &pts, &duration);
    gst_event_parse_gap_flags(event, &flags);
    if (flags || GST_CLOCK_TIME_IS_VALID(duration) || !GST_CLOCK_TIME_IS_VALID(pts))
        return FALSE;
    GstClockTime running = gst_segment_to_running_time(&sink->segment, GST_FORMAT_TIME, pts);
    Wire *w = wire_for(sink);
    g_mutex_lock(&w->mutex);
    gboolean match = GST_CLOCK_TIME_IS_VALID(running) && running == w->next &&
        w->active && w->playing && !w->first && !w->flushing && !w->failed;
    g_mutex_unlock(&w->mutex);
    return match;
}
#endif

static GstFlowReturn wait_event(GstBaseSink *sink, GstEvent *event) {
#ifdef LUMO_MEDIA_CLOCK
    if (at_pcm_boundary(sink, event))
        return GST_FLOW_OK;
#endif
    GstFlowReturn result = parent_for(sink)->wait_event(sink, event);
    if (result == GST_FLOW_OK && GST_EVENT_TYPE(event) == GST_EVENT_EOS) {
        Wire *w = wire_for(sink);
        g_mutex_lock(&w->mutex);
        if (w->flushing) {
            result = GST_FLOW_FLUSHING;
        } else if (!w->active || !notice(w, EOS)) {
            failed(w);
            result = GST_FLOW_ERROR;
        } else {
            w->ended = TRUE;
            w->active = FALSE;
            clear_picture(w);
        }
        g_mutex_unlock(&w->mutex);
        if (result == GST_FLOW_ERROR)
            report_error(sink);
    }
    return result;
}

typedef struct {
    GstClockTime pts, running, duration, now;
    const guint8 *data;
    guint32 size, flags;
} Sample;

static gboolean prepare_sample(GstBaseSink *sink, GstBuffer *buffer, Sample *s) {
    const GstSegment *segment = &sink->segment;
    if (!sink->have_newsegment || segment->format != GST_FORMAT_TIME ||
        segment->rate != 1 || segment->applied_rate != 1 ||
        !GST_BUFFER_PTS_IS_VALID(buffer) || !gst_base_sink_get_sync(sink))
        return FALSE;
    s->pts = GST_BUFFER_PTS(buffer);
    s->flags = (GST_BUFFER_FLAG_IS_SET(buffer, GST_BUFFER_FLAG_GAP) ? GAP : 0) |
               (GST_BUFFER_IS_DISCONT(buffer) ? DISCONT : 0);
    GstClockTime duration = GST_BUFFER_DURATION_IS_VALID(buffer) ? GST_BUFFER_DURATION(buffer) : 0;
    if (duration >= GST_CLOCK_TIME_NONE - s->pts)
        return FALSE;
    if (GST_IS_VIDEO_SINK(sink)) {
        LumoFrames *video = (LumoFrames *)sink;
        // A seek can cut through a frame. Present the visible remainder.
        if (duration) {
            GstClockTime end;
            if (!gst_segment_clip(segment, GST_FORMAT_TIME, s->pts, s->pts + duration,
                                  &s->pts, &end))
                return FALSE;
            duration = end - s->pts;
        }
        if (!video->packet)
            return FALSE;
        if (s->flags & GAP) {
            gsize y = (video->size - 10) * 2 / 3;
            memset(video->packet + 10, video->packet[8] ? 0 : 16, y);
            memset(video->packet + 10 + y, 128, y / 2);
        } else if (!prepare_pixels(video, buffer)) {
            return FALSE;
        }
        s->data = video->packet;
        s->size = video->size;
        s->duration = duration;
    } else {
        LumoPcm *audio = (LumoPcm *)sink;
        gsize size = gst_buffer_get_size(buffer);
        if (!size || size > PCM_MAX || size % 4 || !duration)
            return FALSE;
        GstClockTime span = gst_util_uint64_scale(size / 4, GST_SECOND, 48000);
        // A clipped AAC boundary can retain one extra sample pair.
        gboolean clipped = (segment->start && s->pts == segment->start) ||
            (GST_CLOCK_TIME_IS_VALID(segment->stop) && s->pts + duration == segment->stop);
        GstClockTime tolerance = clipped ? GST_SECOND / 48000 + 2 : 1;
        if (MAX(duration, span) - MIN(duration, span) > tolerance)
            return FALSE;
        if (s->flags & GAP)
            memset(audio->packet, 0, size);
        else if (gst_buffer_extract(buffer, 0, audio->packet, size) != size)
            return FALSE;
        s->data = audio->packet;
        s->size = size;
        s->duration = span;
        s->now = gst_element_get_current_running_time(GST_ELEMENT(sink));
    }
    s->running = gst_segment_to_running_time(segment, GST_FORMAT_TIME, s->pts);
    if (s->running >= GST_CLOCK_TIME_NONE - s->duration)
        return FALSE;
    return GST_IS_VIDEO_SINK(sink) || (GST_CLOCK_TIME_IS_VALID(s->now) &&
            (s->running <= s->now || s->running - s->now <= AUDIO_LEAD));
}

static GstFlowReturn output(GstBaseSink *sink, GstBuffer *buffer, gboolean preroll) {
    Wire *w = wire_for(sink);
    // GstBaseSink renders the same buffer after a video preroll. Keep
    // its identity, never guess from equal timestamps across a seek.
    g_mutex_lock(&w->mutex);
    gboolean duplicate = !preroll && w->preroll == buffer;
    if (!preroll)
        gst_clear_buffer(&w->preroll);
    gboolean skip = duplicate || (preroll && (!w->first || w->playing));
#ifdef LUMO_MEDIA_CLOCK
    gboolean resume = !preroll && w->resume_video;
#endif
    g_mutex_unlock(&w->mutex);
    if (skip)
        return GST_FLOW_OK;

    Sample s = {0};
    gboolean ok = prepare_sample(sink, buffer, &s);
#ifdef LUMO_MEDIA_CLOCK
    // Reading the element clock must stay outside the wire mutex.
    GstClockTime now = resume ? gst_element_get_current_running_time(GST_ELEMENT(sink))
                              : GST_CLOCK_TIME_NONE;
#endif
    g_mutex_lock(&w->mutex);
    GstFlowReturn result = GST_FLOW_OK;
    if (w->flushing) {
        result = GST_FLOW_FLUSHING;
    } else if (!ok || !w->active || (!preroll && !w->playing) ||
               w->next > s.running + (w->pcm ? 1 : 0) ||
               !record(w, s.flags | (w->first ? DISCONT : 0), s.pts, s.running, s.duration,
                       s.data, s.size)) {
        failed(w);
        result = GST_FLOW_ERROR;
    } else {
#ifdef LUMO_MEDIA_CLOCK
        if (!preroll && !w->pcm) {
            w->after_resume = w->resume_video && now < GST_CLOCK_TIME_NONE - GST_USECOND
                              ? now + GST_USECOND : 0;
            w->resume_video = FALSE;
        }
#endif
        w->first = FALSE;
        w->next = s.running;
        if (w->pcm)
            w->next += MIN(s.duration, GST_BUFFER_DURATION(buffer));
        if (preroll)
            w->preroll = gst_buffer_ref(buffer);
    }
    g_mutex_unlock(&w->mutex);
    if (result == GST_FLOW_ERROR)
        report_error(sink);
    // GAP backing bytes are unspecified. Only send the synthesized black
    // wire picture. Never publish those backing bytes as a WebKit sample.
    if (result == GST_FLOW_OK && !w->pcm && !(s.flags & GAP))
        notify_sample(sink, buffer);
    return result;
}

static GstFlowReturn preroll_video(GstBaseSink *sink, GstBuffer *buffer) {
    return output(sink, buffer, TRUE);
}

#ifdef LUMO_MEDIA_CLOCK
// The 50 ms resume allowance may make two pictures due together.
// Keep the original deadline. Only defer the second already-due picture
// until the clock advances one tick or a new play needs this picture.
static GstClockTime resume_barrier(GstBaseSink *sink, GstBuffer *buffer) {
    Wire *w = wire_for(sink);
    g_mutex_lock(&w->mutex);
    GstClockTime next = w->after_resume;
    g_mutex_unlock(&w->mutex);
    const GstSegment *segment = &sink->segment;
    if (!next || segment->format != GST_FORMAT_TIME ||
        segment->rate != 1 || segment->applied_rate != 1)
        return GST_CLOCK_TIME_NONE;
    GstClockTime a = GST_CLOCK_TIME_NONE, z = GST_CLOCK_TIME_NONE;
    delivery(sink, buffer, &a, &z);
    if (a < segment->start || a >= segment->stop || segment->offset > a - segment->start)
        return GST_CLOCK_TIME_NONE;
    GstClockTime limit = gst_segment_position_from_running_time(
        segment, GST_FORMAT_TIME, next);
    if (limit >= GST_USECOND && a <= limit - GST_USECOND &&
        limit < segment->stop && limit < GST_CLOCK_TIME_NONE - 1)
        return next;
    return GST_CLOCK_TIME_NONE;
}

// Called with the GstBaseSink preroll lock in render. A pause can
// interrupt this wait, unlike a deadline cached before the state change.
static GstFlowReturn wait_resume(GstBaseSink *sink, GstBuffer *buffer) {
    GstClockTime at = resume_barrier(sink, buffer);
    if (!GST_CLOCK_TIME_IS_VALID(at))
        return GST_FLOW_OK;
    GstClockReturn wait = gst_base_sink_wait_clock(sink, at, NULL);
    if (wait != GST_CLOCK_UNSCHEDULED)
        return wait == GST_CLOCK_OK || wait == GST_CLOCK_EARLY ? GST_FLOW_OK : GST_FLOW_ERROR;

    // Do not wait for a new preroll while the seek waits for this
    // streaming thread to leave FLUSH_START.
    Wire *w = wire_for(sink);
    g_mutex_lock(&w->mutex);
    gboolean flushing = w->flushing;
    g_mutex_unlock(&w->mutex);
    if (flushing)
        return GST_FLOW_FLUSHING;
    // Commit PAUSED before blocking for a new PLAYING. A later seek
    // or stop cancels this picture. Never bypass a still active wait.
    GstFlowReturn flow = gst_base_sink_do_preroll(sink, GST_MINI_OBJECT(buffer));
    if (flow == GST_FLOW_OK && GST_CLOCK_TIME_IS_VALID(resume_barrier(sink, buffer)))
        return GST_FLOW_ERROR;
    return flow;
}
#endif

static GstFlowReturn render(GstBaseSink *sink, GstBuffer *buffer) {
#ifdef LUMO_MEDIA_CLOCK
    if (GST_IS_VIDEO_SINK(sink)) {
        GstFlowReturn flow = wait_resume(sink, buffer);
        if (flow != GST_FLOW_OK)
            return flow;
    }
#endif
    return output(sink, buffer, FALSE);
}

static gboolean start(GstBaseSink *sink) {
    Wire *w = wire_for(sink);
    w->failed = w->flushing = w->playing = FALSE;
    return TRUE;
}

static gboolean stop(GstBaseSink *sink) {
    Wire *w = wire_for(sink);
    stop_track(w);
    if (!w->pcm)
        g_clear_pointer(&((LumoFrames *)sink)->packet, g_free);
    return TRUE;
}

static void finalize(GObject *object) {
    GstBaseSink *sink = GST_BASE_SINK(object);
    Wire *w = wire_for(sink);
    disconnect_ui(w);
#ifdef LUMO_MEDIA_CLOCK
    gst_clear_object(&w->clock);
#endif
    g_mutex_clear(&w->mutex);
    G_OBJECT_CLASS(parent_for(sink))->finalize(object);
}

static void setup(GstBaseSinkClass *base) {
    G_OBJECT_CLASS(base)->finalize = finalize;
    GST_ELEMENT_CLASS(base)->change_state = change_state;
    base->start = start;
    base->stop = stop;
    base->get_times = delivery;
    base->render = render;
    base->event = on_event;
    base->wait_event = wait_event;
}

static void lumo_frames_class_init(LumoFramesClass *klass) {
    setup(GST_BASE_SINK_CLASS(klass));
    sample_signal = g_signal_new("lumo-sample", G_TYPE_FROM_CLASS(klass), G_SIGNAL_RUN_LAST,
                                 0, NULL, NULL, g_cclosure_marshal_VOID__BOXED,
                                 G_TYPE_NONE, 1, GST_TYPE_SAMPLE);
    GstElementClass *element = GST_ELEMENT_CLASS(klass);
    gst_element_class_add_static_pad_template(element, &video_pad);
    gst_element_class_set_static_metadata(element, "Lumo pictures", "Sink/Video",
                                          "Send timed I420 pictures to the UI", "Lumo TV");
    GST_BASE_SINK_CLASS(klass)->preroll = preroll_video;
    klass->set_info = describe;
}

#ifdef LUMO_MEDIA_CLOCK
static GstClock *provide_clock(GstElement *element) {
    return gst_object_ref(((LumoPcm *)element)->wire.clock);
}
#endif

static void lumo_pcm_class_init(LumoPcmClass *klass) {
    setup(klass);
    GstElementClass *element = GST_ELEMENT_CLASS(klass);
    gst_element_class_add_static_pad_template(element, &audio_pad);
    gst_element_class_set_static_metadata(element, "Lumo sound", "Sink/Audio",
                                          "Send timed stereo PCM to the UI", "Lumo TV");
#ifdef LUMO_MEDIA_CLOCK
    element->provide_clock = provide_clock;
#endif
}

static void init_sink(GstBaseSink *sink, Wire *w, gboolean pcm) {
    g_mutex_init(&w->mutex);
    w->fd = -1;
    w->pcm = pcm;
    gst_base_sink_set_last_sample_enabled(sink, FALSE);
}

static void lumo_frames_init(LumoFrames *self) {
    init_sink(GST_BASE_SINK(self), &self->wire, FALSE);
}

static void lumo_pcm_init(LumoPcm *self) {
    init_sink(GST_BASE_SINK(self), &self->wire, TRUE);
#ifdef LUMO_MEDIA_CLOCK
    clock_init(&self->wire);
    GST_OBJECT_FLAG_SET(self, GST_ELEMENT_FLAG_PROVIDE_CLOCK);
#endif
}

#ifdef LUMO_LAB_STREAM
#include "../loopback/stream.h"
#endif

static gboolean load_media(GstPlugin *plugin) {
#ifdef LUMO_LAB_STREAM
    if (!local_web_source())
        return FALSE;
#endif
    return gst_element_register(plugin, "lumoframes", GST_RANK_NONE, lumo_frames_get_type()) &&
           gst_element_register(plugin, "lumopcm", GST_RANK_PRIMARY + 256, lumo_pcm_get_type());
}

#ifndef PACKAGE
#define PACKAGE "lumo-private-media"
#endif
GST_PLUGIN_DEFINE(GST_VERSION_MAJOR, GST_VERSION_MINOR, lumomedia, "Private Lumo playback",
                  load_media, "1.0", "GPL", PACKAGE, "Lumo TV")
