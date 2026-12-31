// SPDX-License-Identifier: GPL-2.0-or-later
// Exercise the viewer's damage hook and real frame writer with synthetic
// headless buffers. Reconstruct every message as an independent reader.
#include <assert.h>
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/uio.h>
#include <unistd.h>

#define WIDTH 1920
#define HEIGHT 1080
#define BYTES (WIDTH * HEIGHT * 4)
#define TRUE 1
#define FALSE 0
#define MIN(a, b) ((a) < (b) ? (a) : (b))
#define MAX(a, b) ((a) > (b) ? (a) : (b))
#define G_N_ELEMENTS(a) (sizeof(a) / sizeof((a)[0]))
typedef int gboolean, GError, WPEBuffer;
typedef unsigned guint;
typedef uint8_t guint8;
typedef uint16_t guint16;
typedef int16_t gint16;
typedef size_t gsize;
typedef struct { int x, y, width, height; } WPERectangle;
typedef struct WPEView WPEView, WPEViewClass;
struct WPEView {
    gboolean (*render_buffer)(WPEView *, WPEBuffer *, const WPERectangle *, guint, GError **);
};
#define WPE_VIEW_GET_CLASS(view) (view)
static gboolean presented;

static guint16 GUINT16_TO_LE(guint16 n) {
    const guint8 le[] = {n & 255, n >> 8};
    memcpy(&n, le, sizeof n);
    return n;
}

static guint8 wire[BYTES + 12];
static gsize used;
static gboolean interrupt, broken;
static gboolean write_all(const void *data, gsize len) {
    assert(len <= sizeof wire - used);
    memcpy(wire + used, data, len);
    used += len;
    return TRUE;
}

// Cut writes inside a pixel, including when more than one row fits.
static ssize_t capture(int fd, const struct iovec *rows, int count) {
    assert(fd == STDOUT_FILENO && count > 0);
    if (interrupt) {
        interrupt = FALSE;
        errno = EINTR;
        return -1;
    }
    if (broken && used > 12) {
        errno = EPIPE;
        return -1;
    }
    gsize total = 0;
    for (int i = 0; i < count && total < 8191; ++i) {
        gsize part = MIN(rows[i].iov_len, 8191 - total);
        assert(write_all(rows[i].iov_base, part));
        total += part;
    }
    return (ssize_t)total;
}
#define writev capture
#include "region.h"
#undef writev

static WPEBuffer first, other;
static gboolean render(WPEView *view, WPEBuffer *buffer, const WPERectangle *boxes,
                       guint count, GError **error) {
    (void)view;
    (void)boxes;
    (void)count;
    (void)error;
    return *buffer == 0;
}
static WPEView view = {render};

static gboolean begin(const WPERectangle *boxes, guint count) {
    assert(view.render_buffer(&view, &first, boxes, count, NULL));
    return begin_page(&first);
}

// Reuse and mutate an unaligned source. A borrowed pointer would miss
// changes and a row with a bad stride would corrupt its neighbours.
_Alignas(4) static guint8 source[BYTES + 1];
static guint8 retained[BYTES], received[BYTES];
static guint8 *const pixels = source + 1;
static void flip(int x, int y, int channel) {
    pixels[(y * WIDTH + x) * 4 + channel] ^= 0x85;
}

static int word(int at) {
    return wire[at] | (wire[at + 1] << 8);
}

static WPERectangle transfer(gboolean known) {
    assert(!used && !pending && !page_ready);
    presented = TRUE;
    // Even a stale small box must be ignored when known is false.
    assert(send_page(pixels, page_area(pixels, damage, known)));
    assert(used >= 4 && page_ready);
    WPERectangle r = whole;
    if (!memcmp(wire, "LWE1", 4)) {
        assert(used == 4 + BYTES);
        memcpy(received, wire + 4, BYTES);
    } else {
        assert(used >= 12 && !memcmp(wire, "LWR1", 4));
        r = (WPERectangle){word(4), word(6), word(8), word(10)};
        assert(r.width && r.height && r.x + r.width <= WIDTH && r.y + r.height <= HEIGHT);
        assert(r.width < WIDTH || r.height < HEIGHT);
        gsize row = 4 * r.width;
        assert(used == 12 + row * r.height);
        for (int i = 0; i < r.height; ++i)
            memcpy(received + ((r.y + i) * WIDTH + r.x) * 4, wire + 12 + i * row, row);
    }
    assert(!memcmp(received, pixels, BYTES));
    if (last_page)
        assert(!memcmp(last_page, received, BYTES));
    used = 0;
    return r;
}

