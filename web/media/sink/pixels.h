// SPDX-License-Identifier: GPL-2.0-or-later
// Reuse the reviewed I420 packing and WebKit sample signal from the lab.
#pragma once

static GstStaticPadTemplate video_pad = GST_STATIC_PAD_TEMPLATE(
    "sink", GST_PAD_SINK, GST_PAD_ALWAYS, GST_STATIC_CAPS(
        "video/x-raw, format=(string)I420, interlace-mode=(string)progressive, "
        "pixel-aspect-ratio=(fraction)1/1, width=(int)[2,1920,2], height=(int)[2,1080,2]"));

static gboolean describe(GstVideoSink *sink, GstCaps *caps, const GstVideoInfo *info) {
    LumoFrames *self = (LumoFrames *)sink;
    int w = GST_VIDEO_INFO_WIDTH(info), h = GST_VIDEO_INFO_HEIGHT(info);
    GstVideoColorimetry c;
    const char *color = gst_structure_get_string(gst_caps_get_structure(caps, 0), "colorimetry");
    // Require an explicit range and matrix. avdec_h264 can omit the
    // transfer and primaries on SDR streams (2:3:0:0). Neither field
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
static gboolean pack_plane(const GstVideoFrame *frame, guint plane, guint8 *out) {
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

static gboolean prepare_pixels(LumoFrames *self, GstBuffer *buffer) {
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
        pack_plane(&frame, 0, pixels) && pack_plane(&frame, 1, pixels + w * h) &&
        pack_plane(&frame, 2, pixels + w * h + w * h / 4);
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
