// SPDX-License-Identifier: GPL-2.0-or-later
// GStreamer elements that give a film of a web page to the TV's base instead of decoding and
// drawing it. `door.c` does the talking.
//
// WebKit has a way to play films without touching their pictures. It leaves a hole in the page
// and expects two elements with fixed names, `rialtomsevideosink` and `rialtomseaudiosink`, see
// GStreamerQuirkRialto.cpp and GStreamerHolePunchQuirkRialto.cpp there. These are elements of
// our own under those names, so WebKit needs no change for them. Nothing here is from Rialto.
//
// Both are bins around one `LumoTrack`: the parser for their code before the pictures and
// converters before the sound, which the track then mixes to stereo. WebKit offers a page what the
// templates below say. A track is no GstBaseSink. That one stops at the first buffer of a paused
// film, but the TV's decoder shows no picture before it has several, and the clock is the base's
// anyway.
#include "door.h"
#include "pieces.h"
#include "references.h"
#include <string.h>

// What the TV's decoder manages, as in line/src/cast/video.rs. In H.264 it is 1920x1080 with 60
// pictures per second, which is level 4.2, and in HEVC it is 3840x2160 with 60, level 5.1. The
// base looks at the size and the rate of each film once more.
#define H264_PROFILES \
    "profile=(string){constrained-baseline,baseline,main,constrained-high,progressive-high,high},"
#define H264_LIMITS H264_PROFILES "level=(string){1,1b,1.1,1.2,1.3,2,2.1,2.2,3,3.1,3.2,4,4.1,4.2}"
// Many films in 1920x1080 name a higher level only because their pictures refer to more than four
// others. So here the size decides, and references.c looks at the film itself.
#define H264_WITH_MORE_REFERENCES \
    H264_PROFILES "level=(string){5,5.1,5.2},width=(int)[1,1920],height=(int)[1,1920]"
#define HEVC_LIMITS \
    "profile=(string){main,main-10}," \
    "level=(string){1,2,2.1,3,3.1,4,4.1,5,5.1}"
// In VP9 a picture that is not shown has no time of its own, so it has to stay in one piece with
// the next.
#define VP9_LIMITS "alignment=(string)super-frame,profile=(string)0"
#define PICTURE_CAPS(form)                                                                         \
    "video/x-h264," form "alignment=au," H264_LIMITS ";"                                           \
    "video/x-h264," form "alignment=au," H264_WITH_MORE_REFERENCES ";"                             \
    "video/x-h265," form "alignment=au," HEVC_LIMITS ";"                                           \
    "video/x-vp9," VP9_LIMITS
// A base that also plays VP8 says so with this word in LUMO_MOVIE_ALSO. The first one that takes
// films does not.
#define VP8 "vp8"
#define VP8_CAPS "video/x-vp8"
#define MOST_CHANNELS 8
#define PLAIN "audio/x-raw,format=S16LE,layout=interleaved,rate=48000,channels=(int)[1,8]"

static GstStaticPadTemplate film_pictures_in = GST_STATIC_PAD_TEMPLATE(
    "sink", GST_PAD_SINK, GST_PAD_ALWAYS, GST_STATIC_CAPS(PICTURE_CAPS("")));
static GstStaticPadTemplate film_sound_in = GST_STATIC_PAD_TEMPLATE(
    "sink", GST_PAD_SINK, GST_PAD_ALWAYS, GST_STATIC_CAPS("audio/x-raw"));
static GstStaticPadTemplate track_in[TRACKS] = {
    GST_STATIC_PAD_TEMPLATE("sink", GST_PAD_SINK, GST_PAD_ALWAYS,
                            GST_STATIC_CAPS(PICTURE_CAPS("stream-format=byte-stream,") ";"
                                            VP8_CAPS)),
    GST_STATIC_PAD_TEMPLATE("sink", GST_PAD_SINK, GST_PAD_ALWAYS, GST_STATIC_CAPS(PLAIN)),
};

// The codes of pictures, by their numbers in line/src/cast/video.rs. The decoder has nothing but
// the pictures, so a parser repeats the settings of the stream in each key frame. A picture in VP9
// or VP8 has them already.
static const struct {
    const char *caps, *parser;
} codes[] = {{"video/x-h264", "h264parse"},
             {"video/x-h265", "h265parse"},
             {"video/x-vp9", NULL},
             {VP8_CAPS, NULL}};
