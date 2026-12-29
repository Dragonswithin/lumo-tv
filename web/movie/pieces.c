// SPDX-License-Identifier: GPL-2.0-or-later
// Puts the first picture of a piece of a film back into its place.
//
// A page with Media Source hands a film over in pieces of fragmented MP4. A media server mostly
// cuts them with FFmpeg, and that gives the first picture of each piece the time at which the
// piece before was over (ff_mov_write_packet in its movenc.c). This is right if the first picture
// is also the first one to be shown. In most films from a disc it is not: pictures that come
// after it belong before it. Then it has the time of one of those. WebKit keeps only one picture
// for each time and throws the first away, which is the key picture, so the image is broken until
// the next one. If the times differ by a rounding, the decoder leaves it out as too late.
//
// The header of the piece shows this. The first picture has the time of the earliest of the
// others, and between those one place is empty. `lumopieces` stands before WebKit's reader for
// MP4, see webkit.patch, and changes that one number. Everything else goes through as it is,
// without a copy of the film.
//
// The data comes from any site. All of it is checked against the end of its box before it is read,
// and a header that is not understood stays as it is. A header has to come in one part, as all
// known players hand it over. The element has no state and works in the thread that delivers.
#include "pieces.h"
#include <string.h>

// What a box has before its content: the length and the name.
enum { FRONT = 8 };
// The header of a piece with 1000 pictures and their sound has about 40 kB.
enum { LONGEST = 1024 * 1024 };
// No code shows more pictures than this before one that came earlier.
enum { MOST_BEFORE = 16 };
// Which numbers a list of pictures (trun) or its defaults (tfhd) have, ISO/IEC 14496-12, 8.8.7
// and 8.8.8.
enum {
    WITH_PLACE = 0x1, // where the data begins
    WITH_FIRST_FLAGS = 0x4,
    WITH_LENGTH = 0x100, // for each picture: how long it is shown,
    WITH_SIZE = 0x200,
    WITH_FLAGS = 0x400,
    WITH_DELAY = 0x800, // and the time from decoding it to showing it
    TRACK_WITH_PLACE = 0x1,
    TRACK_WITH_KIND = 0x2,
    TRACK_WITH_LENGTH = 0x8,
};

typedef struct {
    guint8 *at, *end;
} Span;

typedef struct {
    GArray *times;  // when each picture is shown, in units of the track
    gint64 decoded; // the time in the order of decoding after the last one
    guint8 *delay;  // of the first picture
    gboolean is_signed;
} Pictures;

static gsize left(const Span *span) { return (gsize)(span->end - span->at); }

static guint32 take(Span *span) {
    guint32 value = GST_READ_UINT32_BE(span->at);
    span->at += 4;
    return value;
}

// Go to the next box in `all`. The answer is false after the last one and before a broken one.
static gboolean next_box(Span *all, Span *box, const char **name) {
    if (left(all) < FRONT)
        return FALSE;
    guint32 length = GST_READ_UINT32_BE(all->at);
    if (length < FRONT || length > left(all))
        return FALSE;
    *name = (const char *)all->at + 4;
    *box = (Span){all->at + FRONT, all->at + length};
    all->at += length;
    return TRUE;
}

static gboolean is(const char *name, const char *wanted) { return !memcmp(name, wanted, 4); }

// How long a picture is shown if its list does not say it, or 0.
static guint32 usual_length(Span box) {
    if (left(&box) < 8)
        return 0;
    guint32 flags = take(&box);
    gsize before = 4 + (flags & TRACK_WITH_PLACE ? 8 : 0) + (flags & TRACK_WITH_KIND ? 4 : 0);
    if (!(flags & TRACK_WITH_LENGTH) || left(&box) < before + 4)
        return 0;
    box.at += before;
    return take(&box);
}

// Add the pictures of one list. The answer is false if it does not say when they are shown.
static gboolean read_list(Pictures *pictures, Span box, guint32 length) {
    if (left(&box) < 8)
        return FALSE;
    guint32 flags = take(&box), count = take(&box);
    gsize before = (flags & WITH_PLACE ? 4 : 0) + (flags & WITH_FIRST_FLAGS ? 4 : 0);
    gsize each = (flags & WITH_LENGTH ? 4 : 0) + (flags & WITH_SIZE ? 4 : 0) +
                 (flags & WITH_FLAGS ? 4 : 0) + 4;
    if (!(flags & WITH_DELAY) || !(flags & WITH_LENGTH || length) || left(&box) < before ||
        count > (left(&box) - before) / each)
        return FALSE;
    box.at += before;
    // Version 1 has delays below zero.
    gboolean is_signed = flags >> 24 != 0;
    for (; count; count--) {
        guint32 shown = flags & WITH_LENGTH ? take(&box) : length;
        box.at += each - 4 - (flags & WITH_LENGTH ? 4 : 0);
        if (!pictures->delay) {
            pictures->delay = box.at;
            pictures->is_signed = is_signed;
        }
        guint32 delay = take(&box);
        gint64 time = pictures->decoded + (is_signed ? (gint64)(gint32)delay : (gint64)delay);
        g_array_append_val(pictures->times, time);
        pictures->decoded += shown;
    }
    return TRUE;
}

static gint in_order(gconstpointer a, gconstpointer b) {
    gint64 first = *(const gint64 *)a, second = *(const gint64 *)b;
    return (first > second) - (first < second);
}

