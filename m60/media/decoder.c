// SPDX-License-Identifier: GPL-2.0-or-later
// One disposable 24 fps MP4 reader. Decode AVC and AAC locally and pass
// low-delay HEVC access units to the optional lab engine. The only media
// interface is a private local socket. The parent owns all HTTP requests.
// Both endpoints are on the little-endian ARM guest. See init/avc.rs.
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/imgutils.h>
#include <libavutil/pixfmt.h>
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <libavutil/intreadwrite.h>
#include <sys/resource.h>
#include <unistd.h>

enum { RANGE = 1, PICTURE, SOUND, HEVC, MAX_AU = 2 * 1024 * 1024, FPS = 24, RATE = 48000, BLOCK = 256 * 1024, MAX_SECONDS = 10800 };
static const int64_t limit = INT64_C(32) * 1024 * 1024 * 1024;
static const AVRational pictures = {1, FPS};
static const AVRational samples = {1, RATE};

static void require(int ok) {
    if (!ok)
        _exit(1);
}

static void receive(void *dest, size_t n) {
    uint8_t *next = dest;
    while (n) {
        ssize_t got = read(STDIN_FILENO, next, n);
        require(got > 0);
        next += got;
        n -= got;
    }
}

static void send_all(const void *data, size_t n) {
    const uint8_t *next = data;
    while (n) {
        ssize_t sent = write(STDIN_FILENO, next, n);
        require(sent > 0);
        next += sent;
        n -= sent;
    }
}

struct input {
    int64_t size, offset;
    int block;
};

static int read_at(void *ctx, uint8_t *dest, int length) {
    struct input *in = ctx;
    if (in->size && in->offset >= in->size)
        return AVERROR_EOF;
    if (length <= 0)
        return AVERROR(EINVAL);
    uint32_t count = FFMIN(length, in->block);
    if (in->size)
        count = FFMIN(count, in->size - in->offset);
    uint32_t query[] = {RANGE, (uint32_t)in->offset, (uint32_t)(in->offset >> 32), count};
    send_all(query, sizeof(query));
    if (!in->size) {
        // A VOD fragment has no Content-Range. The parent can stop
        // short at a fragment boundary or return zero at the end.
        uint32_t supplied;
        receive(&supplied, sizeof(supplied));
        require(supplied <= count);
        if (!supplied)
            return AVERROR_EOF;
        count = supplied;
    }
    receive(dest, count);
    in->offset += count;
    return (int)count;
}

static int64_t reposition(void *ctx, int64_t offset, int origin) {
    struct input *in = ctx;
    if (origin == AVSEEK_SIZE)
        return in->size;
    if (offset < -in->size || offset > in->size)
        return AVERROR(EINVAL);
    switch (origin) {
    case SEEK_SET:
        break;
    case SEEK_CUR:
        offset += in->offset;
        break;
    case SEEK_END:
        offset += in->size;
        break;
    default:
        return AVERROR(EINVAL);
    }
    if (offset < 0 || offset > in->size)
        return AVERROR(EINVAL);
    return in->offset = offset;
}

static AVCodecContext *open_track(AVStream *st, enum AVCodecID expected) {
    require(st->codecpar->codec_id == expected);
    const AVCodec *codec = avcodec_find_decoder(expected);
    require(codec != NULL);
    AVCodecContext *c = avcodec_alloc_context3(codec);
    require(c != NULL && avcodec_parameters_to_context(c, st->codecpar) >= 0);
    c->thread_count = expected == AV_CODEC_ID_H264 ? 3 : 1;
    c->pkt_timebase = st->time_base;
    c->max_pixels = 1920 * 1088;
    c->err_recognition = AV_EF_EXPLODE;
    require(avcodec_open2(c, codec, NULL) >= 0);
    return c;
}

// fMP4 may group all pictures of a fragment before any of its audio.
// Park compressed packets from a track that has filled the current
// second instead of decoding whole extra seconds of pictures.
enum { MAX_PENDING = 256, MAX_PACKET_BYTES = 6 * 1024 * 1024 };
struct pending {
    AVPacket *items[MAX_PENDING];
    unsigned head, count;
};

struct movie {
    unsigned width, height, seconds, fragmented;
    AVFormatContext *demux;
    AVCodecContext *tracks[3];
    unsigned audio_count;
    struct pending pending[2];
    unsigned queued_bytes;
    AVFrame *frame;
    AVPacket *packet;
    int next_video, next_sample[2];
    uint8_t *packed;
    int16_t pcm[2][2][RATE][2];
};

