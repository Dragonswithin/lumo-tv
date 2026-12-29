// SPDX-License-Identifier: GPL-2.0-or-later
// Offline laboratory plugin only. The launcher gives the UI and web
// process a private directory, with read-only access for the web process.
#define _GNU_SOURCE
#include <errno.h>
#include <gst/base/gstbasesink.h>
#include <gst/video/gstvideosink.h>
#include <gst/video/video.h>
#include <poll.h>
#include <stdint.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

#if defined(LUMO_AUDIO_AHEAD) && !defined(LUMO_TIMED_AUDIO)
#error "LUMO_AUDIO_AHEAD requires the private LUMO_TIMED_AUDIO receiver"
#endif

enum { UI_UID = 26183, WEB_UID = 26184 };
enum Endpoint { TOTALS, VIDEO_FRAME,
#ifdef LUMO_TIMED_AUDIO
                PCM_BLOCK,
#endif
};

static int connect_ui(enum Endpoint endpoint) {
    static const struct sockaddr_un endpoints[] = {
        {.sun_family = AF_UNIX, .sun_path = "/wire/audio"},
        {.sun_family = AF_UNIX, .sun_path = "/wire/video"},
#ifdef LUMO_TIMED_AUDIO
        {.sun_family = AF_UNIX, .sun_path = "/wire/pcm"},
#endif
    };
    if (getuid() != WEB_UID || geteuid() != WEB_UID)
        return -1;
    int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK | SOCK_CLOEXEC, 0);
    if (fd < 0)
        return -1;
    const struct sockaddr_un *addr = &endpoints[endpoint];
    struct ucred peer = {0};
    socklen_t length = sizeof peer;
    if (connect(fd, (const struct sockaddr *)addr, sizeof *addr) ||
        getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &peer, &length) ||
        length != sizeof peer || peer.uid != UI_UID) {
        close(fd);
        return -1;
    }
    return fd;
}

// At most one picture in the plugin. Allow a slow lab reader a quarter
// second total and check for a pause or flush at least every 5 ms.
static gboolean deliver_before(int fd, const guint8 *bytes, gsize size, gint *cancel, gint64 end) {
    while (size) {
        gint64 left = end - g_get_monotonic_time();
        if (left <= 0 || (cancel && g_atomic_int_get(cancel)))
            return FALSE;
        ssize_t sent = send(fd, bytes, size, MSG_NOSIGNAL | MSG_DONTWAIT);
        if (sent > 0) {
            bytes += sent;
            size -= (gsize)sent;
            continue;
        }
        if (sent < 0 && errno == EINTR)
            continue;
        if (sent >= 0 || (errno != EAGAIN && errno != EWOULDBLOCK))
            return FALSE;
        struct pollfd out = {fd, POLLOUT, 0};
        int rc = poll(&out, 1, (int)MIN(5, (left + 999) / 1000));
        if ((rc < 0 && errno != EINTR) || (out.revents & (POLLERR | POLLHUP | POLLNVAL)))
            return FALSE;
    }
    return TRUE;
}

static gboolean deliver(int fd, const guint8 *bytes, gsize size, gint *cancel) {
    return deliver_before(fd, bytes, size, cancel, g_get_monotonic_time() + G_USEC_PER_SEC / 4);
}

typedef struct {
    int fd;
    gint cancel;
    gboolean detached;
#ifdef LUMO_TIMED_AUDIO
    guint32 seqnum;
    guint32 last_sent;
    gboolean first;
#endif
#ifdef LUMO_AUDIO_AHEAD
    GstClockTime next_start;
#endif
} Wire;

static void close_wire(Wire *wire) {
    if (wire->fd >= 0)
        close(wire->fd);
    wire->fd = -1;
    wire->detached = FALSE;
#ifdef LUMO_TIMED_AUDIO
    wire->seqnum = wire->last_sent = GST_SEQNUM_INVALID;
    wire->first = TRUE;
#endif
}