static void expect(gboolean known, WPERectangle want) {
    WPERectangle r = transfer(known);
    assert(r.x == want.x && r.y == want.y && r.width == want.width && r.height == want.height);
}

static void update(WPERectangle box, WPERectangle want) {
    assert(begin(&box, 1));
    expect(TRUE, want);
}

static void uncertain(const WPERectangle *boxes, guint count) {
    assert(!begin(boxes, count));
    expect(FALSE, whole);
}

static void content(void) {
    static guint8 page[WIDTH * 4 * 4];
    const gsize hole = sizeof page - 4;
    // Nothing yet, first without and then with the black of a service's page.
    assert(!shows_something(page, sizeof page, FALSE));
    for (gsize i = 3; i < sizeof page; i += 4)
        page[i] = 255;
    assert(!shows_something(page, sizeof page, TRUE));
    // A film in one corner, then over the whole page.
    page[hole + 3] = 0;
    assert(shows_something(page, sizeof page, TRUE) && !shows_something(page, sizeof page, FALSE));
    memset(page, 0, sizeof page);
    assert(shows_something(page, sizeof page, TRUE));
    page[hole + 1] = 1;
    assert(shows_something(page, sizeof page, FALSE));
}

static void margins(void) {
    const WPERectangle small = {27, 14, 47, 35};
    const WPERectangle below = {142, 121, 512, 511}, limit = {142, 121, 512, 512};
    // Allocation failure still permits ordinary WPE damage.
    assert(!last_page);
    uncertain(&small, 1);
    flip(38, 19, 0);
    update(small, small);
    update(limit, limit);

    last_page = retained;
    presented = page_ready = FALSE;
    uncertain(&small, 1);
    flip(38, 19, 2);
    update(small, small);
    const WPERectangle pair[] = {{150, 18, 3, 8}, {10, 15, 12, 2}};
    flip(150, 18, 1);
    assert(begin(pair, 2));
    expect(TRUE, (WPERectangle){10, 15, 143, 11});
    flip(650, 630, 1);
    update(below, below);
    flip(653, 632, 3);
    update(limit, (WPERectangle){653, 632, 1, 1});
    // An identical paint still has one endpoint inside its damage.
    assert(begin(&limit, 1));
    WPERectangle one = transfer(TRUE);
    assert(one.width == 1 && one.height == 1 && one.x >= limit.x && one.y >= limit.y);
    assert(one.x < limit.x + limit.width && one.y < limit.y + limit.height);

    flip(0, 0, 0);
    update(whole, (WPERectangle){0, 0, 1, 1});
    flip(1919, 1079, 3);
    const WPERectangle corners[] = {{0, 0, 1, 1}, {1919, 1079, 1, 1}};
    assert(begin(corners, 2));
    expect(TRUE, corners[1]);
    flip(1919, 15, 1);
    flip(0, 16, 2);
    update(whole, (WPERectangle){0, 15, WIDTH, 2});
    flip(1919, 0, 0);
    flip(0, 1079, 3);
    update(whole, whole);

    // The widest change is between the top and bottom changed rows.
    flip(752, 32, 3);
    flip(111, 52, 0);
    flip(1173, 889, 2);
    flip(802, 934, 1);
    interrupt = TRUE;
    update(whole, (WPERectangle){111, 32, 1063, 903});
    assert(!interrupt);
}