enum { H264 }; // the first of them

GST_DEBUG_CATEGORY_STATIC(lumo_movie);
#define GST_CAT_DEFAULT lumo_movie

// The gain of a sample in fixed point, and 3, 6 and 9 dB less.
enum { UNITY = 4096, LESS_3 = 2896, LESS_6 = 2048, LESS_9 = 1448 };

// What the left and the right speaker play of a channel.
typedef struct {
    gint left, right;
} Share;

// The shares of the speakers of a cinema, in the order of GStreamer's channel masks. This is the
// usual mix of the studios, ITU-R BS.775: the center, with nearly all speech, and the surround
// speakers 3 dB below the front, and no bass channel. All of it comes 3 dB lower than that, so that
// few places exceed the range. GStreamer's own mix avoids that for certain, and speech gets far too
// quiet.
static const Share shares[] = {
    {LESS_3, 0},      {0, LESS_3}, // front
    {LESS_6, LESS_6}, {0, 0},      // center and bass
    {LESS_6, 0},      {0, LESS_6}, // behind
    {LESS_3, 0},      {0, LESS_3}, // front, beside the center
    {LESS_9, LESS_9}, {0, 0},      // behind in the middle, and a second bass
    {LESS_6, 0},      {0, LESS_6}, // at the sides
};

typedef struct {
    GstElement element;
    TrackKind kind;
    GstPad *pad;
    // The object's lock is for these three.
    Film *film;
    gboolean waits; // for the first data, before the state change is over
    guint32 ended;  // the number of the end that this track has played to, or 0
    // Only the thread that delivers the data uses these.
    GstSegment segment;
    gboolean has_failed;
    gboolean needs_transform;
    int code; // of pictures
    guint channels;
    Share shares[MOST_CHANNELS];
    gint gain; // the only one of these that any thread may change
} LumoTrack;
typedef struct {
    GstElementClass parent;
} LumoTrackClass;
G_DEFINE_TYPE(LumoTrack, lumo_track, GST_TYPE_ELEMENT)

static void post(LumoTrack *self, GstMessage *message) {
    gst_element_post_message(GST_ELEMENT(self), message);
}

// The first data is on its way to the base, so a waiting state change is over.
static void settle(LumoTrack *self) {
    GstElement *element = GST_ELEMENT(self);
    GST_OBJECT_LOCK(self);
    GstState before = GST_STATE(element), next = GST_STATE_PENDING(element);
    gboolean is_over = self->waits && !GST_PAD_IS_FLUSHING(self->pad);
    if (is_over)
        self->waits = FALSE;
    is_over = is_over && (next == GST_STATE_PAUSED || next == GST_STATE_PLAYING);
    if (is_over) {
        GST_STATE(element) = next;
        GST_STATE_NEXT(element) = GST_STATE_PENDING(element) = GST_STATE_VOID_PENDING;
        GST_STATE_RETURN(element) = GST_STATE_CHANGE_SUCCESS;
        if (next == GST_STATE_PLAYING)
            film_play(self->film, TRUE);
    }
    GST_OBJECT_UNLOCK(self);
    if (!is_over)
        return;
    GstObject *source = GST_OBJECT(self);
    gboolean plays = next == GST_STATE_PLAYING;
    if (!plays || before == GST_STATE_READY)
        post(self, gst_message_new_state_changed(source, before, GST_STATE_PAUSED,
                                                 plays ? next : GST_STATE_VOID_PENDING));
    post(self, gst_message_new_async_done(source, GST_CLOCK_TIME_NONE));
    if (plays)
        post(self, gst_message_new_state_changed(source, GST_STATE_PAUSED, next,
                                                 GST_STATE_VOID_PENDING));
    GST_STATE_BROADCAST(element);
}

static GstFlowReturn check(LumoTrack *self, GstFlowReturn flow) {
    if (flow == GST_FLOW_ERROR && !self->has_failed) {
        self->has_failed = TRUE;
        GST_ELEMENT_ERROR(self, STREAM, DECODE, ("The TV does not play this film."), (NULL));
    }
    return flow == GST_FLOW_CUSTOM_SUCCESS ? GST_FLOW_OK : flow;
}

