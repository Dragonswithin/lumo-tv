// SPDX-License-Identifier: GPL-2.0-or-later
// Brings a finished WebGL picture from the TV's graphics chip into the page's own memory.
//
// glReadPixels takes 51 ms for 1280 x 720, because the driver converts each point by itself. The
// points are already in this process, though: the driver maps the chip's memory, and driver.c notes
// where. A surface in memory lies there as plain rows in the page's own order of colors, the lowest
// row first (measured on the TV with measure.c). So the chip draws WebKit's texture upside down
// into such a surface, which costs the processor nothing, and the copy is one straight run. It
// takes 17 ms, or 9 ms with two threads.
//
// WebKit (web/gpu/tests/wpe-build/webkit-webgl.patch) finds lumoTakePicture with eglGetProcAddress
// and uses glReadPixels whenever the answer is 0.
//
// Nobody tells where the driver put the surface. It therefore has two rows more than the picture,
// and with each picture they get a new color. This file looks for a whole row of the first color
// with the second one right after it. Later pictures only need a look at both rows: when they have
// the new colors, the place is still right and the chip has finished. If the rows cannot be found,
// this way is over for the process.
//
// ANGLE keeps track of its own context's state, so everything here happens in another context that
// shares the textures. One canvas at a time has the surface. Another one gets it when the first has
// rested for a second. Any thread may call; a second caller at the same moment gets 0.
//
// WebKit also says when a canvas ends. A later context may get the same handle, and the shared
// textures of the old one would live on here.
#define _GNU_SOURCE
#include "driver.h"
#include <EGL/egl.h>
#include <GLES2/gl2.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <time.h>

enum {
    MARKS = 2,          // rows above the picture that prove its place
    LEAST = 128 * 128,  // points; glReadPixels needs only a millisecond for fewer
    WIDEST = 1920,      // the TV's screen; larger canvases are rare and take the slow way
    HIGHEST = 1080,
    PADDING = 4096,     // the most bytes to expect between two rows
    MOVING = 100,       // ms; pictures closer together than this are a movement
    RESTED = 1000,      // ms without a picture until another canvas may have the surface
};

static pthread_mutex_t one_caller = PTHREAD_MUTEX_INITIALIZER;
static bool over;
static uint32_t count;
static struct {
    EGLContext theirs, ours;
    EGLSurface surface;
    int w, h;
    GLint straight;
    double last;
    // The surface's lowest row, which is the picture's upper one, and the bytes from row to row.
    const uint8_t *start;
    int stride;
} now;

static double clock_ms(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1e3 + t.tv_nsec / 1e6;
}

// Two colors that no earlier picture had, as the words that stand in the memory: blue in the lowest
// byte, no transparency.
static uint32_t mark(int row) {
    uint32_t color = count * 2654435761u >> 8;
    return 0xff000000 | (row ? ~color & 0xffffff : color);
}
static bool marked(const uint8_t *row, int which) {
    const volatile uint32_t *point = (const volatile uint32_t *)row;
    return point[0] == mark(which) && point[now.w - 1] == mark(which);
}
static bool still_there(void) {
    const uint8_t *rows = now.start + now.h * now.stride;
    return now.start && marked(rows, 0) && marked(rows + now.stride, 1);
}

// Whether this piece of the chip's memory holds the surface. A row of one color cannot hide between
// two steps of its own length.
static bool look_in(const struct piece *piece, void *unused) {
    (void)unused;
    const uint8_t *begin = piece->start, *end = begin + piece->bytes;
    const int row = now.w * 4;
    for (const uint8_t *at = begin; end - at >= 4; at += row) {
        if (*(const volatile uint32_t *)at != mark(0))
            continue;
        const uint8_t *first = at;
        while (first > begin && at - first < row &&
               *(const volatile uint32_t *)(first - 4) == mark(0))
            first -= 4;
        for (int stride = row; stride <= row + PADDING; stride += 8)
            if (end - first >= stride + row && first - begin >= (ptrdiff_t)now.h * stride &&
                marked(first, 0) && marked(first + stride, 1)) {
                now.start = first - (ptrdiff_t)now.h * stride;
                now.stride = stride;
                return true;
            }
    }
    return false;
}

static GLuint shader(GLenum kind, const char *text) {
    GLuint made = glCreateShader(kind);
    glShaderSource(made, 1, &text, NULL);
    glCompileShader(made);
    return made;
}
// Set up everything that stays the same from picture to picture, in our own context.
static bool set_up(void) {
    static const GLfloat corners[] = {-1, -1, 1, -1, -1, 1, 1, 1};
    GLuint program = glCreateProgram(), buffer;
    GLint good = 0;
    // The picture's upper edge goes to the surface's lower one.
    glAttachShader(program, shader(GL_VERTEX_SHADER,
        "attribute vec2 place; varying vec2 point; void main() {"
        " gl_Position = vec4(place, 0.0, 1.0); point = vec2(place.x, -place.y) * 0.5 + 0.5; }"));
    // The page wants colors that are already multiplied with their opacity.
    glAttachShader(program, shader(GL_FRAGMENT_SHADER,
        "precision mediump float; varying vec2 point; uniform sampler2D from;"
        "uniform float straight; void main() { vec4 color = texture2D(from, point);"
        " gl_FragColor = vec4(color.rgb * mix(1.0, color.a, straight), color.a); }"));
    glBindAttribLocation(program, 0, "place");
    glLinkProgram(program);
    glGetProgramiv(program, GL_LINK_STATUS, &good);
    if (!good)
        return false;
    glUseProgram(program);
    now.straight = glGetUniformLocation(program, "straight");
    glGenBuffers(1, &buffer);
    glBindBuffer(GL_ARRAY_BUFFER, buffer);
    glBufferData(GL_ARRAY_BUFFER, sizeof corners, corners, GL_STATIC_DRAW);
    glEnableVertexAttribArray(0);
    glVertexAttribPointer(0, 2, GL_FLOAT, GL_FALSE, 0, NULL);
    return glGetError() == GL_NO_ERROR;
}