static void photo(void) {
    const gint16 fade[] = {0, 0, WIDTH, HEIGHT, 0, 0};
    const gint16 scroll[] = {112, 300, 1696, 448, 384, 0};
    const WPERectangle viewer = {240, 0, 1440, HEIGHT};
    // Invalidate the old photo, then update a caption before the image.
    // Neither paint should consume the pending fade.
    assert(begin(&viewer, 1));
    WPERectangle patch = page_area(pixels, damage, TRUE);
    assert(!motion_matches(fade, damage, patch));
    assert(motion_matches(scroll, damage, patch));
    assert(!motion_matches(scroll, (WPERectangle){100, 64, 1200, 48}, patch));
    expect(TRUE, (WPERectangle){240, HEIGHT - 1, 1, 1});
    flip(240, 727, 0);
    flip(1678, 1079, 1);
    assert(begin(&viewer, 1));
    assert(!motion_matches(fade, damage, page_area(pixels, damage, TRUE)));
    expect(TRUE, (WPERectangle){240, 727, 1439, 353});
    flip(240, 0, 0);
    flip(1679, 787, 2);
    assert(begin(&viewer, 1));
    assert(motion_matches(fade, damage, page_area(pixels, damage, TRUE)));
    expect(TRUE, (WPERectangle){240, 0, 1440, 788});
}

static void recovery(void) {
    const WPERectangle small = {10, 20, 100, 40};
    const WPERectangle bad[] = {{-1, 0, 1, 1}, {0, 0, 0, 1}, {12, 0, INT32_MAX, 3},
                                {0, 1079, 1, 2}};
    for (gsize i = 0; i < G_N_ELEMENTS(bad); ++i) {
        const WPERectangle mixed[] = {small, bad[i]};
        uncertain(mixed, 2);
    }
    uncertain(NULL, 1);
    uncertain(&small, 0);
    WPERectangle many[257];
    for (gsize i = 0; i < G_N_ELEMENTS(many); ++i)
        many[i] = small;
    assert(begin(many, 256));
    expect(TRUE, small);
    uncertain(many, 257);

    assert(view.render_buffer(&view, &first, &small, 1, NULL));
    assert(!begin_page(&other));
    expect(FALSE, whole);
    assert(view.render_buffer(&view, &first, &small, 1, NULL));
    uncertain(&small, 1);
    first = 1;
    assert(!view.render_buffer(&view, &first, &small, 1, NULL));
    first = 0;
    uncertain(&small, 1);

    // A discarded callback invalidates the next damage report. On
    // movie exit the viewer can also explicitly require a full page.
    flip(40, 21, 1);
    assert(begin(&small, 1));
    assert(!page_ready && !memcmp(received, retained, BYTES));
    uncertain(&whole, 1);
    flip(1600, 1050, 3);
    assert(begin(&small, 1));
    expect(FALSE, whole);
    flip(30, 25, 2);
    update(whole, (WPERectangle){30, 25, 1, 1});

    // A partial write followed by an error cannot advance the reference.
    flip(10, 20, 0);
    assert(begin(&small, 1));
    broken = TRUE;
    assert(!send_page(pixels, page_area(pixels, damage, TRUE)));
    assert(used > 12 && !page_ready && !memcmp(received, retained, BYTES));
    broken = FALSE;
    used = 0;
    uncertain(&small, 1);
}

static void grown(void) {
    // A page that is drawn larger than it takes itself to be, see size_page() in tv.h.
    const WPERectangle near = {200, 100, 10, 10}, corner = {0, 1078, 3, 2};
    margin = 2;
    update(near, (WPERectangle){198, 98, 14, 14});
    update(corner, (WPERectangle){0, 1076, 5, 4});
    margin = 0;
}

int main(void) {
    regions(&view);
    for (int i = 0; i < BYTES; ++i)
        pixels[i] = (guint8)(i * 167 + (i >> 8) * 31 + i / (WIDTH * 4) * 17);
    content();
    margins();
    grown();
    photo();
    recovery();
    puts("Web damage, frame transport and retained page checks passed.");
}