// Microseconds of the film. A seek begins with pictures from before its place.
static gint64 film_time(const GstSegment *segment, GstClockTime time) {
    guint64 at = 0;
    int sign = gst_segment_to_stream_time_full(segment, GST_FORMAT_TIME, time, &at);
    if (!sign)
        at = time;
    return (sign < 0 ? -1 : 1) * (gint64)(at / GST_USECOND);
}

static void hear_channels(LumoTrack *self, const GstCaps *caps) {
    const GstStructure *format = gst_caps_get_structure(caps, 0);
    gint channels = 0;
    guint64 mask = 0;
    gst_structure_get_int(format, "channels", &channels);
    gst_structure_get(format, "channel-mask", GST_TYPE_BITMASK, &mask, NULL);
    self->channels = (guint)CLAMP(channels, 1, MOST_CHANNELS);
    self->shares[0] = (Share){UNITY, self->channels == 1 ? UNITY : 0};
    self->shares[1] = (Share){0, UNITY};
    // Every channel has the next place that the mask names. Without a mask they are in the order of
    // the table, and a place that it does not have is heard from both sides.
    for (guint i = 0, place = 0; self->channels > 2 && i < self->channels; i++, place++) {
        while (mask && place < 64 && !(mask >> place & 1))
            place++;
        self->shares[i] = place < G_N_ELEMENTS(shares) ? shares[place] : (Share){LESS_9, LESS_9};
    }
}

static guint16 cut(gint64 value) {
    return (guint16)CLAMP(value / UNITY, G_MININT16, G_MAXINT16);
}

// Mix whole samples of all channels to two of them, four bytes for each.
static void copy_sound(const LumoTrack *self, guint8 *to, const guint8 *from, gsize count) {
    gint gain = g_atomic_int_get(&self->gain);
    Share now[MOST_CHANNELS];
    if (self->channels == 2 && gain == UNITY) {
        memcpy(to, from, count * 4);
        return;
    }
    for (guint i = 0; i < self->channels; i++)
        now[i] = (Share){(gint)((gint64)self->shares[i].left * gain / UNITY),
                         (gint)((gint64)self->shares[i].right * gain / UNITY)};
    for (; count; count--, to += 4) {
        gint64 left = 0, right = 0;
        for (guint i = 0; i < self->channels; i++, from += 2) {
            gint value = (gint16)GST_READ_UINT16_LE(from);
            left += (gint64)value * now[i].left;
            right += (gint64)value * now[i].right;
        }
        GST_WRITE_UINT16_LE(to, cut(left));
        GST_WRITE_UINT16_LE(to + 2, cut(right));
    }
}

static GstFlowReturn put_sound(LumoTrack *self, const GstMapInfo *map, Times times) {
    GstFlowReturn flow = GST_FLOW_OK;
    gint64 first = times.pts;
    gsize wide = self->channels * 2, whole = map->size / wide;
    for (gsize at = 0, count; at < whole && flow == GST_FLOW_OK; at += count) {
        count = MIN(whole - at, MOST_SOUND / 4);
        Packet *packet = packet_new(count * 4);
        copy_sound(self, packet_data(packet), map->data + at * wide, count);
        // One sample at 48 kHz is 125 / 6 microseconds.
        times.pts = first + (gint64)(at * 125 / 6);
        times.end = first + (gint64)((at + count) * 125 / 6);
        flow = film_put(self->film, SOUND, packet, &times);
    }
    return flow;
}

