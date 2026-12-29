// SPDX-License-Identifier: GPL-2.0-or-later
// Whether the TV's decoder can play an H.264 film with as many reference pictures as it has.
//
// H.264 lets a picture refer to as many as 16 others. The decoder can do that in wide films. In
// higher ones it leaves pictures out from a certain number on, and with many more it shows nothing.
// The decoder also needs stores for pictures in flight. Use the measured safe cases in
// line/src/cast/h264/sequence.rs until more of the boundary has been tested.
// Neither the name of the codec nor its level says how many there are. So a page cannot ask, and a
// media server does not know either. The film says it in the settings in front of each key picture.
// `sinks.c` looks there and ends such a film before its first picture. A page like Litefin then
// gets it from its server in another form.
//
// The data comes from the net. Nothing is read behind its end.
#include "references.h"

// Match both coded sides against a measured case. Equal areas can differ.
static const struct { guint width, rows, references; } limits[] = {
#include <references.inc>
};

// The kinds of pieces in a stream that matter here.
enum { LAST_SLICE = 5, SETTINGS = 7 };
// The old profiles say nothing about colors.
enum { BASELINE = 66, MAIN = 77, EXTENDED = 88 };

typedef struct {
    guint8 bytes[512];
    gsize bits, at;
} Settings;

// Behind the end everything is 0.
static guint bit(Settings *s) {
    guint value = s->at < s->bits ? s->bytes[s->at / 8] >> (7 - s->at % 8) & 1 : 0;
    s->at++;
    return value;
}

// As many zeros as digits follow the first 1, and the number is one less than all of these digits.
static guint number(Settings *s) {
    guint zeros = 0, value = 1;
    while (s->at < s->bits && !bit(s))
        zeros++;
    for (guint i = 0; i < zeros && s->at < s->bits; i++)
        value = value << 1 | bit(s);
    return value - 1;
}

// How strongly each detail is rounded, as steps from one value to the next. A step of a list to 0
// ends it.
static void skip_lists(Settings *s, guint count) {
    for (guint list = 0; list < count; list++) {
        guint last = 8, next = bit(s) ? 8 : 0;
        for (guint i = 0; i < (list < 6 ? 16 : 64) && next; i++, last = next ? next : last) {
            guint code = number(s);
            next = (last + (code & 1 ? code / 2 + 1 : 0 - code / 2)) & 255;
        }
    }
}

// Copy the settings without the bytes that only keep them from looking like the start of a piece.
static gboolean find(Settings *s, const guint8 *data, gsize size) {
    gsize at = 0, count = 0;
    guint zeros = 0;
    for (;; at++) {
        if (size < 4 || at > size - 4)
            return FALSE;
        if (data[at] || data[at + 1] || data[at + 2] != 1)
            continue;
        guint kind = data[at + 3] & 31;
        if (kind == SETTINGS)
            break;
        if (kind && kind <= LAST_SLICE)
            return FALSE;
    }
    for (at += 4; at < size && count < sizeof s->bytes; at++) {
        if (zeros >= 2 && data[at] < 3)
            break;
        if (zeros >= 2 && data[at] == 3) {
            zeros = 0;
            continue;
        }
        zeros = data[at] ? 0 : zeros + 1;
        s->bytes[count++] = data[at];
    }
    s->bits = count * 8;
    return TRUE;
}

gboolean references_fit(const guint8 *data, gsize size) {
    Settings s = {0};
    if (!find(&s, data, size) || s.bits < 24)
        return TRUE;
    guint profile = s.bytes[0];
    s.at = 24; // the profile, what else the film keeps to, and its level
    number(&s);
    if (profile != BASELINE && profile != MAIN && profile != EXTENDED) {
        guint color = number(&s);
        if (color == 3)
            bit(&s);
        number(&s); // bits for brightness
        number(&s); // and for color
        bit(&s);
        if (bit(&s))
            skip_lists(&s, color == 3 ? 12 : 8);
    }
    number(&s);
    // How the order of the pictures is written.
    guint order = number(&s);
    if (order == 0) {
        number(&s);
    } else if (order == 1) {
        bit(&s);
        number(&s);
        number(&s);
        for (guint count = number(&s); count && s.at < s.bits; count--)
            number(&s);
    }
    guint references = number(&s);
    bit(&s);
    guint64 width = ((guint64)number(&s) + 1) * 16;
    guint64 rows = ((guint64)number(&s) + 1) * 16;
    // Interlaced pictures count their rows in pairs.
    if (!bit(&s))
        rows *= 2;
    if (s.at > s.bits)
        return TRUE; // An incomplete header doesn't establish the reference count.
    for (gsize i = 0; i < G_N_ELEMENTS(limits); i++)
        if (width <= limits[i].width && rows <= limits[i].rows && references <= limits[i].references)
            return TRUE;
    return FALSE;
}
