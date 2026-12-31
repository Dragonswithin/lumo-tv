// SPDX-License-Identifier: GPL-2.0-or-later
// A single headless view belongs to this process. WPE passes its changed
// rectangles to render_buffer and the final bytes to buffer-rendered.
// Keep the normal headless buffer lifetime and frame scheduling.
static gboolean (*headless_render)(WPEView *, WPEBuffer *, const WPERectangle *, guint, GError **);
static WPEBuffer *pending;
static WPERectangle damage;
static const WPERectangle whole = {0, 0, WIDTH, HEIGHT};
// Only the viewer thread owns this optional copy. Never retain a WPE
// buffer or one of its pointers after the render callback returns.
static guint8 *last_page;
static gboolean page_ready, damage_known;
// How many pixels to send around each change, see size_page() in tv.h.
static int margin;

static gboolean track_damage(WPEView *view, WPEBuffer *buffer, const WPERectangle *boxes,
                             guint count, GError **error) {
    WPERectangle box = whole;
    damage_known = FALSE;
    // The first picture, an uncertain sequence, and absent damage are
    // always sent whole. Only use a box inside this fixed-size canvas.
    if (presented && !pending && boxes && count && count <= 256) {
        int x = WIDTH, y = HEIGHT, right = 0, bottom = 0;
        for (guint i = 0; i < count; ++i) {
            WPERectangle r = boxes[i];
            if (r.x < 0 || r.y < 0 || r.x >= WIDTH || r.y >= HEIGHT ||
                r.width <= 0 || r.height <= 0 || r.width > WIDTH - r.x ||
                r.height > HEIGHT - r.y) {
                right = bottom = 0;
                break;
            }
            x = MIN(x, r.x);
            y = MIN(y, r.y);
            right = MAX(right, r.x + r.width);
            bottom = MAX(bottom, r.y + r.height);
        }
        if (x < right && y < bottom) {
            x = MAX(x - margin, 0);
            y = MAX(y - margin, 0);
            box = (WPERectangle){x, y, MIN(right + margin, WIDTH) - x, MIN(bottom + margin, HEIGHT) - y};
            damage_known = TRUE;
        }
    }
    damage = box;
    pending = buffer;
    gboolean ok = headless_render(view, buffer, boxes, count, error);
    if (!ok) {
        page_ready = damage_known = FALSE;
        pending = NULL;
    }
    return ok;
}

static gboolean begin_page(WPEBuffer *buffer) {
    // Consume before any early return. A skipped paint invalidates the
    // next delta even if its own damage report looks complete.
    gboolean known = page_ready && damage_known && pending == buffer;
    page_ready = damage_known = FALSE;
    pending = NULL;
    return known;
}

static void regions(WPEView *view) {
    WPEViewClass *klass = WPE_VIEW_GET_CLASS(view);
    headless_render = klass->render_buffer;
    klass->render_buffer = track_damage;
}

// Whether a page has drawn more than one color. With `solid`, a page that lets everything through at
// some place shows a film there. That can be the whole page, and is the same color as black.
static gboolean shows_something(const guint8 *pixels, gsize length, gboolean solid) {
    for (gsize i = 0; i < length; i += 4)
        if (pixels[i] != pixels[0] || pixels[i + 1] != pixels[1] || pixels[i + 2] != pixels[2] ||
            (solid && !pixels[i + 3]))
            return TRUE;
    return FALSE;
}