static GstFlowReturn take(GstPad *pad, GstObject *parent, GstBuffer *buffer) {
    LumoTrack *self = (LumoTrack *)parent;
    GstClockTime pts = GST_BUFFER_PTS_IS_VALID(buffer) ? GST_BUFFER_PTS(buffer)
                                                       : GST_BUFFER_DTS(buffer);
    GstFlowReturn flow = GST_FLOW_OK;
    GstMapInfo map;
    if (GST_CLOCK_TIME_IS_VALID(pts) && gst_buffer_map(buffer, &map, GST_MAP_READ)) {
        Times times = {.origin = film_time(&self->segment, self->segment.start),
                       .pts = film_time(&self->segment, pts),
                       .is_key = !GST_BUFFER_FLAG_IS_SET(buffer, GST_BUFFER_FLAG_DELTA_UNIT)};
        times.end = times.pts;
        if (GST_BUFFER_DURATION_IS_VALID(buffer))
            times.end += (gint64)(GST_BUFFER_DURATION(buffer) / GST_USECOND);
        if (self->kind == SOUND) {
            flow = put_sound(self, &map, times);
        } else if (self->needs_transform || map.size < 4 || map.size > MOST_PICTURE ||
                   (self->code == H264 && times.is_key && !references_fit(map.data, map.size))) {
            film_fail(self->film);
            flow = GST_FLOW_ERROR;
        } else {
            Packet *packet = packet_new(map.size);
            memcpy(packet_data(packet), map.data, map.size);
            flow = film_put(self->film, PICTURES, packet, &times);
        }
        gst_buffer_unmap(buffer, &map);
    } else {
        GST_WARNING_OBJECT(pad, "left out a buffer without a time");
    }
    gst_buffer_unref(buffer);
    if (flow == GST_FLOW_OK)
        settle(self);
    return check(self, flow);
}

static int code_of(const GstCaps *caps) {
    const GstStructure *format = gst_caps_get_structure(caps, 0);
    for (guint code = 0; code < G_N_ELEMENTS(codes); code++)
        if (gst_structure_has_name(format, codes[code].caps))
            return (int)code;
    return -1;
}

static void read_format(LumoTrack *self, GstCaps *caps) {
    const GstStructure *format = gst_caps_get_structure(caps, 0);
    gint width = 0, height = 0, wide = 1, high = 1;
    gst_structure_get_int(format, "width", &width);
    gst_structure_get_int(format, "height", &height);
    gst_structure_get_fraction(format, "pixel-aspect-ratio", &wide, &high);
    if (width > 0 && height > 0 && wide > 0 && high > 0)
        width = (gint)gst_util_uint64_scale_int_round((guint64)width, wide, high);
    self->code = code_of(caps);
    film_pictures_are(self->film, self->code, (guint)MAX(width, 0), (guint)MAX(height, 0));
}

static void flush(LumoTrack *self) {
    film_flush(self->film, self->kind);
    GST_OBJECT_LOCK(self);
    self->waits = TRUE;
    self->ended = 0;
    GST_OBJECT_UNLOCK(self);
    gst_element_lost_state(GST_ELEMENT(self));
}

// Runs in another thread. WebKit leaves out an end that the pads of both bins below do not know of,
// as one from before a jump. A pad knows of it when the thread that delivers has come back out of
// `hear` and of the bin, so this waits for that. A jump in between has taken the end back.
static void tell_end(GstObject *track, gpointer number) {
    GstObject *bin = gst_object_get_parent(track);
    GstPad *pad = bin ? gst_element_get_static_pad(GST_ELEMENT(bin), "sink") : NULL;
    if (pad) {
        GST_PAD_STREAM_LOCK(pad);
        // A seek and a second end may both precede this callback. Only the
        // serialized event that the outer pad still holds may finish playback.
        GstEvent *end = gst_pad_get_sticky_event(pad, GST_EVENT_EOS, 0);
        gboolean is_known = end && !GST_PAD_IS_FLUSHING(pad) && GST_PAD_IS_EOS(pad) &&
                            gst_event_get_seqnum(end) == GPOINTER_TO_UINT(number);
        gst_clear_event(&end);
        GST_PAD_STREAM_UNLOCK(pad);
        if (is_known) {
            GstMessage *message = gst_message_new_eos(track);
            gst_message_set_seqnum(message, GPOINTER_TO_UINT(number));
            post((LumoTrack *)track, message);
        }
    }
    gst_clear_object(&pad);
    gst_clear_object(&bin);
}

