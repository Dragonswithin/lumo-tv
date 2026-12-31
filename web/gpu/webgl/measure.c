// SPDX-License-Identifier: GPL-2.0-or-later
// How fast a finished WebGL picture gets from the TV's graphics chip to the page. A measurement for
// the TV only, never part of a release.
//
// glReadPixels takes 51 ms for 1280 x 720, because the driver converts each point by itself. The
// points are already in this process, though: the driver maps the chip's memory, and driver.c notes
// where. This program draws a picture in which every point has its own color, reads it once with
// glReadPixels as the truth and looks for the same points in that memory. Then it says how they lie
// there, whether the place stays the same from one picture to the next, and how long a copy takes.
// It does so for a texture, into which WebKit draws a canvas, and for a surface in memory.
//
// Last comes the menu of a web app as in docs/web-engine-plan.md, with the best copy, first in
// turns and then with the chip drawing during the copy. Times are milliseconds: the middle value,
// the worst one and the processor time.
//
// It draws only into textures and surfaces in memory, shows nothing and opens no device itself. The
// driver opens /dev/mali. Its mapped memory is only read. As soon as the driver is loaded, the
// program gives up root and keeps only the group that may use that device. It ends after 14 seconds
// at the latest. measure.sh builds it and says how to run it.
#define _GNU_SOURCE
#include <EGL/egl.h>
#include <GLES2/gl2.h>
#include <GLES2/gl2ext.h>
#include "driver.h"
#include <arm_neon.h>
#include <dlfcn.h>
#include <grp.h>
#include <pthread.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define USED(F)                                                                                    \
    F(eglGetDisplay) F(eglInitialize) F(eglChooseConfig) F(eglCreatePbufferSurface)                \
    F(eglCreateContext) F(eglMakeCurrent) F(eglDestroySurface) F(eglBindAPI) F(eglGetError)           \
    F(glActiveTexture) F(glAttachShader) F(glBindAttribLocation) F(glBindBuffer)                   \
    F(glBindFramebuffer) F(glBindRenderbuffer) F(glBindTexture) F(glBlendFunc) F(glBufferData)     \
    F(glCheckFramebufferStatus) F(glClear) F(glClearColor) F(glCompileShader) F(glCreateProgram)   \
    F(glCreateShader) F(glDisable) F(glDrawArrays) F(glEnable) F(glEnableVertexAttribArray)        \
    F(glFinish) F(glFlush) F(glFramebufferRenderbuffer) F(glFramebufferTexture2D) F(glGenBuffers)  \
    F(glGenFramebuffers) F(glGenRenderbuffers) F(glGenTextures) F(glGetError)     \
    F(glGetProgramiv) F(glGetShaderiv)                \
    F(glGetUniformLocation) F(glLinkProgram) F(glPixelStorei) F(glReadPixels)                      \
    F(glRenderbufferStorage) F(glScissor) F(glShaderSource) F(glTexImage2D) F(glTexParameteri)     \
    F(glUniform2f) F(glUniform4f) F(glUseProgram) F(glVertexAttribPointer)      \
    F(glViewport)
#define PLACE(name) static __typeof__(name) *p_##name;
USED(PLACE)
#define gl(name) p_gl##name
#define egl(name) p_egl##name

enum { SECONDS = 14, WIDE = 1920, HIGH = 1080, MOST = 64, QUADS = 100, POSTERS = 8 };
static uint32_t pixels[WIDE * HIGH];
static uint32_t page[WIDE * HIGH];

struct target {
    int w, h;
    GLuint texture, frame;
};
struct corner {
    GLfloat x, y, u, v;
    uint8_t tint[4];
};
static struct corner corners[QUADS * 6];
static EGLDisplay display;
static EGLConfig config;
static EGLSurface nowhere;
static EGLContext context;
static unsigned (*chip_memory)(struct piece *, unsigned);
static GLuint plain, round_edges, size_place, background, hero, text, poster[POSTERS];

static double now(clockid_t clock) {
    struct timespec t;
    clock_gettime(clock, &t);
    return t.tv_sec * 1e3 + t.tv_nsec / 1e6;
}