#ifdef LUMO_TIMED_AUDIO
#include "timed.h"
#endif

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

static GstStaticPadTemplate video_pad = GST_STATIC_PAD_TEMPLATE(
    "sink", GST_PAD_SINK, GST_PAD_ALWAYS, GST_STATIC_CAPS(
        "video/x-raw, format=(string)I420, interlace-mode=(string)progressive, "
        "pixel-aspect-ratio=(fraction)1/1, width=(int)[2,1920,2], height=(int)[2,1080,2]"));

static gboolean describe(GstVideoSink *sink, GstCaps *caps, const GstVideoInfo *info) {
    LumoFrames *self = (LumoFrames *)sink;
    int w = GST_VIDEO_INFO_WIDTH(info), h = GST_VIDEO_INFO_HEIGHT(info);
    GstVideoColorimetry c;
    const char *color = gst_structure_get_string(gst_caps_get_structure(caps, 0), "colorimetry");
    // Require an explicit range and matrix. On the known SDR clip
    // avdec_h264 can omit transfer and primaries (2:3:0:0). Neither field
    // travels on the wire. Reject explicit HDR or wide-gamut metadata.
    if (!color || !gst_video_colorimetry_from_string(&c, color) ||
        (c.range != GST_VIDEO_COLOR_RANGE_0_255 && c.range != GST_VIDEO_COLOR_RANGE_16_235) ||
        (c.matrix != GST_VIDEO_COLOR_MATRIX_BT601 && c.matrix != GST_VIDEO_COLOR_MATRIX_BT709) ||
        (c.transfer != GST_VIDEO_TRANSFER_UNKNOWN &&
         c.transfer != GST_VIDEO_TRANSFER_BT601 && c.transfer != GST_VIDEO_TRANSFER_BT709 &&
         c.transfer != GST_VIDEO_TRANSFER_SRGB) ||
        (c.primaries != GST_VIDEO_COLOR_PRIMARIES_UNKNOWN &&
         c.primaries != GST_VIDEO_COLOR_PRIMARIES_BT709 &&
         c.primaries != GST_VIDEO_COLOR_PRIMARIES_BT470BG &&
         c.primaries != GST_VIDEO_COLOR_PRIMARIES_SMPTE170M) ||
        // LWV1 carries only the pixel dimensions. The presenter assumes
        // square pixels and cannot correct an anamorphic picture.
        GST_VIDEO_INFO_FORMAT(info) != GST_VIDEO_FORMAT_I420 ||
        GST_VIDEO_INFO_PAR_N(info) != 1 || GST_VIDEO_INFO_PAR_D(info) != 1 ||
        GST_VIDEO_INFO_IS_INTERLACED(info) || GST_VIDEO_INFO_VIEWS(info) != 1 ||
        GST_VIDEO_INFO_MULTIVIEW_MODE(info) > GST_VIDEO_MULTIVIEW_MODE_MONO ||
        w < 2 || h < 2 || w > 1920 || h > 1080 || ((w | h) & 1))
        return FALSE;
    gsize size = 10 + (gsize)w * h * 3 / 2;
    g_free(self->packet);
    self->packet = g_try_malloc(size);
    if (!self->packet)
        return FALSE;
    self->info = *info;
    self->size = size;
    GST_VIDEO_SINK_WIDTH(sink) = w;
    GST_VIDEO_SINK_HEIGHT(sink) = h;
    memcpy(self->packet, "LWV1", 4);
    GST_WRITE_UINT16_LE(self->packet + 4, w);
    GST_WRITE_UINT16_LE(self->packet + 6, h);
    self->packet[8] = c.range == GST_VIDEO_COLOR_RANGE_0_255;
    self->packet[9] = c.matrix == GST_VIDEO_COLOR_MATRIX_BT601;
    return TRUE;
}