static void picture(struct movie *m, int64_t pts, int second) {
    AVFrame *f = m->frame;
    if (pts < second * FPS)
        return; // keyframe preroll
    require(pts == m->next_video && pts < (second + 1) * FPS);
    require(f->width == (int)m->width && f->height == (int)m->height &&
            f->format == AV_PIX_FMT_YUV420P && f->color_range == AVCOL_RANGE_MPEG &&
            f->colorspace == AVCOL_SPC_BT709 && f->color_primaries == AVCOL_PRI_BT709 &&
            f->color_trc == AVCOL_TRC_BT709 && !(f->flags & AV_FRAME_FLAG_INTERLACED));
    int bytes = f->width * f->height * 3 / 2;
    require(av_image_copy_to_buffer(m->packed, bytes, (const uint8_t *const *)f->data, f->linesize,
                                    f->format, f->width, f->height, 1) == bytes);
    uint32_t tag = PICTURE;
    send_all(&tag, sizeof(tag));
    send_all(m->packed, bytes);
    m->next_video++;
}

static void audio(struct movie *m, int channel, int64_t pts, int second) {
    AVFrame *f = m->frame;
    require(f->format == AV_SAMPLE_FMT_FLTP && f->sample_rate == RATE &&
            f->ch_layout.nb_channels == 2 && f->nb_samples > 0 && f->nb_samples <= 2048);
    // AAC frames straddle whole seconds. Keep the tail for the next page.
    // Use the actual PTS after the demuxer applies the MP4 edit list.
    require(pts >= -RATE && pts <= m->next_sample[channel]);
    for (int i = 0; i < f->nb_samples; i++) {
        int64_t n = pts + i;
        if (n < m->next_sample[channel] || n >= RATE * m->seconds)
            continue;
        require(n < (second + 2) * RATE);
        for (int ch = 0; ch < 2; ch++) {
            float x = ((const float *)f->data[ch])[i] * 32768.0f;
            require(isfinite(x));
            m->pcm[channel][(n / RATE) & 1][n % RATE][ch] = x <= -32768  ? -32768
                                                   : x >= 32767 ? 32767
                                                                : (int16_t)lrintf(x);
        }
        m->next_sample[channel]++;
    }
}

// Generated hev1 files use four-byte lengths, one picture per packet,
// no reordered pictures and complete in-band headers on each second.
// Convert to Annex B in the guest so the model never needs an MP4 reader.
static void access_unit(struct movie *m, const AVPacket *packet, int second) {
    if (!packet)
        return;
    require(packet->pts != AV_NOPTS_VALUE && packet->pts == packet->dts &&
            packet->size > 0 && packet->size <= MAX_AU);
    AVRational base = m->demux->streams[0]->time_base;
    int64_t pts = av_rescale_q(packet->pts, base, pictures);
    if (pts < second * FPS)
        return;
    require(pts == m->next_video && pts < (second + 1) * FPS &&
            av_rescale_q(pts, pictures, base) == packet->pts);
    unsigned flags = 0, offset = 0, bytes = (unsigned)packet->size;
    while (offset < bytes) {
        require(bytes - offset >= 6);
        unsigned n = AV_RB32(packet->data + offset);
        require(n >= 2 && n <= bytes - offset - 4);
        unsigned type = (packet->data[offset + 4] >> 1) & 63;
        if (type >= 32 && type <= 34)
            flags |= 1u << (type - 32);
        if (type == 19 || type == 20)
            flags |= 8;
        AV_WB32(m->packed + offset, 1);
        memcpy(m->packed + offset + 4, packet->data + offset + 4, n);
        offset += 4 + n;
    }
    if (pts % FPS == 0)
        require((packet->flags & AV_PKT_FLAG_KEY) && flags == 15);
    uint32_t header[] = {HEVC, bytes};
    send_all(header, sizeof(header));
    send_all(m->packed, bytes);
    ++m->next_video;
}

