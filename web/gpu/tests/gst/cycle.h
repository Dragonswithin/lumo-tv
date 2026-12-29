// SPDX-License-Identifier: GPL-2.0-or-later
// Private cue fixture. Each play/seek requires two new timestamped
// streams. The viewer closes both sockets before forwarding the key.
// Only the first complete record can introduce a generation.
#pragma once
#include "timing.h"

enum cue_action { C_START, C_HOLD, C_RESUME, C_RIGHT, C_LEFT, C_REWIND, C_STOP, C_PASS, C_DISMISS };
struct cycle {
    enum cue_action action;
    guint32 generation;
    guint32 sequence[2];
    guint64 start;
    gboolean ready[2], resumed, forward, backward;
};

// Down and the first OK are navigation. Once playing, allow either the
// single rewind or one silent pause. Escape still goes to the real player.
// There is no audio or video resume path for the paused publisher trial.
static inline enum cue_action publisher_key(const struct cycle *c, guint *step, char key,
                                             gboolean page, gboolean showing, gboolean permitted) {
    if (c->action == C_HOLD && showing)
        return key == 'B' ? C_PASS : C_DISMISS;
    if (*step < 3 && page && key == "DOO"[*step])
        return ++*step == 3 ? C_START : C_PASS;
    gboolean playing = *step == 3 && page && showing && permitted &&
                       c->generation == 1 && c->action == C_START;
    *step = 4;
    if (playing && key == 'O')
        return C_HOLD;
    if (playing && key == 'L')
        return C_REWIND;
    return C_STOP;
}

static gboolean cycle_action(struct cycle *c, enum cue_action action) {
    if (c->action == C_STOP)
        return FALSE;
    gboolean playing = c->generation && c->ready[0] && c->ready[1] && c->action != C_HOLD;
    switch (action) {
    case C_START:
        if (c->generation) goto stop;
        break;
    case C_HOLD:
        if (!playing || c->resumed) goto stop;
        c->action = action;
        return TRUE;
    case C_RESUME:
        if (c->action != C_HOLD || c->resumed) goto stop;
        c->resumed = TRUE;
        break;
    case C_RIGHT:
        if (!playing || c->forward) goto stop;
        c->forward = TRUE;
        break;
    case C_REWIND:
        if (c->generation != 1) goto stop;
        // A single real Litefin Left before ten seconds clamps to zero.
        G_GNUC_FALLTHROUGH;
    case C_LEFT:
        if (!playing || c->backward) goto stop;
        c->backward = TRUE;
        break;
    default:
        goto stop;
    }
    c->action = action;
    c->generation++;
    c->ready[0] = c->ready[1] = FALSE;
    return TRUE;
stop:
    c->action = C_STOP;
    return FALSE;
}

enum packet { P_REFUSE, P_BOUNDARY, P_CONTINUE };

static enum packet cycle_packet(struct cycle *c, gboolean pcm, const struct test_stamp *s) {
    if (!c->generation || c->action == C_STOP || c->action == C_HOLD || !s->sequence)
        return P_REFUSE;
    if (c->ready[pcm])
        return !s->flags && s->sequence == c->sequence[pcm] ? P_CONTINUE : P_REFUSE;
    if (s->flags != T_DISCONT || s->sequence == c->sequence[pcm] || s->running > 1)
        return P_REFUSE;

    // MP4 timestamps precede the start of the AAC presentation by one
    // 1024-sample block. Running time starts at zero on both tracks.
    const guint64 offset = pcm ? 21333 : 0;
    if (s->pts < offset || s->pts > 12 * G_USEC_PER_SEC)
        return P_REFUSE;
    guint64 raw = s->pts - offset;
    guint64 frame = (raw * 24 + G_USEC_PER_SEC / 2) / G_USEC_PER_SEC;
    guint64 start = frame * G_USEC_PER_SEC / 24;
    if (MAX(raw, start) - MIN(raw, start) > 1 || start > 11 * G_USEC_PER_SEC)
        return P_REFUSE;
    if (c->action == C_RESUME) {
        // Only a quiet part of this particular test permits trimming
        // silence for the measured audio restart delay.
        if (frame % 24 > 1 && frame % 24 < 17)
            return P_REFUSE;
    } else {
        guint64 target = c->action == C_RIGHT ? 8 : c->action == C_LEFT ? 3 : 0;
        if (start != target * G_USEC_PER_SEC)
            return P_REFUSE;
    }
    gboolean first = !c->ready[!pcm];
    if (!first && c->start != start)
        return P_REFUSE;
    c->start = start;
    c->sequence[pcm] = s->sequence;
    c->ready[pcm] = TRUE;
    return first ? P_BOUNDARY : P_CONTINUE;
}

static void cycle_header(const struct cycle *c, guint8 bytes[16]) {
    guint32 generation = GUINT32_TO_LE(c->generation);
    guint64 start = GUINT64_TO_LE(c->start);
    memcpy(bytes, "LPB1", 4);
    memcpy(bytes + 4, &generation, 4);
    memcpy(bytes + 8, &start, 8);
}