// Plane strides can include decoder padding. Check the complete footprint
// against the mapped memory before walking either padded or inverted rows.
static gboolean pack_plane(const GstVideoFrame *frame, guint plane, guint8 *out, gboolean copy) {
    const guint8 *data = GST_VIDEO_FRAME_PLANE_DATA(frame, plane);
    gint64 stride = GST_VIDEO_FRAME_PLANE_STRIDE(frame, plane);
    int width = GST_VIDEO_FRAME_COMP_WIDTH(frame, plane);
    int height = GST_VIDEO_FRAME_COMP_HEIGHT(frame, plane);
    guint64 spread = (guint64)ABS(stride) * (height - 1);
    if (!data || ABS(stride) < width || spread > UINTPTR_MAX ||
        (stride < 0 && spread > (uintptr_t)data))
        return FALSE;
    uintptr_t first = (uintptr_t)data - (stride < 0 ? (uintptr_t)spread : 0);
    for (int i = 0; i < 3; i++) {
        const GstMapInfo *map = &frame->map[i];
        uintptr_t base = (uintptr_t)map->data;
        if (!map->data || first < base || first - base > map->size ||
            spread + width > map->size - (first - base))
            continue;
        if (!copy)
            return TRUE;
        // Only a positive, tightly packed plane is already in wire order.
        if (stride == width) {
            memcpy(out, data, (gsize)width * height);
        } else {
            for (int y = 0; y < height; y++)
                memcpy(out + y * width, data + y * stride, width);
        }
        return TRUE;
    }
    return FALSE;
}

static gboolean prepare_pixels(LumoFrames *self, GstBuffer *buffer, gboolean copy) {
    GstVideoFrame frame = {0};
    if (!self->packet || !buffer || !gst_video_frame_map(&frame, &self->info, buffer, GST_MAP_READ))
        return FALSE;
    int w = GST_VIDEO_SINK_WIDTH(self), h = GST_VIDEO_SINK_HEIGHT(self);
    GstVideoCropMeta *crop = gst_buffer_get_video_crop_meta(buffer);
    guint8 *pixels = self->packet + 10;
    gboolean ok = GST_VIDEO_FRAME_FORMAT(&frame) == GST_VIDEO_FORMAT_I420 &&
        GST_VIDEO_FRAME_WIDTH(&frame) == w && GST_VIDEO_FRAME_HEIGHT(&frame) == h &&
        !GST_VIDEO_FRAME_IS_INTERLACED(&frame) && !GST_VIDEO_FRAME_IS_ONEFIELD(&frame) &&
        (!crop || (!crop->x && !crop->y && crop->width == (guint)w && crop->height == (guint)h)) &&
        pack_plane(&frame, 0, pixels, copy) && pack_plane(&frame, 1, pixels + w * h, copy) &&
        pack_plane(&frame, 2, pixels + w * h + w * h / 4, copy);
    gst_video_frame_unmap(&frame);
    return ok;
}

static void notify_sample(GstBaseSink *sink, GstBuffer *buffer) {
    // Preroll and render run under the pad stream lock. Take the caps
    // and time segment here, before a seek or renegotiation can change
    // either. GstSample copies the segment and references the original
    // buffer and caps. A subscriber retaining the sample takes its own ref.
    if (!sink->have_newsegment || sink->segment.format != GST_FORMAT_TIME ||
        !g_signal_has_handler_pending(sink, sample_signal, 0, FALSE))
        return;
    GstCaps *caps = gst_pad_get_current_caps(GST_BASE_SINK_PAD(sink));
    if (!caps)
        return;
    GstSample *sample = gst_sample_new(buffer, caps, &sink->segment, NULL);
    gst_caps_unref(caps);
    g_signal_emit(sink, sample_signal, 0, sample);
    gst_sample_unref(sample);
}