static gboolean hear(GstPad *pad, GstObject *parent, GstEvent *event) {
    LumoTrack *self = (LumoTrack *)parent;
    GstClockTime from, length;
    GstCaps *caps;
    gboolean seeks, fine = TRUE;
    switch (GST_EVENT_TYPE(event)) {
    case GST_EVENT_FLUSH_START:
        flush(self);
        break;
    case GST_EVENT_FLUSH_STOP:
        gst_event_parse_flush_stop(event, &seeks);
        gst_segment_init(&self->segment, GST_FORMAT_TIME);
        self->has_failed = FALSE;
        film_flushed(self->film, self->kind, seeks);
        break;
    case GST_EVENT_STREAM_START:
        self->needs_transform = FALSE;
        film_stream(self->film, self->kind);
        break;
    case GST_EVENT_TAG:
        // WebKit can swap the advertised width and height. The decoder
        // below the page still draws the coded image. Reject the first
        // affected buffer so the app can request a corrected rendition.
        // A seek and unrelated tags leave the track's transform intact.
        if (self->kind == PICTURES) {
            GstTagList *tags;
            gchar *orientation = NULL;
            gst_event_parse_tag(event, &tags);
            if (gst_tag_list_get_string(tags, GST_TAG_IMAGE_ORIENTATION, &orientation)) {
                self->needs_transform = !g_str_equal(orientation, "rotate-0");
                g_free(orientation);
            }
        }
        break;
    case GST_EVENT_CAPS:
        gst_event_parse_caps(event, &caps);
        if (self->kind == PICTURES)
            read_format(self, caps);
        else
            hear_channels(self, caps);
        break;
    case GST_EVENT_SEGMENT:
        gst_event_copy_segment(event, &self->segment);
        fine = self->segment.format == GST_FORMAT_TIME;
        break;
    case GST_EVENT_GAP:
        gst_event_parse_gap(event, &from, &length);
        if (GST_CLOCK_TIME_IS_VALID(length))
            from += length;
        film_gap(self->film, self->kind, film_time(&self->segment, from));
        settle(self);
        break;
    case GST_EVENT_EOS:
        settle(self);
        fine = check(self, film_end(self->film, self->kind)) == GST_FLOW_OK;
        if (fine) {
            guint32 number = gst_event_get_seqnum(event);
            GST_OBJECT_LOCK(self);
            self->ended = number;
            GST_OBJECT_UNLOCK(self);
            gst_object_call_async(parent, tell_end, GUINT_TO_POINTER(number));
        }
        break;
    case GST_EVENT_CUSTOM_DOWNSTREAM_OOB:
        // WebKit asks this way for another speed. The base has only one, and the page should
        // know.
        fine = !gst_event_has_name(event, "custom-instant-rate-change");
        break;
    default:
        break;
    }
    (void)pad;
    gst_event_unref(event);
    return fine;
}

static gboolean answer(GstElement *element, GstQuery *query) {
    LumoTrack *self = (LumoTrack *)element;
    GstFormat format;
    if (GST_QUERY_TYPE(query) != GST_QUERY_POSITION)
        return GST_ELEMENT_CLASS(lumo_track_parent_class)->query(element, query);
    gst_query_parse_position(query, &format, NULL);
    gint64 position = 0;
    GST_OBJECT_LOCK(self);
    gboolean known =
        format == GST_FORMAT_TIME && self->film && film_position(self->film, &position);
    GST_OBJECT_UNLOCK(self);
    if (known)
        gst_query_set_position(query, format, MAX(position, 0) * (gint64)GST_USECOND);
    return known;
}

// A seek reaches the source through the sinks.
static gboolean pass_up(GstElement *element, GstEvent *event) {
    if (GST_EVENT_IS_UPSTREAM(event))
        return gst_pad_push_event(((LumoTrack *)element)->pad, event);
    return GST_ELEMENT_CLASS(lumo_track_parent_class)->send_event(element, event);
}