// How much later the first picture has to be shown, or 0.
static gint64 missing(GArray *times) {
    if (times->len < 3)
        return 0;
    gint64 first = g_array_index(times, gint64, 0);
    g_array_remove_index(times, 0);
    g_array_sort(times, in_order);
    const gint64 *others = (const gint64 *)(gpointer)times->data;
    // One place is empty, so this many pictures have as many distances.
    gint64 step = (others[times->len - 1] - others[0]) / times->len;
    if (ABS(others[0] - first) * 2 >= step)
        return 0;
    for (guint i = 0; i + 1 < times->len && i < MOST_BEFORE; i++)
        if ((others[i + 1] - others[i]) * 2 > step * 3)
            return others[i] + step - first;
    return 0;
}

// The answer is true if the header is another one now.
static gboolean correct_track(Span track) {
    Pictures pictures = {.times = g_array_new(FALSE, FALSE, sizeof(gint64))};
    const char *name;
    guint32 length = 0;
    gboolean is_known = TRUE;
    Span box;
    while (is_known && next_box(&track, &box, &name)) {
        if (is(name, "tfhd"))
            length = usual_length(box);
        else if (is(name, "trun"))
            is_known = read_list(&pictures, box, length);
    }
    gint64 later = is_known ? missing(pictures.times) : 0;
    g_array_free(pictures.times, TRUE);
    if (!later)
        return FALSE;
    guint32 old = GST_READ_UINT32_BE(pictures.delay);
    gint64 delay = (pictures.is_signed ? (gint64)(gint32)old : (gint64)old) + later;
    if (pictures.is_signed ? delay < G_MININT32 || delay > G_MAXINT32
                           : delay < 0 || delay > G_MAXUINT32)
        return FALSE;
    GST_WRITE_UINT32_BE(pictures.delay, (guint32)delay);
    return TRUE;
}

static gboolean correct_header(guint8 *header, gsize length) {
    Span all = {header + FRONT, header + length}, box;
    const char *name;
    gboolean is_changed = FALSE;
    while (next_box(&all, &box, &name))
        if (is(name, "traf"))
            is_changed = correct_track(box) || is_changed;
    return is_changed;
}

// The same data with another header, which this takes over.
static GstBuffer *with_header(GstBuffer *old, gsize at, guint8 *header, gsize length) {
    GstBuffer *whole = gst_buffer_new();
    gst_buffer_copy_into(whole, old, GST_BUFFER_COPY_METADATA, 0, -1);
    if (at)
        whole = gst_buffer_append_region(whole, gst_buffer_ref(old), 0, (gssize)at);
    gst_buffer_append_memory(whole,
                             gst_memory_new_wrapped(0, header, length, 0, length, header, g_free));
    if (at + length < gst_buffer_get_size(old))
        whole = gst_buffer_append_region(whole, gst_buffer_ref(old), (gssize)(at + length), -1);
    gst_buffer_unref(old);
    return whole;
}

static GstBuffer *correct(GstBuffer *buffer) {
    gsize size = gst_buffer_get_size(buffer), at = 0;
    guint8 front[FRONT + 8];
    while (size - at >= sizeof front && gst_buffer_extract(buffer, at, front, sizeof front)) {
        guint64 length = GST_READ_UINT32_BE(front);
        // The data of a large piece has its length behind the name.
        if (length == 1)
            length = GST_READ_UINT64_BE(front + FRONT);
        if (length < FRONT || length > size - at)
            break;
        if (is((const char *)front + 4, "moof") && length <= LONGEST) {
            guint8 *header = g_malloc((gsize)length);
            gst_buffer_extract(buffer, at, header, (gsize)length);
            if (correct_header(header, (gsize)length))
                buffer = with_header(buffer, at, header, (gsize)length);
            else
                g_free(header);
        }
        at += (gsize)length;
    }
    return buffer;
}

typedef struct {
    GstElement element;
    GstPad *out;
} LumoPieces;
typedef struct {
    GstElementClass parent;
} LumoPiecesClass;
G_DEFINE_TYPE(LumoPieces, lumo_pieces, GST_TYPE_ELEMENT)

static GstStaticPadTemplate goes_in =
    GST_STATIC_PAD_TEMPLATE("sink", GST_PAD_SINK, GST_PAD_ALWAYS, GST_STATIC_CAPS_ANY);
static GstStaticPadTemplate goes_out =
    GST_STATIC_PAD_TEMPLATE("src", GST_PAD_SRC, GST_PAD_ALWAYS, GST_STATIC_CAPS_ANY);

static GstFlowReturn pass(GstPad *pad, GstObject *parent, GstBuffer *buffer) {
    (void)pad;
    return gst_pad_push(((LumoPieces *)parent)->out, correct(buffer));
}

static void lumo_pieces_init(LumoPieces *self) {
    GstPad *in = gst_pad_new_from_static_template(&goes_in, "sink");
    self->out = gst_pad_new_from_static_template(&goes_out, "src");
    gst_pad_set_chain_function(in, pass);
    GST_PAD_SET_PROXY_CAPS(in);
    GST_PAD_SET_PROXY_CAPS(self->out);
    GST_PAD_SET_PROXY_SCHEDULING(self->out);
    gst_element_add_pad(GST_ELEMENT(self), in);
    gst_element_add_pad(GST_ELEMENT(self), self->out);
}

static void lumo_pieces_class_init(LumoPiecesClass *class) {
    GstElementClass *element = GST_ELEMENT_CLASS(class);
    gst_element_class_add_static_pad_template(element, &goes_in);
    gst_element_class_add_static_pad_template(element, &goes_out);
    gst_element_class_set_static_metadata(element, "Pieces of a film", "Filter",
                                          "Puts the first picture of a piece into its place",
                                          "Lumo TV");
}

gboolean pieces_register(GstPlugin *plugin) {
    return gst_element_register(plugin, "lumopieces", GST_RANK_NONE, lumo_pieces_get_type());
}
