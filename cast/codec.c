// SPDX-License-Identifier: GPL-2.0-or-later
// The Rust player owns decoder lifetimes and scheduling. Keep all layout
// dependencies on AVCodecContext, AVPacket and AVFrame in this adapter.
#include <libavcodec/avcodec.h>
#include <libavutil/imgutils.h>
#include <libavutil/log.h>
#include <errno.h>
#include <stdint.h>
#include <string.h>

// 1920 pixels in one direction and so many in the other. The TV's own decoder
// has no room for H.264 with more than 1088 rows, so upright movies from phones
// come here, and either side can be the long one. Both ways a picture has the
// same number of bytes.
//
// With nothing beside them our processors manage 43 pictures of 720x1280 in a
// second, but only 17 to 27 of 1080x1920 (measured on the TV), and a phone films
// 30. Such a movie is not refused: with its sound and some pictures left out it
// is better than an error. Apps that ask first hear no and can send another
// form, see `Code::rate`.
static int fits(int width, int height, int across) {
    const int longer = width > height ? width : height;
    const int shorter = width > height ? height : width;
    return shorter > 0 && longer <= 1920 && shorter <= across;
}

// Check coded macroblocks before FFmpeg allocates its working planes. A
// cropped visible rectangle or a pixel count alone does not bound both
// axes. Leave room for the eight padded rows in a 1080-line picture.
static enum AVPixelFormat choose_format(AVCodecContext *ctx, const enum AVPixelFormat *formats) {
    if (!fits(ctx->coded_width, ctx->coded_height, 1088))
        return AV_PIX_FMT_NONE;
    for (; *formats != AV_PIX_FMT_NONE; ++formats) {
        if (*formats == AV_PIX_FMT_YUV420P || *formats == AV_PIX_FMT_YUVJ420P)
            return *formats;
    }
    return AV_PIX_FMT_NONE;
}

void lumo_h264_quiet(void) {
    av_log_set_level(AV_LOG_QUIET);
}

AVCodecContext *lumo_h264_open(void) {
    const AVCodec *codec = avcodec_find_decoder(AV_CODEC_ID_H264);
    if (!codec) return NULL;
    AVCodecContext *ctx = avcodec_alloc_context3(codec);
    if (!ctx) return NULL;
    // One for each processor of the TV. With three it manages 33 pictures of 720x1280 in a second,
    // too few for a movie with 30. Sound and the threads that hand pictures on go before these.
    ctx->thread_count = 4;
    ctx->thread_type = FF_THREAD_FRAME | FF_THREAD_SLICE;
    ctx->get_format = choose_format;
    ctx->max_pixels = 1920 * 1088;
    ctx->err_recognition = AV_EF_EXPLODE;
    ctx->pkt_timebase = (AVRational){1, 1000000};
    if (avcodec_open2(ctx, codec, NULL) < 0) avcodec_free_context(&ctx);
    return ctx;
}

// Less work for the packets from now on, or all of it again: no deblocking. On the TV that is 24
// pictures of 1080x1920 in a second instead of 21. Edges of blocks can show until the next key
// picture. FFmpeg hands this on to its threads with each packet.
void lumo_h264_hurry(AVCodecContext *ctx, int is_late) {
    ctx->skip_loop_filter = is_late ? AVDISCARD_ALL : AVDISCARD_DEFAULT;
}

int lumo_h264_push(AVCodecContext *ctx, const uint8_t *bytes, int length, int64_t pts) {
    if (!length) return avcodec_send_packet(ctx, NULL);
    AVPacket *packet = av_packet_alloc();
    if (!packet) return AVERROR(ENOMEM);
    // av_new_packet includes FFmpeg's zero padding after the last byte.
    int status = av_new_packet(packet, length);
    if (status >= 0) {
        memcpy(packet->data, bytes, length);
        packet->pts = pts;
        status = avcodec_send_packet(ctx, packet);
    }
    av_packet_free(&packet);
    return status;
}

int lumo_h264_next(AVCodecContext *ctx, AVFrame **out, int64_t *pts, int shape[6]) {
    AVFrame *frame = av_frame_alloc();
    if (!frame) return -1;
    int status = avcodec_receive_frame(ctx, frame);
    if (status < 0 || (frame->format != AV_PIX_FMT_YUV420P && frame->format != AV_PIX_FMT_YUVJ420P)) {
        av_frame_free(&frame);
        return (status == AVERROR(EAGAIN) || status == AVERROR_EOF) ? 0 : -1;
    }
    *pts = frame->pts;
    shape[0] = frame->width;
    shape[1] = frame->height;
    shape[2] = frame->color_range == AVCOL_RANGE_JPEG || frame->format == AV_PIX_FMT_YUVJ420P;
    shape[3] = frame->colorspace == AVCOL_SPC_SMPTE170M || frame->colorspace == AVCOL_SPC_BT470BG;
    // Use the ratio belonging to this picture, even after a sequence change.
    shape[4] = frame->sample_aspect_ratio.num;
    shape[5] = frame->sample_aspect_ratio.den;
    *out = frame;
    return 1;
}

int lumo_h264_copy(const AVFrame *frame, uint8_t *pixels, int length) {
    return av_image_copy_to_buffer(pixels, length, (const uint8_t *const *)frame->data,
        frame->linesize, AV_PIX_FMT_YUV420P, frame->width, frame->height, 1);
}

// The writer maps one fixed-size I420 slot before it accepts any
// compressed input. Check the visible planes against their FFmpeg
// allocations before writing the complete picture into that slot.
int lumo_h264_pack(const AVFrame *frame, uint8_t *to, int length, int width, int height) {
    if (!fits(width, height, 1080) || ((width | height) & 1) ||
        frame->width != width || frame->height != height ||
        (frame->format != AV_PIX_FMT_YUV420P && frame->format != AV_PIX_FMT_YUVJ420P) ||
        length != width * height * 3 / 2)
        return -EINVAL;
    int packed = 1;
    size_t lengths[3];
    for (int p = 0; p < 3; ++p) {
        const int row = p ? width / 2 : width;
        const int rows = p ? height / 2 : height;
        const int64_t stride = frame->linesize[p];
        const AVBufferRef *buffer = av_frame_get_plane_buffer(frame, p);
        if (!buffer || !buffer->data || !frame->data[p] || (stride > -row && stride < row))
            return -EINVAL;
        // Validate both ends of the visible rectangle, including a
        // bottom-up frame, before allowing even the repacking path.
        const uintptr_t first = (uintptr_t)frame->data[p] - (uintptr_t)buffer->data;
        if (first > buffer->size || (size_t)row > buffer->size - first)
            return -EINVAL;
        const int64_t distance = stride * (rows - 1);
        if (distance < 0 ? (uint64_t)-distance > first
                         : (uint64_t)distance > buffer->size - first - row)
            return -EINVAL;
        if (stride != row) packed = 0;
        lengths[p] = (size_t)row * rows;
    }
    if (!packed)
        return lumo_h264_copy(frame, to, length);
    for (int p = 0; p < 3; ++p) {
        memcpy(to, frame->data[p], lengths[p]);
        to += lengths[p];
    }
    return length;
}