static GstFlowReturn preroll(GstBaseSink *sink, GstBuffer *buffer) {
    // Only notify WebKit. The first clocked render will carry the same
    // GstBuffer identity so its normal duplicate check can recognize it.
    LumoFrames *self = (LumoFrames *)sink;
    if (self->wire.detached || g_atomic_int_get(&self->wire.cancel) ||
        !g_signal_has_handler_pending(sink, sample_signal, 0, FALSE))
        return GST_FLOW_OK;
    if (!prepare_pixels(self, buffer, FALSE))
        return GST_FLOW_ERROR;
    notify_sample(sink, buffer);
    return GST_FLOW_OK;
}

static GstFlowReturn show(GstVideoSink *sink, GstBuffer *buffer) {
    LumoFrames *self = (LumoFrames *)sink;
    Wire *wire = &self->wire;
    if (wire->detached || g_atomic_int_get(&wire->cancel))
        return GST_BASE_SINK_FLOW_DROPPED;
    if (!prepare_pixels(self, buffer, TRUE))
        return GST_FLOW_ERROR;
#ifdef LUMO_TIMED_AUDIO
    if (!timed_video(wire, GST_BASE_SINK(sink), buffer, self->packet, self->size))
        return GST_BASE_SINK_FLOW_DROPPED;
#else
    if (wire->fd < 0)
        wire->fd = connect_ui(VIDEO_FRAME);
    // A short write invalidates the whole record. EOF lets the UI discard
    // it. Do not hold up the rest of a clip for a stalled presenter.
    if (wire->fd < 0 || !deliver(wire->fd, self->packet, self->size, &wire->cancel)) {
        close_wire(wire);
        wire->detached = !g_atomic_int_get(&wire->cancel);
        return GST_BASE_SINK_FLOW_DROPPED;
    }
#endif
    notify_sample(GST_BASE_SINK(sink), buffer);
    return GST_FLOW_OK;
}

static gboolean interrupt_video(GstBaseSink *sink) {
    g_atomic_int_set(&((LumoFrames *)sink)->wire.cancel, TRUE);
    return TRUE;
}

static gboolean resume_video(GstBaseSink *sink) {
    g_atomic_int_set(&((LumoFrames *)sink)->wire.cancel, FALSE);
    return TRUE;
}

static gboolean stop_video(GstBaseSink *sink) {
    LumoFrames *self = (LumoFrames *)sink;
    close_wire(&self->wire);
    g_clear_pointer(&self->packet, g_free);
    return resume_video(sink);
}

#ifdef LUMO_TIMED_AUDIO
static gboolean video_segment(GstBaseSink *sink, GstEvent *event) {
    return timed_event(&((LumoFrames *)sink)->wire, sink, event,
                       GST_BASE_SINK_CLASS(lumo_frames_parent_class));
}
#endif

static GstFlowReturn video_event(GstBaseSink *sink, GstEvent *event) {
    GstFlowReturn result = GST_BASE_SINK_CLASS(lumo_frames_parent_class)->wait_event(sink, event);
    if (result == GST_FLOW_OK && GST_EVENT_TYPE(event) == GST_EVENT_EOS) {
        LumoFrames *self = (LumoFrames *)sink;
#ifdef LUMO_TIMED_AUDIO
        timed_end(&self->wire, VIDEO_FRAME);
#endif
        close_wire(&self->wire);
    }
    return result;
}

static void frames_constructed(GObject *object) {
    G_OBJECT_CLASS(lumo_frames_parent_class)->constructed(object);
    // This is a construct property. Its default is applied after init.
    // Preroll and the first clocked render can refer to the same buffer.
    g_object_set(object, "show-preroll-frame", FALSE, NULL);
}