static void clear_away(EGLDisplay display) {
    if (now.surface)
        eglDestroySurface(display, now.surface);
    if (now.ours)
        eglDestroyContext(display, now.ours);
    memset(&now, 0, sizeof now);
}
static bool begin(EGLDisplay display, EGLContext theirs, int w, int h) {
    const EGLint wish[] = {EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE,
                           EGL_OPENGL_ES2_BIT, EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8,
                           EGL_ALPHA_SIZE, 8, EGL_NONE};
    const EGLint area[] = {EGL_WIDTH, w, EGL_HEIGHT, h + MARKS, EGL_NONE};
    const EGLint version[] = {EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE};
    EGLConfig config;
    EGLint found = 0;
    clear_away(display);
    if (!eglChooseConfig(display, wish, &config, 1, &found) || !found)
        return false;
    now.surface = eglCreatePbufferSurface(display, config, area);
    now.ours = eglCreateContext(display, config, theirs, version);
    now.theirs = theirs;
    now.w = w;
    now.h = h;
    return now.surface && now.ours && eglMakeCurrent(display, now.surface, now.surface, now.ours) &&
           set_up();
}

static void draw(GLuint texture, bool straight) {
    count++;
    glDisable(GL_SCISSOR_TEST);
    glClear(GL_COLOR_BUFFER_BIT);
    glViewport(0, 0, now.w, now.h);
    glBindTexture(GL_TEXTURE_2D, texture);
    glUniform1f(now.straight, straight);
    glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);
    glEnable(GL_SCISSOR_TEST);
    for (int i = 0; i < MARKS; i++) {
        uint32_t color = mark(i);
        glScissor(0, now.h + i, now.w, 1);
        glClearColor((color >> 16 & 255) / 255.f, (color >> 8 & 255) / 255.f, (color & 255) / 255.f,
                     1);
        glClear(GL_COLOR_BUFFER_BIT);
    }
    glFinish();
}

// Rows `from` to `to` of the picture.
struct part {
    int from, to;
    uint8_t *out;
    size_t out_stride;
};
// The chip's memory answers each request slowly, so ask for 64 bytes at a time. memcpy takes four
// times as long here.
static void *copy(void *argument) {
    const struct part *part = argument;
    const int row = now.w * 4;
    for (int y = part->from; y < part->to; y++) {
        const uint8_t *in = now.start + (ptrdiff_t)y * now.stride;
        uint8_t *out = part->out + y * part->out_stride;
        int left = row & ~63;
        __asm__ volatile("1: vldmia %1!, {d0-d7}\n subs %2, %2, #64\n vstmia %0!, {d0-d7}\n bgt 1b"
                         : "+r"(out), "+r"(in), "+r"(left)::"q0", "q1", "q2", "q3", "cc", "memory");
        memcpy(out, in, row & 63);
    }
    return NULL;
}
static void copy_all(uint8_t *out, size_t out_stride, bool two_threads) {
    struct part upper = {0, now.h / 2, out, out_stride}, lower = {now.h / 2, now.h, out, out_stride};
    pthread_t helper;
    bool helped = two_threads && !pthread_create(&helper, NULL, copy, &upper);
    copy(&lower);
    if (helped)
        pthread_join(helper, NULL);
    else
        copy(&upper);
}

static bool in_place(GLuint texture, bool straight) {
    draw(texture, straight);
    return still_there() || driver_search(look_in, NULL);
}

// Copy the picture in `texture`, a finished one of the current context, to `out`: the upper row
// first, blue before red, colors multiplied with their opacity. `straight` says that the texture's
// are not. The current context is the same afterwards. Returns 1, or 0 if nothing was written.
// Texture 0 means that the canvas of the current context ends.
int lumo_take_picture(unsigned texture, int w, int h, int straight, void *out, size_t out_stride) {
    if (!texture) {
        pthread_mutex_lock(&one_caller);
        if (now.ours && now.theirs == eglGetCurrentContext())
            clear_away(eglGetCurrentDisplay());
        pthread_mutex_unlock(&one_caller);
        return 0;
    }
    if (w <= 0 || h <= 0 || w > WIDEST || h > HIGHEST || w * h < LEAST ||
        pthread_mutex_trylock(&one_caller))
        return 0;
    const EGLDisplay display = eglGetCurrentDisplay();
    const EGLContext theirs = eglGetCurrentContext();
    const EGLSurface to_draw = eglGetCurrentSurface(EGL_DRAW);
    const EGLSurface to_read = eglGetCurrentSurface(EGL_READ);
    const double time = clock_ms(), since = time - now.last;
    const bool same = now.ours && now.theirs == theirs && now.w == w && now.h == h;
    bool good = false;
    if (!over && theirs && (same || !now.ours || since > RESTED)) {
        const bool first = !count;
        // Another context may only use a texture that is complete.
        glFinish();
        good = (same ? eglMakeCurrent(display, now.surface, now.surface, now.ours)
                     : begin(display, theirs, w, h)) && in_place(texture, straight);
        if (!eglMakeCurrent(display, to_draw, to_read, theirs))
            good = false;
        if (first || !good)
            fprintf(stderr, "WebGL: pictures come %s\n",
                    good ? "straight from the driver's memory" : "through glReadPixels");
        if (good) {
            copy_all(out, out_stride, same && since < MOVING);
            now.last = time;
        } else {
            over = true;
            clear_away(display);
        }
    }
    pthread_mutex_unlock(&one_caller);
    return good;
}
