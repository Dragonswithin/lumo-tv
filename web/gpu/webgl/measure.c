// SPDX-License-Identifier: GPL-2.0-or-later
// How long the TV's graphics chip takes for the menu of a web app with WebGL, step by step. A
// measurement for the TV only, never part of a release.
//
// The scene has the size and the mix of the real menus: a full background, a large picture with a
// shade, two rows of posters and forty pieces of text, in about sixty draws. It goes into a
// texture, as WebKit does it for a canvas. Each step ends with glFinish and prints milliseconds:
// the middle value, the worst one and the processor time.
//
// It draws only into textures. It has no window, shows nothing and opens no device itself. The
// driver opens /dev/mali. As soon as the driver is loaded, the program gives up root and keeps only
// the group that may use that device. It ends after 11 seconds at the latest, the control after 8.
//
// Built twice by measure.sh, which also says how to run it. "new" runs with the C library of Web Engine and loads the driver
// through front.c, as a page will. "old" (LUMO_OLD) runs with the TV's own C library, like the
// renderer in ../surface.c. It is the control if the new way fails.
#define _GNU_SOURCE
#include <EGL/egl.h>
#include <GLES2/gl2.h>
#include <GLES2/gl2ext.h>
#include <dlfcn.h>
#include <grp.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define USED(F)                                                                                    \
    F(eglGetDisplay) F(eglInitialize) F(eglChooseConfig) F(eglCreatePbufferSurface)                \
    F(eglCreateContext) F(eglMakeCurrent) F(eglQueryString) F(eglBindAPI) F(eglGetError)           \
    F(glActiveTexture) F(glAttachShader) F(glBindAttribLocation) F(glBindBuffer)                   \
    F(glBindFramebuffer) F(glBindRenderbuffer) F(glBindTexture) F(glBlendFunc) F(glBufferData)     \
    F(glCheckFramebufferStatus) F(glClear) F(glClearColor) F(glCompileShader) F(glCreateProgram)   \
    F(glCreateShader) F(glDisable) F(glDrawArrays) F(glEnable) F(glEnableVertexAttribArray)        \
    F(glFinish) F(glFlush) F(glFramebufferRenderbuffer) F(glFramebufferTexture2D) F(glGenBuffers)  \
    F(glGenFramebuffers) F(glGenRenderbuffers) F(glGenTextures) F(glGetError) F(glGetIntegerv)     \
    F(glGetProgramiv) F(glGetShaderPrecisionFormat) F(glGetShaderiv) F(glGetString)                \
    F(glGetUniformLocation) F(glLinkProgram) F(glPixelStorei) F(glReadPixels)                      \
    F(glRenderbufferStorage) F(glScissor) F(glShaderSource) F(glTexImage2D) F(glTexParameteri)     \
    F(glTexSubImage2D) F(glUniform2f) F(glUniform4f) F(glUseProgram) F(glVertexAttribPointer)      \
    F(glViewport)
#define PLACE(name) static __typeof__(name) *p_##name;
USED(PLACE)
#define gl(name) p_gl##name
#define egl(name) p_egl##name

#ifdef LUMO_OLD
enum { SECONDS = 8 };
#else
enum { SECONDS = 11 };
#endif
enum { WIDE = 1920, HIGH = 1080, MOST = 64, QUADS = 100, POSTERS = 8 };
static uint32_t pixels[WIDE * HIGH];
// Not static, or the compiler sees that nobody reads the page and leaves out the work.
extern uint32_t page[];
uint32_t page[WIDE * HIGH];

struct target {
    int w, h;
    GLuint texture, frame;
};
struct corner {
    GLfloat x, y, u, v;
    uint8_t tint[4];
};
static struct corner corners[QUADS * 6];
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