static GstStateChangeReturn change(GstElement *element, GstStateChange step) {
    LumoTrack *self = (LumoTrack *)element;
    GstStateChangeReturn result = GST_STATE_CHANGE_SUCCESS;
    gboolean waits = FALSE;
    guint32 ended = 0;
    switch (step) {
    case GST_STATE_CHANGE_READY_TO_PAUSED:
        gst_segment_init(&self->segment, GST_FORMAT_TIME);
        self->has_failed = FALSE;
        self->film = film_join(element, self->kind);
        self->waits = waits = TRUE;
        self->ended = 0;
        break;
    case GST_STATE_CHANGE_PAUSED_TO_PLAYING:
        GST_OBJECT_LOCK(self);
        if (!(waits = self->waits))
            film_play(self->film, TRUE);
        ended = self->ended;
        GST_OBJECT_UNLOCK(self);
        // A pipeline forgets in a pause which tracks are over, and ends when all have said it.
        if (ended)
            gst_object_call_async(GST_OBJECT(self), tell_end, GUINT_TO_POINTER(ended));
        break;
    case GST_STATE_CHANGE_PLAYING_TO_PAUSED:
        film_play(self->film, FALSE);
        break;
    case GST_STATE_CHANGE_PAUSED_TO_READY:
        // Let go of the thread that delivers, or the pad could not close.
        film_flush(self->film, self->kind);
        break;
    default:
        break;
    }
    if (waits)
        post(self, gst_message_new_async_start(GST_OBJECT(self)));
    result = GST_ELEMENT_CLASS(lumo_track_parent_class)->change_state(element, step);
    if (step == GST_STATE_CHANGE_PAUSED_TO_READY ||
        (step == GST_STATE_CHANGE_READY_TO_PAUSED && result == GST_STATE_CHANGE_FAILURE)) {
        GST_OBJECT_LOCK(self);
        Film *film = self->film;
        self->film = NULL;
        self->waits = FALSE;
        GST_OBJECT_UNLOCK(self);
        film_leave(film, self->kind);
    }
    return waits && result == GST_STATE_CHANGE_SUCCESS ? GST_STATE_CHANGE_ASYNC : result;
}

static void lumo_track_init(LumoTrack *self) {
    self->gain = UNITY;
    self->channels = 2;
    GST_OBJECT_FLAG_SET(self, GST_ELEMENT_FLAG_SINK);
}

static void lumo_track_class_init(LumoTrackClass *class) {
    GstElementClass *element = GST_ELEMENT_CLASS(class);
    element->change_state = change;
    element->query = answer;
    element->send_event = pass_up;
    gst_element_class_set_static_metadata(element, "Track of a film", "Sink",
                                          "Gives one track to the TV's base", "Lumo TV");
}

static LumoTrack *new_track(TrackKind kind) {
    LumoTrack *self = g_object_new(lumo_track_get_type(), NULL);
    self->kind = kind;
    self->pad = gst_pad_new_from_static_template(&track_in[kind], "sink");
    gst_pad_set_chain_function(self->pad, take);
    gst_pad_set_event_function(self->pad, hear);
    // A container does not always know the profile. What it says must not contradict.
    GST_PAD_SET_ACCEPT_INTERSECT(self->pad);
    gst_element_add_pad(GST_ELEMENT(self), self->pad);
    return self;
}

// Chain the elements of a bin and put its own pad before the first one. If one is missing, the
// pad leads nowhere and WebKit reports that the film cannot be played.
static void fill(GstElement *bin, GstElement **elements, guint count) {
    GstPadTemplate *template =
        gst_element_class_get_pad_template(GST_ELEMENT_GET_CLASS(bin), "sink");
    GstPad *first = NULL;
    gboolean whole = TRUE;
    for (guint i = 0; i < count; i++)
        whole = whole && elements[i] && gst_bin_add(GST_BIN(bin), elements[i]) &&
                (!i || gst_element_link(elements[i - 1], elements[i]));
    if (whole)
        first = gst_element_get_static_pad(elements[0], "sink");
    GstPad *pad = first ? gst_ghost_pad_new_from_template("sink", first, template)
                        : gst_ghost_pad_new_no_target_from_template("sink", template);
    gst_element_add_pad(bin, pad);
    gst_clear_object(&first);
}

typedef struct {
    GstBin bin;
    LumoTrack *track;
    // Only the thread that delivers the pictures changes these.
    GstElement *parser;
    int code;
} LumoPictures;
typedef struct {
    GstBinClass parent;
} LumoPicturesClass;
G_DEFINE_TYPE(LumoPictures, lumo_pictures, GST_TYPE_BIN)

// Lead the pad of the bin to the track, through the parser for this code. The answer is false if
// the engine does not have it.
static gboolean lead(LumoPictures *self, GstPad *pad, int code) {
    GstElement *before = self->parser, *parser = NULL;
    if (codes[code].parser) {
        parser = gst_element_factory_make(codes[code].parser, NULL);
        if (!parser)
            return FALSE;
        g_object_set(parser, "config-interval", -1, NULL);
        gst_bin_add(GST_BIN(self), parser);
    }
    if (before)
        gst_element_unlink(before, GST_ELEMENT(self->track));
    if (parser)
        gst_element_link(parser, GST_ELEMENT(self->track));
    GstPad *first = gst_element_get_static_pad(parser ? parser : GST_ELEMENT(self->track), "sink");
    // The pad repeats its events for whatever comes behind it.
    gboolean fine = gst_ghost_pad_set_target(GST_GHOST_PAD(pad), first);
    gst_object_unref(first);
    if (parser)
        fine = gst_element_sync_state_with_parent(parser) && fine;
    if (before) {
        gst_element_set_state(before, GST_STATE_NULL);
        gst_bin_remove(GST_BIN(self), before);
    }
    self->parser = parser;
    self->code = code;
    return fine;
}