static void feed(struct movie *m, int stream, AVPacket *packet, int second) {
    if (stream == 0 && m->width == 3840) {
        access_unit(m, packet, second);
        return;
    }
    AVCodecContext *track = m->tracks[stream];
    require(avcodec_send_packet(track, packet) >= 0);
    for (;;) {
        int result = avcodec_receive_frame(track, m->frame);
        if (result == AVERROR_EOF || result == AVERROR(EAGAIN))
            break;
        require(result == 0 && m->frame->best_effort_timestamp != AV_NOPTS_VALUE);
        int64_t pts = av_rescale_q(m->frame->best_effort_timestamp, track->pkt_timebase,
                                   stream == 0 ? pictures : samples);
        if (stream == 0)
            picture(m, pts, second);
        else
            audio(m, stream - 1, pts, second);
        av_frame_unref(m->frame);
    }
}

static int audio_ready(struct movie *m, int end) {
    for (unsigned i = 0; i < m->audio_count; i++)
        if (m->next_sample[i] < end * RATE)
            return 0;
    return 1;
}

static int needed(struct movie *m, unsigned stream, int end) {
    return stream ? m->next_sample[0] < end * RATE : m->next_video < end * FPS;
}

static void enqueue(struct movie *m, unsigned stream) {
    struct pending *q = &m->pending[stream];
    unsigned bytes = m->packet->size;
    require(q->count < MAX_PENDING && bytes <= MAX_PACKET_BYTES - m->queued_bytes);
    AVPacket *packet = av_packet_alloc();
    require(packet != NULL);
    av_packet_move_ref(packet, m->packet);
    q->items[(q->head + q->count) % MAX_PENDING] = packet;
    q->count++;
    m->queued_bytes += bytes;
}

static int dequeue(struct movie *m, int second) {
    for (unsigned stream = 0; stream < 2; stream++) {
        struct pending *q = &m->pending[stream];
        if (!q->count || !needed(m, stream, second + 1))
            continue;
        AVPacket **packet = &q->items[q->head];
        m->queued_bytes -= (*packet)->size;
        feed(m, stream, *packet, second);
        av_packet_free(packet);
        q->head = (q->head + 1) % MAX_PENDING;
        q->count--;
        return 1;
    }
    return 0;
}

static void page(struct movie *m, unsigned second) {
    require(second < m->seconds);
    if (m->next_video != (int)second * FPS) {
        // The first fragmented profile is a short VOD. On a seek the
        // parent opens a fresh process at byte zero for decoder preroll.
        if (m->fragmented) {
            require(m->next_video == 0);
            m->next_video = second * FPS;
            m->next_sample[0] = second * RATE;
        } else {
            // At zero include the encoder's initial AAC packet before the
            // first picture. Else decode one prior GOP for audio overlap.
            int64_t time = second ? av_rescale_q(second - 1, (AVRational){1, 1}, m->demux->streams[0]->time_base)
                                  : av_rescale_q(-1024, samples, m->tracks[1]->pkt_timebase);
            require(av_seek_frame(m->demux, second ? 0 : 1, time, AVSEEK_FLAG_BACKWARD) >= 0);
            if (m->tracks[0])
                avcodec_flush_buffers(m->tracks[0]);
            for (unsigned i = 1; i <= m->audio_count; i++) {
                avcodec_free_context(&m->tracks[i]);
                m->tracks[i] = open_track(m->demux->streams[i], AV_CODEC_ID_AAC);
                m->next_sample[i - 1] = second * RATE;
            }
            m->next_video = second * FPS;
        }
    }
    int end = (int)second + 1;
    while (m->next_video < end * FPS || !audio_ready(m, end)) {
        if (m->fragmented && dequeue(m, second))
            continue;
        int result = av_read_frame(m->demux, m->packet);
        if (result == AVERROR_EOF) {
            for (unsigned i = 0; i <= m->audio_count; i++)
                if (!m->fragmented || needed(m, i, end))
                    feed(m, i, NULL, second);
            break;
        }
        require(result >= 0 && (unsigned)m->packet->stream_index <= m->audio_count);
        if (m->fragmented && !needed(m, m->packet->stream_index, end)) {
            enqueue(m, m->packet->stream_index);
            continue;
        }
        feed(m, m->packet->stream_index, m->packet, second);
        av_packet_unref(m->packet);
    }
    require(m->next_video == end * FPS && audio_ready(m, end));
    uint32_t tag = SOUND;
    send_all(&tag, sizeof(tag));
    // Both stereo tracks share a timeline. Mask the change at a PCM
    // block boundary in the player, without fetching or seeking again.
    for (unsigned i = 0; i < m->audio_count; i++)
        send_all(m->pcm[i][second & 1], sizeof(m->pcm[0][0]));
}