// One line of the report. Collect first, print at the end of the step.
static struct {
    double wall[MOST], begin, cpu, cpu_begin;
    int n;
} line;
static void from(void) {
    line.cpu_begin = now(CLOCK_PROCESS_CPUTIME_ID);
    line.begin = now(CLOCK_MONOTONIC);
}
static void to(void) {
    line.wall[line.n++] = now(CLOCK_MONOTONIC) - line.begin;
    line.cpu += now(CLOCK_PROCESS_CPUTIME_ID) - line.cpu_begin;
}
static int order(const void *a, const void *b) {
    double x = *(const double *)a, y = *(const double *)b;
    return (x > y) - (x < y);
}
static void say(const char *name) {
    qsort(line.wall, line.n, sizeof *line.wall, order);
    printf("  %-44s %7.1f %7.1f %7.1f\n", name, line.wall[line.n / 2], line.wall[line.n - 1],
           line.cpu / line.n);
    fflush(stdout);
    line.n = 0;
    line.cpu = 0;
}

__attribute__((noreturn)) static void stop(const char *what) {
    printf("STOP: %s (EGL %x, GL %x)\n", what, egl(GetError) ? egl(GetError)() : 0,
           gl(GetError) ? gl(GetError)() : 0);
    fflush(stdout);
    _exit(1);
}

static const char *vertex = "attribute vec2 place; attribute vec2 at; attribute vec4 tint;"
                            "varying vec2 point; varying vec4 color;"
                            "void main() { gl_Position = vec4(place, 0.0, 1.0); point = at;"
                            " color = tint; }";
static const char *flat_picture =
    "precision mediump float; varying vec2 point; varying vec4 color; uniform sampler2D from;"
    "void main() { gl_FragColor = texture2D(from, point) * color; }";
// A picture with round corners: how far a point is outside of a smaller box says how much of it
// is left.
static const char *round_picture =
    "precision mediump float; varying vec2 point; varying vec4 color; uniform sampler2D from;"
    "uniform vec2 size; void main() { const float corner = 12.0;"
    " vec2 out_of = abs(point - 0.5) * size - size * 0.5 + corner;"
    " float far = length(max(out_of, 0.0)) - corner;"
    " gl_FragColor = texture2D(from, point) * color * clamp(0.5 - far, 0.0, 1.0); }";

static GLuint program(const char *fragment) {
    GLuint made = gl(CreateProgram)();
    const char *source[] = {vertex, fragment};
    const GLenum kind[] = {GL_VERTEX_SHADER, GL_FRAGMENT_SHADER};
    GLint good = 0;
    for (int i = 0; i < 2; i++) {
        GLuint shader = gl(CreateShader)(kind[i]);
        gl(ShaderSource)(shader, 1, source + i, NULL);
        gl(CompileShader)(shader);
        gl(GetShaderiv)(shader, GL_COMPILE_STATUS, &good);
        if (!good)
            stop("a shader does not compile");
        gl(AttachShader)(made, shader);
    }
    gl(BindAttribLocation)(made, 0, "place");
    gl(BindAttribLocation)(made, 1, "at");
    gl(BindAttribLocation)(made, 2, "tint");
    gl(LinkProgram)(made);
    gl(GetProgramiv)(made, GL_LINK_STATUS, &good);
    if (!good)
        stop("a program does not link");
    return made;
}