static gboolean hear_format(GstPad *pad, GstObject *parent, GstEvent *event) {
    LumoPictures *self = (LumoPictures *)parent;
    if (GST_EVENT_TYPE(event) == GST_EVENT_CAPS) {
        GstCaps *caps;
        gst_event_parse_caps(event, &caps);
        int code = code_of(caps);
        if (code < 0 || (code != self->code && !lead(self, pad, code))) {
            gst_event_unref(event);
            return FALSE;
        }
    }
    return gst_pad_event_default(pad, parent, event);
}

// The parser in place knows one code, so the pad answers for all of them.
static gboolean ask_format(GstPad *pad, GstObject *parent, GstQuery *query) {
    GstCaps *caps, *all;
    if (GST_QUERY_TYPE(query) != GST_QUERY_CAPS && GST_QUERY_TYPE(query) != GST_QUERY_ACCEPT_CAPS)
        return gst_pad_query_default(pad, parent, query);
    all = gst_pad_get_pad_template_caps(pad);
    if (GST_QUERY_TYPE(query) == GST_QUERY_CAPS) {
        gst_query_parse_caps(query, &caps);
        GstCaps *both = caps ? gst_caps_intersect_full(caps, all, GST_CAPS_INTERSECT_FIRST)
                             : gst_caps_ref(all);
        gst_query_set_caps_result(query, both);
        gst_caps_unref(both);
    } else {
        gst_query_parse_accept_caps(query, &caps);
        gst_query_set_accept_caps_result(query, gst_caps_can_intersect(caps, all));
    }
    gst_caps_unref(all);
    return TRUE;
}

static void lumo_pictures_init(LumoPictures *self) {
    GstElement *element = GST_ELEMENT(self);
    GstPad *pad = gst_ghost_pad_new_no_target_from_template(
        "sink", gst_element_class_get_pad_template(GST_ELEMENT_GET_CLASS(element), "sink"));
    self->track = new_track(PICTURES);
    gst_bin_add(GST_BIN(self), GST_ELEMENT(self->track));
    gst_pad_set_event_function(pad, hear_format);
    gst_pad_set_query_function(pad, ask_format);
    // Without this parser the pad leads nowhere, and WebKit reports that a film cannot be played.
    lead(self, pad, 0);
    gst_element_add_pad(element, pad);
}

static void get_pictures(GObject *object, guint id, GValue *value, GParamSpec *spec) {
    LumoTrack *track = ((LumoPictures *)object)->track;
    GST_OBJECT_LOCK(track);
    guint64 total = 0, dropped = 0;
    gboolean measured = track->film && film_pictures(track->film, &total, &dropped);
    GST_OBJECT_UNLOCK(track);
    // This version of WPE reads "rendered" as totalVideoFrames,
    // including drops. Without both fields it has no quality reading.
    GstStructure *stats = gst_structure_new("application/x-gst-base-sink-stats",
                                            "average-rate", G_TYPE_DOUBLE, 1.0,
                                            "rendered", G_TYPE_UINT64, total, NULL);
    if (measured)
        gst_structure_set(stats, "dropped", G_TYPE_UINT64, dropped, NULL);
    g_value_take_boxed(value, stats);
    (void)id;
    (void)spec;
}