static void lumo_frames_class_init(LumoFramesClass *klass) {
    G_OBJECT_CLASS(klass)->constructed = frames_constructed;
    sample_signal = g_signal_new("lumo-sample", G_TYPE_FROM_CLASS(klass), G_SIGNAL_RUN_LAST,
                                 0, NULL, NULL, g_cclosure_marshal_VOID__BOXED,
                                 G_TYPE_NONE, 1, GST_TYPE_SAMPLE);
    GstElementClass *element = GST_ELEMENT_CLASS(klass);
    gst_element_class_add_static_pad_template(element, &video_pad);
    gst_element_class_set_static_metadata(element, "Lumo test frames", "Sink/Video",
                                          "Forward clocked I420 test pictures", "Lumo TV");
    GstBaseSinkClass *base = GST_BASE_SINK_CLASS(klass);
    base->preroll = preroll;
    base->stop = stop_video;
    base->unlock = interrupt_video;
    base->unlock_stop = resume_video;
    base->wait_event = video_event;
#ifdef LUMO_TIMED_AUDIO
    base->event = video_segment;
#endif
    klass->set_info = describe;
    klass->show_frame = show;
}

static void lumo_frames_init(LumoFrames *self) {
    self->wire.fd = -1;
    gst_base_sink_set_sync(GST_BASE_SINK(self), TRUE);
    gst_base_sink_set_last_sample_enabled(GST_BASE_SINK(self), FALSE);
}

typedef struct {
    GstBaseSink parent;
    guint64 bytes;
    gboolean nonzero;
#ifdef LUMO_AUDIO_AHEAD
    gboolean invalid;
#endif
#ifdef LUMO_TIMED_AUDIO
    Wire wire;
#endif
} LumoCount;
typedef GstBaseSinkClass LumoCountClass;
G_DEFINE_TYPE(LumoCount, lumo_count, GST_TYPE_BASE_SINK)

static GstStaticPadTemplate audio_pad = GST_STATIC_PAD_TEMPLATE(
    "sink", GST_PAD_SINK, GST_PAD_ALWAYS, GST_STATIC_CAPS(
        "audio/x-raw, format=(string)S16LE, layout=(string)interleaved, "
        "channels=(int)2, rate=(int)48000"));

static gboolean clear_count(GstBaseSink *sink) {
    LumoCount *self = (LumoCount *)sink;
#ifdef LUMO_TIMED_AUDIO
    close_wire(&self->wire);
    g_atomic_int_set(&self->wire.cancel, FALSE);
#endif
#ifdef LUMO_AUDIO_AHEAD
    self->invalid = FALSE;
#endif
    self->bytes = 0;
    self->nonzero = FALSE;
    return TRUE;
}

#ifdef LUMO_TIMED_AUDIO
static gboolean audio_segment(GstBaseSink *sink, GstEvent *event) {
#ifdef LUMO_AUDIO_AHEAD
    if (GST_EVENT_TYPE(event) == GST_EVENT_SEGMENT) {
        // autoaudiosink can set child properties during startup. Schedule
        // only this sink early, after selection but before the first buffer.
        // Keep the segment, the pipeline clock and all timestamps intact.
        gst_base_sink_set_sync(sink, TRUE);
        gst_base_sink_set_ts_offset(sink, -(gint64)AUDIO_LEAD);
        ((LumoCount *)sink)->wire.next_start = 0;
    }
#endif
    return timed_event(&((LumoCount *)sink)->wire, sink, event,
                       GST_BASE_SINK_CLASS(lumo_count_parent_class));
}

static gboolean interrupt_audio(GstBaseSink *sink) {
    g_atomic_int_set(&((LumoCount *)sink)->wire.cancel, TRUE);
    return TRUE;
}

static gboolean resume_audio(GstBaseSink *sink) {
    g_atomic_int_set(&((LumoCount *)sink)->wire.cancel, FALSE);
    return TRUE;
}
#endif

