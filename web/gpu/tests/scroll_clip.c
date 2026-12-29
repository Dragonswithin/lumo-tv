// SPDX-License-Identifier: GPL-2.0-or-later
// Host-only comparison of retained scroll steps. From the checkout root run
// "$HOME/AIControl/scripts/project_step.py" bash web/gpu/tests/scroll_clip.sh
#if !defined(LUMO_OFFSCREEN) || defined(LUMO_CAST_WINDOW) || defined(NDEBUG)
#error "Use the isolated offscreen test build with assertions"
#endif
#include <GLES2/gl2.h>
#include <assert.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

static bool rgba, count_pixels;
static int pixels_drawn;

static const GLubyte *host_extensions(GLenum name) {
    return rgba && name == GL_EXTENSIONS ? (const GLubyte *)"" : glGetString(name);
}

// Exact pixels alone would also pass with the old overlapping quads.
// Count the intersection of the viewport and scissor for each full quad.
static void counted_draw(GLenum mode, GLint first, GLsizei n) {
    if (count_pixels) {
        GLint v[4], s[4];
        assert(glIsEnabled(GL_SCISSOR_TEST));
        glGetIntegerv(GL_VIEWPORT, v);
        glGetIntegerv(GL_SCISSOR_BOX, s);
        int area = 1;
        for (int i = 0; i < 2; i++) {
            int begin = v[i] > s[i] ? v[i] : s[i];
            int a = v[i] + v[i + 2], b = s[i] + s[i + 2];
            int end = a < b ? a : b;
            assert(end > begin);
            area *= end - begin;
        }
        pixels_drawn += area;
    }
    glDrawArrays(mode, first, n);
}

#define glDrawArrays counted_draw
#define glGetString host_extensions
#include "../compositor.c"
#undef glGetString
#undef glDrawArrays

// The original scroll paints both entire shelves over the entire page.
static void reference(int p) {
    glActiveTexture(GL_TEXTURE0);
    tile(background, page, page);
    if (!p)
        return;
    struct rect r = motion.area;
    glEnable(GL_SCISSOR_TEST);
    glScissor(r.x, HEIGHT - r.y - r.h, r.w, r.h);
    struct rect old = {r.x - motion.a * p / ONE, r.y - motion.b * p / ONE, r.w, r.h};
    tile(background, r, old);
    tile(overlay, (struct rect){0, 0, r.w, r.h},
         (struct rect){old.x + motion.a, old.y + motion.b, r.w, r.h});
    glDisable(GL_SCISSOR_TEST);
}

static void compare(int p) {
    static uint8_t expected[sizeof pixels];
    assert(!glIsEnabled(GL_SCISSOR_TEST));
    reference(p);
    glReadPixels(0, 0, WIDTH, HEIGHT, GL_RGBA, GL_UNSIGNED_BYTE, expected);

    // Poison both the buffer and the previous scissor box before each draw.
    glClearColor(1, 0, 1, 0);
    glClear(GL_COLOR_BUFFER_BIT);
    glScissor(0, 0, 0, 0);
    // A full-page endpoint already has its own single unscissored draw.
    count_pixels = p > 0 && (p < ONE || !full_motion());
    pixels_drawn = 0;
    draw(p);
    assert(!glIsEnabled(GL_SCISSOR_TEST));
    if (count_pixels)
        assert(pixels_drawn == WIDTH * HEIGHT);
    count_pixels = false;
    glReadPixels(0, 0, WIDTH, HEIGHT, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
    assert(glGetError() == GL_NO_ERROR);
    assert(!memcmp(expected, pixels, sizeof pixels));
}

static uint64_t micros(void) {
    struct timespec time;
    assert(!clock_gettime(CLOCK_MONOTONIC, &time));
    return time.tv_sec * 1000000ull + time.tv_nsec / 1000;
}

static int order(const void *a, const void *b) {
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return (x > y) - (x < y);
}

// Timing is informational. Interleave both render paths with readback
// and coverage counters disabled. Each sample includes a finish barrier.
static void measure(void) {
    enum { N = 64 };
    uint64_t us[2][N];
    for (int i = -8; i < N; i++) {
        int p = ((i + 8) % 8 + 1) * ONE / 9;
        for (int n = 0; n < 2; n++) {
            int test = (i + 8 + n) % 2;
            uint64_t start = micros();
            (test ? draw : reference)(p);
            glFinish();
            if (i >= 0)
                us[test][i] = micros() - start;
            assert(glGetError() == GL_NO_ERROR);
        }
    }
    printf("%dx%d shift (%d, %d) host median/p95 us", motion.area.w, motion.area.h,
           motion.a, motion.b);
    for (int i = 0; i < 2; i++) {
        qsort(us[i], N, sizeof us[i][0], order);
        printf(" %s %llu/%llu", i ? "clipped" : "reference",
               (unsigned long long)us[i][N / 2], (unsigned long long)us[i][N * 95 / 100]);
    }
    puts("");
}

// Unrelated opaque texels expose holes, direction errors and stale focus.
static void pattern(struct texture *texture, int w, int h, uint32_t seed) {
    for (int i = 0; i < w * h; i++) {
        seed = seed * 1664525u + 1013904223u;
        uint32_t color = 0xff000000u | (seed >> 8);
        memcpy(pixels + i * 4, &color, 4);
    }
    upload(texture, 0, w, h, page_format, pixels);
}

int main(int argc, char **argv) {
    const struct {
        struct rect r;
        int dx, dy;
    } cases[] = {
        {{136, 384, 1696, 448}, 940, 0}, {{136, 384, 1696, 448}, 384, 0},
        {{0, 0, WIDTH, HEIGHT}, -320, 0}, {{51, 215, 1725, 739}, 0, 187},
        {{78, 143, 505, 288}, -164, 0}, {{95, 7, 1799, 991}, 0, -731},
        {{3, 35, 1917, 1045}, 1917, 0}, {{0, 0, 1733, 92}, 0, 92},
        {{1, 0, 1919, 1080}, -1, 0}, {{0, 1, 1920, 1079}, 0, -1},
        {{0, 0, 1, 1}, 1, 0}, {{1919, 1079, 1, 1}, 0, -1},
        {{0, 0, WIDTH, HEIGHT}, 0, 1080}, {{0, 0, WIDTH, HEIGHT}, -1920, 0},
    };
    const int steps[] = {0, 1, 3273, 16383, 32768, 41977, ONE - 1, ONE};
    rgba = argc == 2 && !strcmp(argv[1], "--rgba");
    assert((argc == 1 || rgba) && geteuid() != 0 && open_surface());
    assert(strstr((const char *)glGetString(GL_RENDERER), "llvmpipe"));
    assert(programs() && (!rgba || page_format == GL_RGBA));
    pattern(&background, WIDTH, HEIGHT, 55);
    unsigned checks = 0;
    for (size_t i = 0; i < sizeof cases / sizeof *cases; i++) {
        struct rect r = cases[i].r;
        motion = (struct command){.op = SCROLL, .area = r, .a = cases[i].dx, .b = cases[i].dy};
        pattern(&overlay, r.w, r.h, 19);
        for (size_t j = 0; j < sizeof steps / sizeof *steps; j++) {
            compare(steps[j]);
            checks++;
        }
        if (!rgba && i < 4)
            measure();
    }
    printf("Verified %u full frames and scissor state using %s uploads\n", checks,
           page_format == GL_RGBA ? "RGBA" : "BGRA");
    close_surface();
    return 0;
}