static GLuint picture(int w, int h, GLenum format, GLenum kind, const void *data) {
    GLuint made;
    gl(GenTextures)(1, &made);
    gl(BindTexture)(GL_TEXTURE_2D, made);
    gl(TexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
    gl(TexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
    gl(TexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    gl(TexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    gl(TexImage2D)(GL_TEXTURE_2D, 0, format, w, h, 0, format, kind, data);
    return made;
}

static struct target target(int w, int h, GLenum format, GLenum kind) {
    struct target made = {.w = w, .h = h, .texture = picture(w, h, format, kind, NULL)};
    GLuint depth;
    gl(GenFramebuffers)(1, &made.frame);
    gl(BindFramebuffer)(GL_FRAMEBUFFER, made.frame);
    gl(FramebufferTexture2D)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, made.texture, 0);
    gl(GenRenderbuffers)(1, &depth);
    gl(BindRenderbuffer)(GL_RENDERBUFFER, depth);
    gl(RenderbufferStorage)(GL_RENDERBUFFER, GL_DEPTH24_STENCIL8_OES, w, h);
    gl(FramebufferRenderbuffer)(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_RENDERBUFFER, depth);
    gl(FramebufferRenderbuffer)(GL_FRAMEBUFFER, GL_STENCIL_ATTACHMENT, GL_RENDERBUFFER, depth);
    if (gl(CheckFramebufferStatus)(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE)
        made.frame = 0;
    return made;
}

// Places are parts of the picture from 0 to 1, from its upper left corner.
static int quad(int n, float x, float y, float w, float h, uint32_t tint) {
    static const uint8_t order_of[] = {0, 1, 2, 2, 1, 3};
    for (int i = 0; i < 6; i++) {
        float right = order_of[i] & 1, low = order_of[i] >> 1;
        struct corner *c = corners + n * 6 + i;
        *c = (struct corner){(x + right * w) * 2 - 1, 1 - (y + low * h) * 2, right, low, {0}};
        memcpy(c->tint, &tint, 4);
    }
    return n + 1;
}

static void draw(GLuint with, GLuint from_picture, int first, int count) {
    gl(UseProgram)(with);
    gl(BindTexture)(GL_TEXTURE_2D, from_picture);
    gl(DrawArrays)(GL_TRIANGLES, first * 6, count * 6);
}

static void send_corners(int n) {
    gl(BufferData)(GL_ARRAY_BUFFER, n * 6 * sizeof *corners, corners, GL_DYNAMIC_DRAW);
}

static void aim(const struct target *at) {
    gl(BindFramebuffer)(GL_FRAMEBUFFER, at->frame);
    gl(Viewport)(0, 0, at->w, at->h);
}

static void scene(const struct target *at, int step) {
    const uint32_t full = 0xffffffff, shade = 0x80800000;
    float moved = step % 16 * 0.002f;
    int n = quad(0, 0, 0, 1, 1, full);
    n = quad(n, 0.4f, 0, 0.6f, 0.55f, full);
    n = quad(n, 0.4f, 0, 0.6f, 0.55f, shade);
    int posters = n;
    for (int i = 0; i < 16; i++)
        n = quad(n, 0.05f + i % 8 * 0.12f - moved, i < 8 ? 0.55f : 0.86f, 0.11f, 0.27f, full);
    int words = n;
    for (int i = 0; i < 40; i++)
        n = quad(n, 0.05f + i % 5 * 0.18f, 0.05f + i / 5 * 0.055f, 0.16f, 0.04f, full);
    send_corners(n);
    aim(at);
    gl(Clear)(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT | GL_STENCIL_BUFFER_BIT);
    draw(plain, background, 0, 1);
    draw(plain, hero, 1, 1);
    draw(plain, background, 2, 1);
    gl(Enable)(GL_SCISSOR_TEST);
    gl(UseProgram)(round_edges);
    gl(Uniform2f)(size_place, at->w * 0.11f, at->h * 0.27f);
    for (int i = 0; i < 16; i++) {
        gl(Scissor)(0, 0, at->w, i < 8 ? at->h / 2 : at->h / 6);
        draw(i % 2 ? plain : round_edges, poster[i % POSTERS], posters + i, 1);
    }
    gl(Disable)(GL_SCISSOR_TEST);
    for (int i = 0; i < 40; i++)
        draw(plain, text, words + i, 1);
}

static void copy(GLuint source, const struct target *at) {
    send_corners(quad(0, 0, 0, 1, 1, 0xffffffff));
    aim(at);
    gl(Clear)(GL_COLOR_BUFFER_BIT);
    draw(plain, source, 0, 1);
}

// How a finished picture lies in the chip's memory. Rows of points, or squares of 16 x 16 points
// one after the other, in the order that Mesa's documentation of these chips calls u-interleaved.
struct layout {
    const uint8_t *start;
    int w, h, stride;
    bool squares, top_first, blue_first;
};
enum { SIDE = 16, SQUARE = SIDE * SIDE };

static uint32_t swap(uint32_t c) {
    return (c & 0xff00ff00) | (c & 0xff) << 16 | (c >> 16 & 0xff);
}
static int in_square(int x, int y) {
    int place = 0;
    for (int i = 0; i < 4; i++)
        place |= ((x ^ y) >> i & 1) << 2 * i | (y >> i & 1) << (2 * i + 1);
    return place;
}
// The point in column x of row y as it must stand in the memory. glReadPixels has left the truth
// in `pixels`, the lowest row first.
static uint32_t truth(const struct layout *l, int x, int y) {
    uint32_t c = pixels[(l->top_first ? l->h - 1 - y : y) * l->w + x];
    return l->blue_first ? swap(c) : c;
}
static uint32_t stored(const struct layout *l, int x, int y) {
    const uint32_t *at = (const uint32_t *)(l->start + (l->squares ? y / SIDE : y) * l->stride);
    return l->squares ? at[x / SIDE * SQUARE + in_square(x % SIDE, y % SIDE)] : at[x];
}

static bool fits(struct layout *l, const uint8_t *end) {
    const uint32_t *at = (const uint32_t *)l->start;
    if (at[0] != truth(l, 0, 0) || at[1] != truth(l, 1, 0))
        return false;
    l->squares = at[2] == truth(l, 1, 1) && at[3] == truth(l, 0, 1);
    int rows = l->squares ? (l->h + SIDE - 1) / SIDE : l->h;
    int least = l->squares ? (l->w + SIDE - 1) / SIDE * SQUARE * 4 : l->w * 4;
    for (l->stride = least; l->stride <= least + 4096; l->stride += 8)
        if (l->start + rows * l->stride <= end &&
            stored(l, 5, l->squares ? SIDE : 1) == truth(l, 5, l->squares ? SIDE : 1))
            return true;
    return false;
}

static struct layout find(int w, int h) {
    static struct piece pieces[1024];
    unsigned count = chip_memory(pieces, 1024);
    size_t all = 0;
    for (unsigned i = 0; i < count && i < 1024; i++)
        for (size_t at = 0; at + SQUARE * 4 <= pieces[i].bytes; at += 64) {
            const uint8_t *start = (const uint8_t *)pieces[i].start + at;
            for (int kind = 0; kind < 4; kind++) {
                struct layout l = {start, w, h, 0, false, kind & 1, kind & 2};
                if (*(const uint32_t *)start == truth(&l, 0, 0) &&
                    fits(&l, (const uint8_t *)pieces[i].start + pieces[i].bytes))
                    return l;
            }
        }
    for (unsigned i = 0; i < count && i < 1024; i++)
        all += pieces[i].bytes;
    printf("  not found in %u pieces with %u MB\n", count, (unsigned)(all >> 20));
    return (struct layout){0};
}

// Sixteen words at a time: the memory of the chip answers each request slowly, so ask for much.
static void big_steps(void *out, const void *in, int bytes) {
    __asm__ volatile("1: vldmia %1!, {d0-d7}\n subs %2, %2, #64\n vstmia %0!, {d0-d7}\n bgt 1b"
                     : "+r"(out), "+r"(in), "+r"(bytes)::"q0", "q1", "q2", "q3", "cc", "memory");
}
// Red and blue change places on the way from one row to another.
static void turn_row(uint32_t *out, const uint32_t *in, int points) {
    for (int x = 0; x < points; x += 16) {
        uint8x16x4_t c = vld4q_u8((const uint8_t *)(in + x));
        uint8x16_t red = c.val[0];
        c.val[0] = c.val[2];
        c.val[2] = red;
        vst4q_u8((uint8_t *)(out + x), c);
    }
}

// Rows `from` to `to` of the page: the upper row first, blue before red.
struct part {
    const struct layout *l;
    int from, to;
};
static void *fetch(void *argument) {
    const struct part *p = argument;
    const struct layout *l = p->l;
    uint32_t near[WIDE + 16] __attribute__((aligned(64)));
    static uint8_t order_of[SQUARE];
    if (!order_of[1])
        for (int i = 0; i < SQUARE; i++)
            order_of[i] = in_square(i % SIDE, i / SIDE);
    if (l->squares) {
        for (int y = p->from / SIDE; y < (p->to + SIDE - 1) / SIDE; y++)
            for (int x = 0; x < l->w; x += SIDE) {
                big_steps(near, l->start + y * l->stride + x * SIDE * 4, SQUARE * 4);
                for (int i = 0; i < SQUARE; i++) {
                    int row = y * SIDE + i / SIDE;
                    if (row < l->h)
                        page[(l->top_first ? row : l->h - 1 - row) * l->w + x + i % SIDE] =
                            l->blue_first ? near[order_of[i]] : swap(near[order_of[i]]);
                }
            }
        return NULL;
    }
    for (int y = p->from; y < p->to; y++) {
        const uint8_t *row = l->start + (l->top_first ? y : l->h - 1 - y) * l->stride;
        if (l->blue_first) {
            big_steps(page + y * l->w, row, l->w * 4);
        } else {
            big_steps(near, row, l->w * 4);
            turn_row(page + y * l->w, near, l->w);
        }
    }
    return NULL;
}
static void fetch_all(const struct layout *l, int threads) {
    int middle = l->h / 2 / SIDE * SIDE;
    struct part whole = {l, 0, l->h}, upper = {l, 0, middle}, lower = {l, middle, l->h};
    pthread_t helper;
    if (threads == 2 && !pthread_create(&helper, NULL, fetch, &upper)) {
        fetch(&lower);
        pthread_join(helper, NULL);
    } else {
        fetch(&whole);
    }
}
static int wrong_points(const struct layout *l) {
    int wrong = 0;
    for (int i = 0; i < l->w * l->h; i++)
        wrong += page[i] != swap(pixels[(l->h - 1 - i / l->w) * l->w + i % l->w]);
    return wrong;
}
static void read_slowly(int w, int h) {
    gl(ReadPixels)(0, 0, w, h, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
}

static struct layout look(const char *name, GLuint marks, const struct target *at) {
    printf(" %s\n", name);
    copy(marks, at);
    read_slowly(at->w, at->h);
    struct layout l = find(at->w, at->h);
    if (!l.start)
        return l;
    fetch_all(&l, 1);
    printf("  %s of %d bytes, %s row first, %s first, %d points wrong\n",
           l.squares ? "squares, rows of them" : "rows", l.stride, l.top_first ? "upper" : "lower",
           l.blue_first ? "blue" : "red", wrong_points(&l));
    int same = 0;
    for (int i = 0; i < 12; i++) {
        uint32_t point = 0;
        if (i % 3)
            scene(at, i);
        gl(ClearColor)(i / 16.f, 1 - i / 32.f, i % 2, 1);
        aim(at);
        gl(Clear)(GL_COLOR_BUFFER_BIT);
        gl(Finish)();
        uint32_t found = stored(&l, 7, 5);
        gl(ReadPixels)(7, 5, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, &point);
        same += found == (l.blue_first ? swap(point) : point);
    }
    gl(ClearColor)(0, 0, 0, 0);
    printf("  the next pictures come to the same place: %d of 12\n", same);
    int bytes = at->w * at->h * 4;
    for (int i = 0; i < 5; i++) {
        from();
        big_steps(page, l.start, bytes);
        to();
    }
    say("copy it");
    for (int i = 0; i < 5; i++) {
        from();
        memcpy(page, l.start, bytes);
        to();
    }
    say("copy it with memcpy");
    for (int threads = 1; threads <= 2; threads++) {
        for (int i = 0; i < 5; i++) {
            from();
            fetch_all(&l, threads);
            to();
        }
        say(threads == 1 ? "copy and turn it" : "copy and turn it with two threads");
    }
    return l;
}

static void both(const struct target *canvas, const struct layout *l, bool together, int threads) {
    double begin = now(CLOCK_MONOTONIC), cpu = now(CLOCK_PROCESS_CPUTIME_ID), end;
    int shown = 0;
    do {
        scene(canvas + shown % 2, shown);
        if (together) {
            gl(Flush)();
            fetch_all(l + (shown + 1) % 2, threads);
            gl(Finish)();
        } else {
            gl(Finish)();
            fetch_all(l + shown % 2, threads);
        }
        shown++;
        end = now(CLOCK_MONOTONIC);
    } while (end - begin < 800);
    printf("  menu, %s, %d thread%s: %.1f pictures per second, %.0f%% of one processor", together ?
           "drawing during the copy" : "in turns", threads, threads == 1 ? "" : "s",
           shown * 1e3 / (end - begin), (now(CLOCK_PROCESS_CPUTIME_ID) - cpu) * 100 / (end - begin));
    aim(canvas + (shown + 1) % 2);
    read_slowly(l->w, l->h);
    fetch_all(l + (shown + 1) % 2, 1);
    printf(", the last one has %d wrong points\n", wrong_points(l));
}

static void size(int w, int h) {
    printf("%d x %d%30s   middle   worst  processor\n", w, h, "");
    for (int i = 0; i < w * h; i++)
        pixels[i] = 0xff000000 | (i * 2654435761u >> 8);
    GLuint marks = picture(w, h, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
    struct target canvas[2] = {target(w, h, GL_RGBA, GL_UNSIGNED_BYTE),
                               target(w, h, GL_RGBA, GL_UNSIGNED_BYTE)};
    if (!canvas[0].frame || !canvas[1].frame)
        stop("no picture to draw into");
    struct layout l[2];
    l[0] = look("a texture, as WebKit uses", marks, canvas);
    if (l[0].start) {
        copy(marks, canvas + 1);
        read_slowly(w, h);
        l[1] = find(w, h);
        if (l[1].start) {
            both(canvas, l, false, 1);
            both(canvas, l, true, 1);
            both(canvas, l, true, 2);
        }
    }
    const EGLint area[] = {EGL_WIDTH, w, EGL_HEIGHT, h, EGL_NONE};
    EGLSurface surface = egl(CreatePbufferSurface)(display, config, area);
    if (!egl(MakeCurrent)(display, surface, surface, context))
        stop("no surface in memory");
    look("a surface in memory", marks, &(struct target){.w = w, .h = h});
    egl(MakeCurrent)(display, nowhere, nowhere, context);
    egl(DestroySurface)(display, surface);
    if (gl(GetError)() != GL_NO_ERROR)
        stop("the driver reports an error");
}

static void pictures(void) {
    for (int i = 0; i < 1280 * 720; i++)
        pixels[i] = 0xff604020;
    background = picture(1280, 720, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
    for (int i = 0; i < 1280 * 720; i++)
        pixels[i] = 0xff000000 | (i * 2654435761u >> 8);
    hero = picture(1280, 720, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
    for (int i = 0; i < POSTERS; i++)
        poster[i] = picture(320, 480, GL_RGBA, GL_UNSIGNED_BYTE, pixels + i * 999);
    for (int i = 0; i < 512 * 64; i++)
        pixels[i] = i / 3 % 2 ? 0xffffffff : 0;
    text = picture(512, 64, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
}

static void crashed(int signal) {
    (void)signal;
    static const char text[] = "STOP: a read outside of the mapped memory\n";
    _exit(write(1, text, sizeof text - 1) < 0 ? 2 : 3);
}

static int run(const char *library) {
    alarm(SECONDS);
    signal(SIGSEGV, crashed);
    signal(SIGBUS, crashed);
    void *driver = dlopen(library, RTLD_NOW | RTLD_LOCAL);
    if (!driver) {
        puts(dlerror());
        fflush(stdout);
        return 1;
    }
#define FIND(name)                                                                                 \
    p_##name = (__typeof__(p_##name))dlsym(driver, #name);                                         \
    if (!p_##name)                                                                                 \
        stop("the driver has no " #name);
    USED(FIND)
    chip_memory = (__typeof__(chip_memory))dlsym(driver, "lumo_gl_memory");
    if (!chip_memory)
        stop("the wrong libEGL.so.1");
    // Group 0 may use /dev/mali. Nothing else of root is needed from here on.
    if (geteuid() == 0 && (setgroups(0, NULL) || setresgid(0, 0, 0) ||
                           setresuid(26186, 26186, 26186)))
        stop("root cannot be given up");
    display = egl(GetDisplay)(EGL_DEFAULT_DISPLAY);
    EGLint major = 0, minor = 0, count = 0;
    if (!egl(Initialize)(display, &major, &minor))
        stop("the driver does not start");
    const EGLint wish[] = {EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE,
                           EGL_OPENGL_ES2_BIT, EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8,
                           EGL_ALPHA_SIZE, 8, EGL_NONE};
    const EGLint tiny[] = {EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE};
    const EGLint version[] = {EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE};
    egl(BindAPI)(EGL_OPENGL_ES_API);
    if (!egl(ChooseConfig)(display, wish, &config, 1, &count) || !count)
        stop("no fitting kind of picture");
    nowhere = egl(CreatePbufferSurface)(display, config, tiny);
    context = egl(CreateContext)(display, config, EGL_NO_CONTEXT, version);
    if (!egl(MakeCurrent)(display, nowhere, nowhere, context))
        stop("no context");
    plain = program(flat_picture);
    round_edges = program(round_picture);
    size_place = gl(GetUniformLocation)(round_edges, "size");
    GLuint buffer;
    gl(GenBuffers)(1, &buffer);
    gl(BindBuffer)(GL_ARRAY_BUFFER, buffer);
    for (int i = 0; i < 3; i++)
        gl(EnableVertexAttribArray)(i);
    gl(VertexAttribPointer)(0, 2, GL_FLOAT, 0, sizeof *corners, (void *)0);
    gl(VertexAttribPointer)(1, 2, GL_FLOAT, 0, sizeof *corners, (void *)8);
    gl(VertexAttribPointer)(2, 4, GL_UNSIGNED_BYTE, 1, sizeof *corners, (void *)16);
    gl(Enable)(GL_BLEND);
    gl(BlendFunc)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
    gl(PixelStorei)(GL_PACK_ALIGNMENT, 4);
    pictures();
    size(1280, 720);
    size(1920, 1080);
    puts("done");
    fflush(stdout);
    return 0;
}

// Another library as an argument is only for a try on a computer.
int main(int count, char **words) { _exit(run(count > 1 ? words[1] : "libEGL.so.1")); }
