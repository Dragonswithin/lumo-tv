// SPDX-License-Identifier: GPL-2.0-or-later
// Included only in the Cast window. The receiver's private BGRA page
// already carries coverage in its color channels. The TV's separate
// CONTROL commands continue to use straight alpha.
#include <time.h>

enum { CAST_PAGE = 32, CAST_601, CAST_709, CAST_JPEG, CAST_FULL_709, CAST_PAGE_PAIR };
_Static_assert(CAST_FRAME_BYTES == WIDTH * HEIGHT * 3 / 2, "Cast slot size");
_Static_assert(I420_FULL_709 - I420_601 == CAST_FULL_709 - CAST_601, "Cast color formats");
_Static_assert(CAST_PAGE_BYTES == WIDTH * HEIGHT * 4, "Cast page size");
static struct texture cast_texture; // The whole page, empty before the first part.
static struct rect cast_area[2];    // Disjoint areas to blend over each picture.
static bool inside(struct rect r);

// A four-byte duration precedes the ordinary K receipt on the Cast
// command socket. Count only time spent entering and returning from GL.
// A deferred driver can complete the work later.
static bool cast_elapsed(struct timespec before, int got) {
    struct timespec after;
    uint32_t us = 0;
    if (got == 0 && clock_gettime(CLOCK_MONOTONIC, &after) == 0) {
        int64_t ns = ((int64_t)after.tv_sec - before.tv_sec) * 1000000000LL +
                     after.tv_nsec - before.tv_nsec;
        if (ns > 0 && ns <= 2000000000LL)
            us = (uint32_t)(ns / 1000);
    }
    return write(0, &us, sizeof us) == sizeof us;
}

static bool cast_empty(struct rect r) {
    return !r.x && !r.y && !r.w && !r.h;
}

// Both the visible regions and the packed uploads are in row order.
// Check each pair before touching GL. Disjoint rows also bound the
// source bytes by the size of one full-page slot.
static bool cast_pair(struct rect first, struct rect second) {
    if (cast_empty(first))
        return cast_empty(second);
    return inside(first) &&
           (cast_empty(second) || (inside(second) && first.y + first.h <= second.y));
}

// The ordinary header has one upload rectangle. A split also names
// the second visible and second upload rectangles, in that order.
// The sender holds one slot with tightly packed rows until the K reply.
static bool cast_stage(struct rect r, bool split) {
    struct timespec before = {0};
    int got = -1;
    struct rect fields[3] = {0};
    _Static_assert(sizeof fields == 48, "Cast page rectangles");
    if (!cast_patch || take(fields, split ? sizeof fields : sizeof fields[0]) != 1)
        return false;
    if (!cast_pair(r, fields[1]) || !cast_pair(fields[0], fields[2]) ||
        (split && !fields[1].w && !fields[2].w))
        return false;
    if (fields[0].w) {
        if (!cast_texture.id) {
            memset(pixels, 0, sizeof pixels);
            upload(&cast_texture, 0, WIDTH, HEIGHT, page_format, pixels);
        }
        got = clock_gettime(CLOCK_MONOTONIC, &before);
        glActiveTexture(GL_TEXTURE0);
        glBindTexture(GL_TEXTURE_2D, cast_texture.id);
        const unsigned char *at = cast_patch;
        for (int i = 0; i <= 2; i += 2) {
            const struct rect part = fields[i];
            if (part.w) {
                glTexSubImage2D(GL_TEXTURE_2D, 0, part.x, part.y, part.w, part.h,
                                page_format, GL_UNSIGNED_BYTE, at);
                at += part.w * part.h * 4;
            }
        }
    }
    cast_area[0] = r;
    cast_area[1] = fields[1];
    return cast_elapsed(before, got);
}

static void cast_blend(void) {
    if (!cast_area[0].w || !cast_texture.id)
        return;
    glActiveTexture(GL_TEXTURE0);
    glEnable(GL_BLEND);
    glBlendFunc(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
    tile(cast_texture, cast_area[0], cast_area[0]);
    if (cast_area[1].w)
        tile(cast_texture, cast_area[1], cast_area[1]);
    glBlendFuncSeparate(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA, GL_ZERO, GL_ONE);
    glDisable(GL_BLEND);
}
