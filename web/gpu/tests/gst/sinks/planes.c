// SPDX-License-Identifier: GPL-2.0-or-later
// Host only. Exercise the sink's static copier without exporting a test API.
#include "lumolab.c"
#include <assert.h>

// Only this test executable links with --wrap=memcpy.
static volatile unsigned copies;
void *__real_memcpy(void *, const void *, size_t);
void *__wrap_memcpy(void *out, const void *in, size_t length) {
    copies++;
    return __real_memcpy(out, in, length);
}

static void check(guint plane, int stride, int offset, gsize length, unsigned expected_calls) {
    GstVideoFrame frame = {0};
    assert(gst_video_info_set_format(&frame.info, GST_VIDEO_FORMAT_I420, 8, 4));
    guint8 input[64], result[34], expected[34];
    for (guint i = 0; i < sizeof input; i++)
        input[i] = i;
    memset(result, 0xfe, sizeof result);
    memset(expected, 0xfe, sizeof expected);
    // The visible data need not start at the map address. Leave guards
    // around the mapped region as well as both ends of the output.
    frame.map[2].data = input + 8;
    frame.map[2].size = length;
    frame.data[plane] = frame.map[2].data + offset;
    frame.info.stride[plane] = stride;
    gboolean valid = expected_calls != 0;
    copies = 0;
    assert(pack_plane(&frame, plane, result + 1, FALSE) == valid);
    assert(!copies && !memcmp(result, expected, sizeof result));
    if (valid) {
        int width = plane ? 4 : 8, height = plane ? 2 : 4;
        for (int y = 0; y < height; y++)
            for (int x = 0; x < width; x++)
                expected[1 + y * width + x] = input[8 + offset + y * stride + x];
    }
    copies = 0;
    assert(pack_plane(&frame, plane, result + 1, TRUE) == valid);
    assert(copies == expected_calls && !memcmp(result, expected, sizeof result));
}

int main(void) {
    gst_init(NULL, NULL);
    check(0, 8, 3, 35, 1);
    check(1, 4, 0, 8, 1);
    check(2, 4, 4, 12, 1);
    check(0, 10, 2, 40, 4);
    check(0, -8, 24, 32, 4);
    check(1, -6, 8, 12, 2);
    check(2, -4, 5, 9, 2);
    // One byte short, one byte before the map, or overlapping rows.
    check(0, 8, 3, 34, 0);
    check(0, 10, 2, 39, 0);
    check(0, -8, 23, 32, 0);
    check(1, -6, 8, 11, 0);
    check(2, -4, 3, 8, 0);
    check(0, 7, 2, 40, 0);
    check(1, -3, 8, 12, 0);
    check(0, G_MININT, 0, 48, 0);
    return 0;
}