static void lumo_pictures_class_init(LumoPicturesClass *class) {
    GstElementClass *element = GST_ELEMENT_CLASS(class);
    GstCaps *caps = gst_static_pad_template_get_caps(&film_pictures_in);
    if (base_offers(VP8))
        caps = gst_caps_merge(caps, gst_caps_new_empty_simple(VP8_CAPS));
    gst_element_class_add_pad_template(
        element, gst_pad_template_new("sink", GST_PAD_SINK, GST_PAD_ALWAYS, caps));
    gst_caps_unref(caps);
    G_OBJECT_CLASS(class)->get_property = get_pictures;
    // WebKit reads the numbers for getVideoPlaybackQuality from here.
    g_object_class_install_property(
        G_OBJECT_CLASS(class), 1,
        g_param_spec_boxed("stats", "Statistics", "Picture counts for this film",
                           GST_TYPE_STRUCTURE, G_PARAM_READABLE | G_PARAM_STATIC_STRINGS));
    // WebKit takes the formats that a page may ask for from elements that call themselves a
    // decoder.
    gst_element_class_set_static_metadata(element, "Pictures of a film",
                                          "Decoder/Video/Sink/Video",
                                          "Gives them to the TV's decoder", "Lumo TV");
}

typedef struct {
    GstBin bin;
    LumoTrack *track;
    gdouble volume;
    gboolean is_mute;
} LumoSound;
typedef struct {
    GstBinClass parent;
} LumoSoundClass;
G_DEFINE_TYPE(LumoSound, lumo_sound, GST_TYPE_BIN)

enum { VOLUME = 1, MUTE };

static void lumo_sound_init(LumoSound *self) {
    GstElement *convert = gst_element_factory_make("audioconvert", NULL);
    GstElement *resample = gst_element_factory_make("audioresample", NULL);
    self->volume = 1;
    self->track = new_track(SOUND);
    fill(GST_ELEMENT(self), (GstElement *[]){convert, resample, GST_ELEMENT(self->track)}, 3);
}

static void set_sound(GObject *object, guint id, const GValue *value, GParamSpec *spec) {
    LumoSound *self = (LumoSound *)object;
    GST_OBJECT_LOCK(self);
    if (id == VOLUME)
        self->volume = g_value_get_double(value);
    else
        self->is_mute = g_value_get_boolean(value);
    gint gain = self->is_mute ? 0 : (gint)(self->volume * UNITY + 0.5);
    GST_OBJECT_UNLOCK(self);
    g_atomic_int_set(&self->track->gain, gain);
    (void)spec;
}

static void get_sound(GObject *object, guint id, GValue *value, GParamSpec *spec) {
    LumoSound *self = (LumoSound *)object;
    GST_OBJECT_LOCK(self);
    if (id == VOLUME)
        g_value_set_double(value, self->volume);
    else
        g_value_set_boolean(value, self->is_mute);
    GST_OBJECT_UNLOCK(self);
    (void)spec;
}

static void lumo_sound_class_init(LumoSoundClass *class) {
    GObjectClass *object = G_OBJECT_CLASS(class);
    GstElementClass *element = GST_ELEMENT_CLASS(class);
    GParamFlags flags = G_PARAM_READWRITE | G_PARAM_STATIC_STRINGS;
    object->set_property = set_sound;
    object->get_property = get_sound;
    // The page's own volume. It reaches the speakers with the sound that follows, which is up
    // to 0.4 seconds later.
    g_object_class_install_property(
        object, VOLUME,
        g_param_spec_double("volume", "Volume", "Volume of the page", 0, 10, 1, flags));
    g_object_class_install_property(
        object, MUTE,
        g_param_spec_boolean("mute", "Mute", "Whether the page is mute", FALSE, flags));
    gst_element_class_add_static_pad_template(element, &film_sound_in);
    gst_element_class_set_static_metadata(element, "Sound of a film", "Sink/Audio",
                                          "Gives plain sound to the TV's base", "Lumo TV");
}

static gboolean start(GstPlugin *plugin) {
    GST_DEBUG_CATEGORY_INIT(lumo_movie, "lumomovie", 0, "Films for the TV's base");
    // WebKit hands over compressed films only if this one ranks above marginal.
    return gst_element_register(plugin, "rialtomsevideosink", GST_RANK_MARGINAL + 1,
                                lumo_pictures_get_type()) &&
           gst_element_register(plugin, "rialtomseaudiosink", GST_RANK_MARGINAL,
                                lumo_sound_get_type()) &&
           pieces_register(plugin);
}

#define PACKAGE "lumo-tv"
GST_PLUGIN_DEFINE(GST_VERSION_MAJOR, GST_VERSION_MINOR, lumomovie, "Films for the TV's base", start,
                  "1", "GPL", "Lumo TV", "https://lumotv.org")