int main(void) {
    // Leave headroom for presentation and the PCM clock. The decoder
    // works ahead of playback and can yield to either on a busy core.
    setpriority(PRIO_PROCESS, 0, 8);
    struct input in = {0};
    receive(&in.size, sizeof(in.size));
    uint32_t header[4]; // Width, duration, audio count and first requested second.
    receive(header, sizeof(header));
    require(in.size >= 0 && in.size <= limit && (header[0] == 1280 || header[0] == 1920 || header[0] == 3840));
    require(header[1] > 0 && header[1] <= MAX_SECONDS);
    struct movie *m = calloc(1, sizeof(*m));
    require(m != NULL);
    require(header[2] == 1 || header[2] == 2);
    m->audio_count = header[2];
    m->fragmented = in.size == 0;
    if (m->fragmented)
        require(header[0] == 1280 && header[1] == 8 && header[2] == 1);
    m->width = header[0];
    m->height = m->width * 9 / 16;
    m->seconds = header[1];
    m->packed = malloc(m->width == 3840 ? MAX_AU : m->width * m->height * 3 / 2);
    m->packet = av_packet_alloc();
    m->frame = av_frame_alloc();
    m->demux = avformat_alloc_context();
    // Batch contiguous UHD reads. The parent independently caps every
    // request and the sum of compressed bytes for one media page.
    in.block = m->width == 3840 ? 4 * BLOCK : BLOCK;
    uint8_t *block = av_malloc(in.block);
    require(m->packed && m->packet && m->frame && m->demux && block);
    m->demux->pb = avio_alloc_context(block, in.block, 0, &in, read_at, NULL, m->fragmented ? NULL : reposition);
    require(m->demux->pb != NULL);
    m->demux->flags |= AVFMT_FLAG_CUSTOM_IO;
    const AVInputFormat *mp4 = av_find_input_format("mov");
    require(mp4 && avformat_open_input(&m->demux, NULL, mp4, NULL) >= 0);
    require(m->demux->nb_streams == m->audio_count + 1);
    AVStream *video = m->demux->streams[0];
    require(video->codecpar->width == (int)m->width && video->codecpar->height == (int)m->height);
    // Fragmented initialization boxes need not list the complete frame
    // count. Check each timestamp and every decoded frame in picture().
    if (!m->fragmented)
        require(av_cmp_q(video->avg_frame_rate, (AVRational){FPS, 1}) == 0 &&
                video->nb_frames == FPS * m->seconds);
    if (m->width == 3840) {
        const AVCodecParameters *p = video->codecpar;
        // Some MP4 muxers leave color signaling in the HEVC bitstream.
        // Reject contradictory container fields. Only the decoder can
        // validate PQ, gamut, 10-bit samples and HDR10 metadata per frame.
        require(m->audio_count == 1 && p->codec_id == AV_CODEC_ID_HEVC &&
                (p->color_primaries == AVCOL_PRI_UNSPECIFIED || p->color_primaries == AVCOL_PRI_BT2020) &&
                (p->color_trc == AVCOL_TRC_UNSPECIFIED || p->color_trc == AVCOL_TRC_SMPTE2084) &&
                (p->color_space == AVCOL_SPC_UNSPECIFIED || p->color_space == AVCOL_SPC_BT2020_NCL) &&
                (p->color_range == AVCOL_RANGE_UNSPECIFIED || p->color_range == AVCOL_RANGE_MPEG) &&
                p->extradata_size >= 23 && p->extradata[0] == 1 && (p->extradata[21] & 3) == 3);
    } else {
        m->tracks[0] = open_track(video, AV_CODEC_ID_H264);
    }
    for (unsigned i = 1; i <= m->audio_count; i++) {
        AVStream *sound = m->demux->streams[i];
        require(sound->codecpar->ch_layout.nb_channels == 2 && sound->codecpar->sample_rate == RATE);
        m->tracks[i] = open_track(sound, AV_CODEC_ID_AAC);
    }
    page(m, header[3]);
    // The parent ends and reaps this one-movie process on every exit.
    for (;;) {
        uint32_t second;
        receive(&second, sizeof(second));
        page(m, second);
    }
}