static void stop(const char *what) {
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

static void copy(const struct target *source, const struct target *at) {
    send_corners(quad(0, 0, 0, 1, 1, 0xffffffff));
    aim(at);
    gl(Clear)(GL_COLOR_BUFFER_BIT);
    draw(plain, source->texture, 0, 1);
}

// What a page needs of a picture from the chip: the first row on top, and blue before red.
static void turn(int w, int h) {
    for (int y = 0; y < h; y++) {
        const uint32_t *restrict source = pixels + (h - 1 - y) * w;
        uint32_t *restrict out = page + y * w;
        for (int x = 0; x < w; x++) {
            uint32_t c = source[x];
            out[x] = (c & 0xff00ff00) | (c & 0xff) << 16 | (c >> 16 & 0xff);
        }
    }
}

static void size(int w, int h, const struct target *whole) {
    char name[64];
    printf("%d x %d%30s   middle   worst  processor\n", w, h, "");
    struct target canvas[2] = {target(w, h, GL_RGBA, GL_UNSIGNED_BYTE),
                               target(w, h, GL_RGBA, GL_UNSIGNED_BYTE)};
    struct target half = target(w / 2, h / 2, GL_RGBA, GL_UNSIGNED_BYTE);
    struct target small = target(w, h, GL_RGB, GL_UNSIGNED_SHORT_5_6_5);
    if (!canvas[0].frame || !canvas[1].frame || !half.frame)
        stop("no picture to draw into");
    for (int i = 0; i < 9; i++) {
        from();
        scene(canvas, i);
        gl(Finish)();
        to();
    }
    say("draw the menu");
    uint32_t point = 0;
    for (int i = 0; i < 6; i++) {
        scene(canvas, i);
        gl(Finish)();
        aim(canvas);
        gl(Clear)(GL_COLOR_BUFFER_BIT);
        from();
        gl(ReadPixels)(0, 0, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, &point);
        to();
    }
    say("read one point after a clear");
    for (int i = 0; i < 5; i++) {
        scene(canvas, i);
        gl(Finish)();
        from();
        gl(ReadPixels)(0, 0, w, h, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
        to();
    }
    say("read all of it");
    // The background is the same everywhere, and nothing covers this corner.
    printf("  the picture is %s\n", pixels[w * (h - 2) + 1] == 0xff604020 ? "right" : "WRONG");
    for (int i = 0; i < 5; i++) {
        from();
        turn(w, h);
        to();
    }
    say("turn it for the page");
    for (int i = 0; i < 6; i++) {
        from();
        copy(canvas, whole);
        gl(Finish)();
        to();
    }
    say("draw it once more at 1920 x 1080");
    for (int i = 0; i < 5; i++) {
        from();
        copy(canvas, &half);
        gl(ReadPixels)(0, 0, half.w, half.h, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
        to();
    }
    say("make it half as wide and high, then read");
    if (small.frame) {
        GLint format = 0, kind = 0;
        aim(&small);
        gl(GetIntegerv)(GL_IMPLEMENTATION_COLOR_READ_FORMAT, &format);
        gl(GetIntegerv)(GL_IMPLEMENTATION_COLOR_READ_TYPE, &kind);
        for (int i = 0; i < 5; i++) {
            scene(&small, i);
            gl(Finish)();
            from();
            gl(ReadPixels)(0, 0, w, h, format, kind, pixels);
            to();
        }
        snprintf(name, sizeof name, "read all with 16 bits per point (%x %x)", format, kind);
        say(name);
    }
    double begin = now(CLOCK_MONOTONIC), cpu = now(CLOCK_PROCESS_CPUTIME_ID), end;
    int shown = 0;
    // The chip draws the next picture while the processor fetches the last one.
    do {
        scene(canvas + shown % 2, shown);
        gl(Flush)();
        aim(canvas + (shown + 1) % 2);
        gl(ReadPixels)(0, 0, w, h, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
        turn(w, h);
        shown++;
        end = now(CLOCK_MONOTONIC);
    } while (end - begin < 1200);
    printf("  all together: %.1f pictures per second, %.0f%% of one processor\n",
           shown * 1e3 / (end - begin), (now(CLOCK_PROCESS_CPUTIME_ID) - cpu) * 100 / (end - begin));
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
    for (int i = 0; i < 6; i++) {
        from();
        gl(TexSubImage2D)(GL_TEXTURE_2D, 0, 0, 0, 1280, 720, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
        gl(Finish)();
        to();
    }
    say("send a picture of 1280 x 720 to the chip");
    for (int i = 0; i < POSTERS; i++) {
        from();
        poster[i] = picture(320, 480, GL_RGBA, GL_UNSIGNED_BYTE, pixels + i * 999);
        to();
    }
    say("send a new poster of 320 x 480");
    for (int i = 0; i < 512 * 64; i++)
        pixels[i] = i / 3 % 2 ? 0xffffffff : 0;
    text = picture(512, 64, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
}

static int run(const char *library) {
    alarm(SECONDS);
    double begin = now(CLOCK_MONOTONIC);
    void *driver = dlopen(library, RTLD_NOW | RTLD_LOCAL);
    if (!driver) {
        printf("STOP: %s\n", dlerror());
        fflush(stdout);
        return 1;
    }
#define FIND(name)                                                                                 \
    p_##name = (__typeof__(p_##name))dlsym(driver, #name);                                         \
    if (!p_##name)                                                                                 \
        stop("the driver has no " #name);
    USED(FIND)
    // Group 0 may use /dev/mali. Nothing else of root is needed from here on.
    if (geteuid() == 0 && (setgroups(0, NULL) || setresgid(0, 0, 0) ||
                           setresuid(26186, 26186, 26186)))
        stop("root cannot be given up");
    EGLDisplay display = egl(GetDisplay)(EGL_DEFAULT_DISPLAY);
    EGLint major = 0, minor = 0, count = 0;
    if (!egl(Initialize)(display, &major, &minor))
        stop("the driver does not start");
    const EGLint wish[] = {EGL_SURFACE_TYPE, EGL_PBUFFER_BIT, EGL_RENDERABLE_TYPE,
                           EGL_OPENGL_ES2_BIT, EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8,
                           EGL_ALPHA_SIZE, 8, EGL_NONE};
    const EGLint tiny[] = {EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE};
    const EGLint version[] = {EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE};
    EGLConfig config;
    egl(BindAPI)(EGL_OPENGL_ES_API);
    if (!egl(ChooseConfig)(display, wish, &config, 1, &count) || !count)
        stop("no fitting kind of picture");
    EGLSurface surface = egl(CreatePbufferSurface)(display, config, tiny);
    EGLContext context = egl(CreateContext)(display, config, EGL_NO_CONTEXT, version);
    if (!egl(MakeCurrent)(display, surface, surface, context))
        stop("no context");
    printf("ready after %.0f ms\n", now(CLOCK_MONOTONIC) - begin);
    begin = now(CLOCK_MONOTONIC);
    plain = program(flat_picture);
    round_edges = program(round_picture);
    size_place = gl(GetUniformLocation)(round_edges, "size");
    printf("two shader programs %.0f ms\n", now(CLOCK_MONOTONIC) - begin);
    printf("EGL %d.%d, %s, %s\nEGL has %s\nGL has %s\nlimits", major, minor,
           gl(GetString)(GL_RENDERER), gl(GetString)(GL_VERSION),
           egl(QueryString)(display, EGL_EXTENSIONS), gl(GetString)(GL_EXTENSIONS));
    static const GLenum limits[] = {GL_MAX_TEXTURE_SIZE, GL_MAX_RENDERBUFFER_SIZE,
                                    GL_MAX_TEXTURE_IMAGE_UNITS, GL_MAX_VERTEX_TEXTURE_IMAGE_UNITS,
                                    GL_MAX_VERTEX_ATTRIBS, GL_MAX_VARYING_VECTORS,
                                    GL_MAX_VERTEX_UNIFORM_VECTORS, GL_MAX_FRAGMENT_UNIFORM_VECTORS};
    for (unsigned i = 0; i < sizeof limits / sizeof *limits; i++) {
        GLint value = 0;
        gl(GetIntegerv)(limits[i], &value);
        printf(" %d", value);
    }
    GLint range[2] = {0}, precision = 0;
    gl(GetShaderPrecisionFormat)(GL_FRAGMENT_SHADER, GL_HIGH_FLOAT, range, &precision);
    printf(", high precision for points %d\n", precision);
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
    struct target whole = target(WIDE, HIGH, GL_RGBA, GL_UNSIGNED_BYTE);
    size(1280, 720, &whole);
    size(1920, 1080, &whole);
    puts("done");
    fflush(stdout);
    return 0;
}

#ifdef LUMO_OLD
// The TV's loader is older than the start files of the compiler, see ../surface.c.
__attribute__((noreturn)) void lumo_measure(void) { _exit(run("libMali.so")); }
#else
// Another library as an argument is only for a try on a computer.
int main(int count, char **words) { _exit(run(count > 1 ? words[1] : "libEGL.so.1")); }
#endif
