// SPDX-License-Identifier: GPL-2.0-or-later
// Exercise the actual Cast page commands in a private ES 2 pbuffer.
// This file is never linked into either window renderer.
#ifndef LUMO_OFFSCREEN
#error "Requires a private surface"
#endif
#define LUMO_CAST_WINDOW
#include "../../web/gpu/compositor.c"
#include <assert.h>
#include <stdio.h>

static const struct rect title = {120, 96, 660, 56}, bar = {64, 976, 1792, 8}, empty;
static uint8_t slot[CAST_PAGE_BYTES], screen[CAST_PAGE_BYTES];

static void send_page(struct rect first, struct rect part, struct rect second,
                      struct rect tail, unsigned bytes, bool accept) {
    struct rect fields[] = {part, second, tail};
    assert(bytes <= sizeof fields);
    int pair[2];
    assert(socketpair(AF_UNIX, SOCK_STREAM, 0, pair) == 0);
    assert(dup2(pair[0], 0) == 0);
    close(pair[0]);
    assert(write(pair[1], fields, bytes) == (int)bytes);
    assert(shutdown(pair[1], SHUT_WR) == 0);
    struct command c = {.op = bytes == 16 ? CAST_PAGE : CAST_PAGE_PAIR, .area = first};
    assert(dispatch(c) == accept);
    uint32_t elapsed;
    int n = recv(pair[1], &elapsed, sizeof elapsed, MSG_DONTWAIT);
    if (accept)
        assert(n == sizeof elapsed && elapsed <= 2000000);
    else
        assert(n == -1 && errno == EAGAIN);
    close(pair[1]);
}

static bool contains(struct rect r, int x, int y) {
    return x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
}

// Premultiplied controls over opaque blue. An overlap, the wrong
// texture offset or a stale patch changes the expected pixel.
static void compare(bool heading, bool scrub, bool tip) {
    glClearColor(0, 0, 1, 1);
    glClear(GL_COLOR_BUFFER_BIT);
    cast_blend();
    glReadPixels(0, 0, WIDTH, HEIGHT, GL_RGBA, GL_UNSIGNED_BYTE, screen);
    assert(glGetError() == GL_NO_ERROR);
    const uint8_t blue[] = {0, 0, 255, 255}, white[] = {255, 255, 255, 255};
    const uint8_t top[] = {11, 75, 145, 255}, bottom[] = {211, 15, 0, 255};
    for (int y = 0; y < HEIGHT; ++y)
        for (int x = 0; x < WIDTH; ++x) {
            const uint8_t *expected = blue;
            if (heading && contains(title, x, y))
                expected = top;
            if (scrub && contains(bar, x, y))
                expected = tip && x >= 1479 && x < 1482 ? white : bottom;
            const uint8_t *got = screen + ((HEIGHT - 1 - y) * WIDTH + x) * 4;
            if (memcmp(got, expected, 4)) {
                fprintf(stderr, "Wrong control pixel at (%d,%d)\n", x, y);
                assert(false);
            }
        }
}

int main(void) {
    assert(open_surface() && programs());
    cast_patch = slot;
    // Both areas must be bounded, canonical and in row order.
    const struct rect overlap = {50, 151, 1024, 4};
    const struct rect beyond = {3, 1079, 5, 2};
    send_page(title, title, overlap, bar, 48, false);
    send_page(title, title, bar, overlap, 48, false);
    send_page(title, beyond, bar, empty, 48, false);
    send_page(title, title, beyond, bar, 48, false);
    send_page(title, title, bar, beyond, 48, false);
    send_page(title, empty, bar, bar, 48, false);
    send_page(empty, title, bar, bar, 48, false);
    send_page(title, title, empty, empty, 48, false);
    send_page(title, title, bar, bar, 47, false);
    send_page(title, (struct rect){1, 0, 0, 0}, empty, empty, 16, false);
    send_page((struct rect){INT32_MAX, 0, 2, 1}, title, bar, bar, 48, false);
    assert(!cast_texture.id);
    const uint8_t top[] = {0, 75, 11, 110}, bottom[] = {0, 15, 211, 255};
    int count = title.w * title.h + bar.w * bar.h;
    assert(count * 4 == 205184);
    for (int i = 0; i < count; ++i)
        memcpy(slot + 4 * i, i < title.w * title.h ? top : bottom, 4);
    send_page(title, title, bar, bar, 48, true);
    compare(true, true, false);
    struct rect tip = {1479, 976, 3, 8};
    memset(slot, 255, 4 * tip.w * tip.h);
    send_page(title, tip, bar, empty, 48, true);
    send_page(title, empty, bar, empty, 48, true);
    compare(true, true, true);
    send_page(bar, empty, empty, empty, 16, true);
    compare(false, true, true);
    memset(slot, 0, count * 4);
    send_page(empty, title, empty, bar, 48, true);
    // Draw the entire texture including the old areas to prove both
    // patches were erased even with no visible overlay on that update.
    send_page(page, empty, empty, empty, 16, true);
    compare(false, false, false);
    close_surface();
    return 0;
}