static gboolean send_area(const guint8 *pixels, WPERectangle area) {
    if (area.width == WIDTH && area.height == HEIGHT)
        return write_all("LWE1", 4) && write_all(pixels, WIDTH * HEIGHT * 4);
    const guint16 header[] = {GUINT16_TO_LE(area.x), GUINT16_TO_LE(area.y),
                              GUINT16_TO_LE(area.width), GUINT16_TO_LE(area.height)};
    if (!write_all("LWR1", 4) || !write_all(header, sizeof header))
        return FALSE;
    // Gather a small batch of row slices without allocating another frame.
    struct iovec rows[128];
    for (int top = 0; top < area.height;) {
        int count = MIN(area.height - top, (int)G_N_ELEMENTS(rows));
        for (int i = 0; i < count; ++i) {
            gsize offset = ((area.y + top + i) * WIDTH + area.x) * 4;
            rows[i] = (struct iovec){(void *)(pixels + offset), (gsize)area.width * 4};
        }
        int first = 0;
        while (first < count) {
            ssize_t sent = writev(STDOUT_FILENO, rows + first, count - first);
            if (sent < 0 && errno == EINTR)
                continue;
            if (sent <= 0)
                return FALSE;
            while (first < count && (gsize)sent >= rows[first].iov_len)
                sent -= (ssize_t)rows[first++].iov_len;
            if (sent && first < count) {
                rows[first].iov_base = (guint8 *)rows[first].iov_base + sent;
                rows[first].iov_len -= sent;
            }
        }
        top += count;
    }
    return TRUE;
}

static WPERectangle changed_bounds(const guint8 *pixels, WPERectangle area) {
    const gsize stride = WIDTH * 4, width = area.width * 4;
    // Keep small focus changes on the direct path. Use the same 1 MiB
    // threshold as the renderer upload comparison for large repaints.
    if (width * area.height < (1u << 20))
        return area;
    gsize top = area.y * stride + area.x * 4, end = top + area.height * stride;
    while (top < end && !memcmp(last_page + top, pixels + top, width))
        top += stride;
    // Even a byte-identical paint may be the endpoint of a pending
    // transition. Send one real pixel to complete its normal message.
    if (top == end)
        return (WPERectangle){area.x, area.y + area.height - 1, 1, 1};
    while (end > top + stride &&
           !memcmp(last_page + (end - stride), pixels + (end - stride), width))
        end -= stride;

    // The known horizontal span can only grow. Inspect each remaining
    // row outside that span and stop as soon as it covers the width.
    gsize left = width, right = 0;
    for (gsize row = top; row < end; row += stride) {
        const guint8 *a = last_page + row, *b = pixels + row;
        if (left && memcmp(a, b, left)) {
            gsize i = 0;
            while (i < left && !memcmp(a + i, b + i, 4))
                i += 4;
            left = i;
        }
        if (right < width && memcmp(a + right, b + right, width - right)) {
            gsize i = width;
            while (i > right && !memcmp(a + i - 4, b + i - 4, 4))
                i -= 4;
            right = i;
        }
        if (!left && right == width)
            break;
    }
    return (WPERectangle){(int)(left / 4) + area.x, (int)(top / stride),
                          (int)((right - left) / 4), (int)((end - top) / stride)};
}

static WPERectangle page_area(const guint8 *pixels, WPERectangle area, gboolean known) {
    if (!known)
        return whole;
    return last_page ? changed_bounds(pixels, area) : area;
}

static gboolean motion_matches(const gint16 hint[6], WPERectangle area, WPERectangle patch) {
    // A scroll displaces the whole viewport, including repeated pixels.
    // A fade needs a change. WPE can invalidate a whole photo while it
    // still contains the previous image or only the caption changed.
    if (!hint[4] && !hint[5])
        area = patch;
    int x = hint[0], y = hint[1], w = hint[2], h = hint[3];
    int width = MIN(x + w, area.x + area.width) - MAX(x, area.x);
    int height = MIN(y + h, area.y + area.height) - MAX(y, area.y);
    return width > 0 && height > 0 && width * height * 3 >= w * h;
}

static gboolean send_page(const guint8 *pixels, WPERectangle area) {
    if (!send_area(pixels, area))
        return FALSE;
    // Advance the reference only after the entire paint made it to
    // Base. An allocation failure leaves regular region delivery intact.
    if (last_page) {
        gsize offset = (area.y * WIDTH + area.x) * 4, width = area.width * 4;
        if (area.width == WIDTH)
            memcpy(last_page + offset, pixels + offset, width * area.height);
        else
            for (int i = 0; i < area.height; ++i, offset += WIDTH * 4)
                memcpy(last_page + offset, pixels + offset, width);
    }
    page_ready = TRUE;
    return TRUE;
}