static GstFlowReturn count_audio(GstBaseSink *sink, GstBuffer *buffer) {
    LumoCount *self = (LumoCount *)sink;
    gsize size = gst_buffer_get_size(buffer);
#ifdef LUMO_AUDIO_AHEAD
    // A source can send EOS after a flow error. Never turn a rejected
    // stream into an instruction to drain already queued samples.
    if (size && (self->invalid || size % 4 || !check_ahead(&self->wire, sink, buffer, size))) {
        self->invalid = TRUE;
        close_wire(&self->wire);
        return GST_FLOW_ERROR;
    }
#endif
    if (size % 4 || size > G_MAXUINT64 - self->bytes)
        return GST_FLOW_ERROR;
#ifdef LUMO_TIMED_AUDIO
    if (size && !timed_audio(&self->wire, sink, buffer, size, &self->nonzero))
        return GST_FLOW_ERROR;
#else
    if (size && !self->nonzero && !GST_BUFFER_FLAG_IS_SET(buffer, GST_BUFFER_FLAG_GAP)) {
        GstMapInfo map = GST_MAP_INFO_INIT;
        if (!gst_buffer_map(buffer, &map, GST_MAP_READ))
            return GST_FLOW_ERROR;
        for (gsize i = 0; i < map.size; i++) {
            if (map.data[i]) {
                self->nonzero = TRUE;
                break;
            }
        }
        gst_buffer_unmap(buffer, &map);
    }
#endif
    self->bytes += size;
    return GST_FLOW_OK;
}

static GstFlowReturn audio_event(GstBaseSink *sink, GstEvent *event) {
    GstFlowReturn result = GST_BASE_SINK_CLASS(lumo_count_parent_class)->wait_event(sink, event);
    if (result == GST_FLOW_OK && GST_EVENT_TYPE(event) == GST_EVENT_EOS) {
        LumoCount *self = (LumoCount *)sink;
#ifdef LUMO_AUDIO_AHEAD
        if (self->invalid)
            return result;
#endif
#ifdef LUMO_TIMED_AUDIO
        timed_end(&self->wire, PCM_BLOCK);
        close_wire(&self->wire);
#endif
        guint8 record[16] = {'L', 'W', 'A', '1'};
        guint64 total = GUINT64_TO_LE(self->bytes);
        memcpy(record + 4, &total, sizeof total);
        record[12] = self->nonzero ? 1 : 0;
        int fd = connect_ui(TOTALS);
        if (fd >= 0) {
            deliver(fd, record, sizeof record, NULL);
            close(fd);
        }
        clear_count(sink);
    }
    return result;
}

static void lumo_count_class_init(LumoCountClass *klass) {
    GstElementClass *element = GST_ELEMENT_CLASS(klass);
    gst_element_class_add_static_pad_template(element, &audio_pad);
    gst_element_class_set_static_metadata(element, "Lumo silent count", "Sink/Audio",
                                          "Count clocked stereo test data", "Lumo TV");
    klass->start = clear_count;
    klass->stop = clear_count;
    klass->render = count_audio;
    klass->wait_event = audio_event;
#ifdef LUMO_TIMED_AUDIO
    klass->event = audio_segment;
    klass->unlock = interrupt_audio;
    klass->unlock_stop = resume_audio;
#endif
}

static void lumo_count_init(LumoCount *self) {
#ifdef LUMO_TIMED_AUDIO
    self->wire.fd = -1;
#endif
    gst_base_sink_set_sync(GST_BASE_SINK(self), TRUE);
    gst_base_sink_set_last_sample_enabled(GST_BASE_SINK(self), FALSE);
}

static gboolean load_lab(GstPlugin *plugin) {
    return gst_element_register(plugin, "lumoframes", GST_RANK_NONE, lumo_frames_get_type()) &&
           gst_element_register(plugin, "lumocount", GST_RANK_PRIMARY + 256, lumo_count_get_type());
}

#ifndef PACKAGE
#define PACKAGE "lumo-offline-lab"
#endif
GST_PLUGIN_DEFINE(GST_VERSION_MAJOR, GST_VERSION_MINOR, lumolab, "Offline Lumo playback tests",
                  load_lab, "1.0", "GPL", PACKAGE, "Lumo TV")
