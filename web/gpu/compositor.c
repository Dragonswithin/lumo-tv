// SPDX-License-Identifier: GPL-2.0-or-later
// The renderer keeps one opaque page and a temporary rectangle on the GPU.
// WebKit paints the endpoints once. Intermediate motion costs only quads.
// Video has independent luma and chroma textures and no CPU RGB conversion.
// The window build also turns films of Player by quarter turns (local_movie).
#ifdef LUMO_CAST_WINDOW
#include "../../cast/gpu/reader.h"
#endif
#include "compositor.h"
#include <GLES2/gl2.h>
#include <GLES2/gl2ext.h>
#include <errno.h>
#include <stddef.h>
#include <string.h>
#include <unistd.h>

static const struct rect page = {0, 0, WIDTH, HEIGHT};
static const GLfloat corners[] = {0, 0, 1, 0, 0, 1, 1, 1};
static const char vertex[] =
    "attribute vec2 corner; uniform vec4 region; varying mediump vec2 uv;"
    "void main(){uv=region.xy+corner*region.zw;"
    "gl_Position=vec4(2.0*corner.x-1.0,1.0-2.0*corner.y,0.0,1.0);}";
#if !defined(LUMO_CAST_WINDOW) && !defined(LUMO_OFFSCREEN)
#define LUMO_LOCAL_VIDEO
// Commands 16 to 31 are four quarter turns, clockwise, times the four kinds of
// color. The vertices say for each corner of the screen which corner of the
// picture belongs there, so the turn costs nothing.
enum { LOCAL_FIRST = 16, LOCAL_LAST = 31 };
static const char local_vertex[] =
    "attribute vec2 corner; uniform vec4 region; varying mediump vec2 uv;"
    // The place in the picture, across and down, is x or y of the corner or 1 minus that.
    "uniform vec3 across, down;"
    "void main(){vec3 at=vec3(corner,1.0);"
    "uv=region.xy+vec2(dot(across,at),dot(down,at))*region.zw;"
    "gl_Position=vec4(2.0*corner.x-1.0,1.0-2.0*corner.y,0.0,1.0);}";
static GLint across, down;
// For no turn and one, two and three quarter turns.
static const GLfloat turns[4][2][3] = {
    {{1, 0, 0}, {0, 1, 0}},
    {{0, 1, 0}, {-1, 0, 1}},
    {{-1, 0, 1}, {0, -1, 1}},
    {{0, -1, 1}, {1, 0, 0}},
};

static bool local_movie(struct command c) {
    return c.op >= LOCAL_FIRST && c.op <= LOCAL_LAST;
}
#endif
static const char ui[] =
    "precision mediump float; varying vec2 uv; uniform sampler2D image;"
    // Preserve alpha for both the player and the TV's own controls.
    "void main(){gl_FragColor=texture2D(image,uv).bgra;}";
static const char film[] =
    "precision mediump float; varying vec2 uv; uniform sampler2D luma,cb,cr;"
    "uniform mat3 rgb; uniform vec3 zero;"
    "void main(){vec3 sampleYuv=vec3(texture2D(luma,uv).r,texture2D(cb,uv).r,"
    "texture2D(cr,uv).r); gl_FragColor=vec4(rgb*(sampleYuv-zero),1.0);}";

struct program {
    GLuint id;
    GLint region;
};

struct texture {
    GLuint id;
    int width, height;
};

static struct program picture, video, blit;
static bool scaled;
static GLuint target;
static struct texture converted;
static GLint matrix, zero;
static struct texture background, overlay, planes[3];
static uint8_t pixels[WIDTH * HEIGHT * 4];
static struct command motion;
static struct command last_movie;
// A player can supply a title and transport strip. The two regions
// share one texture and can only cover the outer half of the screen.
static struct texture player, menu;
static int title_rows, transport_rows;
#ifdef LUMO_LOCAL_VIDEO
enum { CONTROL_COUNT = 4 };
#else
enum { CONTROL_COUNT = 2 };
#endif
static struct {
    struct texture t;
    struct rect area;
} controls[CONTROL_COUNT];
static bool loaded;

static GLuint shader(GLenum kind, const char *source) {
    GLuint id = glCreateShader(kind);
    if (!id)
        return 0;
    glShaderSource(id, 1, &source, NULL);
    glCompileShader(id);
    GLint ok = 0;
    glGetShaderiv(id, GL_COMPILE_STATUS, &ok);
    if (!ok) {
        glDeleteShader(id);
        return 0;
    }
    return id;
}

static bool link_program(struct program *p, const char *fragment) {
    const char *geometry = vertex;
#ifdef LUMO_LOCAL_VIDEO
    if (p == &video)
        geometry = local_vertex;
#endif
    GLuint vs = shader(GL_VERTEX_SHADER, geometry);
    GLuint fs = shader(GL_FRAGMENT_SHADER, fragment);
    if (!vs || !fs || !(p->id = glCreateProgram()))
        return false;
    glAttachShader(p->id, vs);
    glAttachShader(p->id, fs);
    glBindAttribLocation(p->id, 0, "corner");
    glLinkProgram(p->id);
    glDeleteShader(vs);
    glDeleteShader(fs);
    GLint ok = 0;
    glGetProgramiv(p->id, GL_LINK_STATUS, &ok);
    if (ok)
        p->region = glGetUniformLocation(p->id, "region");
    return ok && p->region >= 0;
}

static GLenum page_format = GL_RGBA;

// WPE supplies BGRA rows. Prefer the native format when the driver
// advertises it. The RGBA path swaps the two channels in the shader.
static bool supports_bgra(void) {
    const char *extensions = (const char *)glGetString(GL_EXTENSIONS);
    const char name[] = "GL_EXT_texture_format_BGRA8888";
    if (extensions) {
        const char *p = extensions;
        while ((p = strstr(p, name))) {
            char after = p[sizeof name - 1];
            if ((p == extensions || p[-1] == ' ') && (!after || after == ' '))
                return true;
            p += sizeof name - 1;
        }
    }
    return false;
}

static bool programs(void) {
    // Both the converted movie and retained Web pages are opaque. The
    // same texture lookup also preserves alpha for the two sets of
    // controls. Only BGRA uploads on RGBA-only drivers need a swizzle.
    if (!link_program(&blit,
            "precision mediump float; varying vec2 uv; uniform sampler2D image;"
            "void main(){gl_FragColor=texture2D(image,uv);}"))
        return false;
    glUseProgram(blit.id);
    glUniform1i(glGetUniformLocation(blit.id, "image"), 0);
    if (supports_bgra()) {
        page_format = GL_BGRA_EXT;
        picture = blit;
    } else {
        if (!link_program(&picture, ui))
            return false;
        glUseProgram(picture.id);
        glUniform1i(glGetUniformLocation(picture.id, "image"), 0);
    }
    if (!link_program(&video, film))
        return false;
    glUseProgram(video.id);
    glUniform1i(glGetUniformLocation(video.id, "luma"), 0);
    glUniform1i(glGetUniformLocation(video.id, "cb"), 1);
    glUniform1i(glGetUniformLocation(video.id, "cr"), 2);
    matrix = glGetUniformLocation(video.id, "rgb");
    zero = glGetUniformLocation(video.id, "zero");
#ifdef LUMO_LOCAL_VIDEO
    across = glGetUniformLocation(video.id, "across");
    down = glGetUniformLocation(video.id, "down");
    if (across < 0 || down < 0)
        return false;
#endif
    glVertexAttribPointer(0, 2, GL_FLOAT, GL_FALSE, 0, corners);
    glEnableVertexAttribArray(0);
    glDisable(GL_DITHER);
    glPixelStorei(GL_UNPACK_ALIGNMENT, 1);
    glBlendFuncSeparate(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA, GL_ZERO, GL_ONE);
    return matrix >= 0 && zero >= 0 && glGetError() == GL_NO_ERROR;
}

static void upload(struct texture *t, int unit, int w, int h, GLenum format, const void *data) {
    glActiveTexture(GL_TEXTURE0 + unit);
    if (!t->id) {
        glGenTextures(1, &t->id);
        glBindTexture(GL_TEXTURE_2D, t->id);
        // No mipmaps or tiling. Every upload may be non-power-of-two on ES 2.
        GLint filter = format == GL_LUMINANCE ? GL_LINEAR : GL_NEAREST;
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, filter);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, filter);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    } else {
        glBindTexture(GL_TEXTURE_2D, t->id);
    }
    if (t->width != w || t->height != h) {
        glTexImage2D(GL_TEXTURE_2D, 0, format, w, h, 0, format, GL_UNSIGNED_BYTE, data);
        t->width = w;
        t->height = h;
    } else {
        glTexSubImage2D(GL_TEXTURE_2D, 0, 0, 0, w, h, format, GL_UNSIGNED_BYTE, data);
    }
}

static void update(struct rect r) {
    if (!loaded) {
        upload(&background, 0, WIDTH, HEIGHT, page_format, pixels);
        loaded = true;
    } else {
        glActiveTexture(GL_TEXTURE0);
        glBindTexture(GL_TEXTURE_2D, background.id);
        glTexSubImage2D(GL_TEXTURE_2D, 0, r.x, r.y, r.w, r.h, page_format, GL_UNSIGNED_BYTE, pixels);
    }
}

static void bounds(struct rect r) {
    glViewport(r.x, HEIGHT - r.y - r.h, r.w, r.h);
}

static void tile(struct texture t, struct rect from, struct rect to) {
    glBindTexture(GL_TEXTURE_2D, t.id);
    glUseProgram(picture.id);
    glUniform4f(picture.region, (float)from.x / t.width, (float)from.y / t.height,
                (float)from.w / t.width, (float)from.h / t.height);
    bounds(to);
    glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);
}

static bool full_motion(void) {
    // The validated area fits the page, so these dimensions imply (0, 0).
    return motion.op && motion.area.w == WIDTH && motion.area.h == HEIGHT;
}

static void draw(int p) {
    glActiveTexture(GL_TEXTURE0);
    if (p == ONE && full_motion()) {
        tile(overlay, page, page);
        return;
    }
    bool scroll = motion.op == SCROLL && p > 0;
    if (!scroll)
        tile(background, page, page);
    if (!motion.op || !p)
        return;
    struct rect r = motion.area;
    struct rect patch = {0, 0, r.w, r.h};
    glEnable(GL_SCISSOR_TEST);
    if (!scroll) {
        glScissor(r.x, HEIGHT - r.y - r.h, r.w, r.h);
        if (p != ONE) {
            // A page fade has one weight for the entire rectangle.
            glBlendColor(0, 0, 0, (float)p / ONE);
            glBlendFuncSeparate(GL_CONSTANT_ALPHA, GL_ONE_MINUS_CONSTANT_ALPHA, GL_ZERO, GL_ONE);
            glEnable(GL_BLEND);
        }
        tile(overlay, patch, r);
        if (p != ONE) {
            glDisable(GL_BLEND);
            glBlendFuncSeparate(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA, GL_ZERO, GL_ONE);
        }
    } else {
        // Every slot needs the complete page. Both shelves are opaque,
        // so shade the background only outside the scrolling rectangle.
        const struct rect outside[] = {
            {0, 0, WIDTH, r.y},
            {0, r.y + r.h, WIDTH, HEIGHT - r.y - r.h},
            {0, r.y, r.x, r.h},
            {r.x + r.w, r.y, WIDTH - r.x - r.w, r.h},
        };
        for (size_t i = 0; i < sizeof outside / sizeof *outside; i++) {
            struct rect box = outside[i];
            if (box.w && box.h) {
                glScissor(box.x, HEIGHT - box.y - box.h, box.w, box.h);
                tile(background, page, page);
            }
        }

        // Keep the original viewport and texture coordinates. The next
        // shelf covers all but one strip of the old shelf, even if a
        // poster or focus ring changed during the scroll.
        int dx = motion.a * p / ONE, dy = motion.b * p / ONE;
        struct rect old = {r.x - dx, r.y - dy, r.w, r.h};
        struct rect next = {old.x + motion.a, old.y + motion.b, r.w, r.h};
        struct rect edge = r;
        if (motion.a) {
            edge.w = motion.a > 0 ? next.x - r.x : r.x - next.x;
            if (motion.a < 0)
                edge.x += r.w - edge.w;
        } else {
            edge.h = motion.b > 0 ? next.y - r.y : r.y - next.y;
            if (motion.b < 0)
                edge.y += r.h - edge.h;
        }
        // At the final step the incoming shelf covers the whole
        // rectangle. No old shelf pixels survive.
        if (edge.w && edge.h) {
            glScissor(edge.x, HEIGHT - edge.y - edge.h, edge.w, edge.h);
            tile(background, r, old);
        }
        // At a full-width or full-height shift the first eased step
        // can round to zero pixels of the incoming shelf.
        if (edge.w != r.w || edge.h != r.h) {
            glScissor(r.x, HEIGHT - r.y - r.h, r.w, r.h);
            tile(overlay, patch, next);
        }
    }
    glDisable(GL_SCISSOR_TEST);
}

static int take(void *data, size_t n);

#ifndef LUMO_OFFSCREEN
// The TV samples these four isolated texels. A wrong pitch can leave
// whole quadrants the right color at those offsets. Clear every other
// pixel to black so even a one-pixel displacement fails qualification.
// The fourth draw reuses the first slot. None reach the panel.
static bool check_window(void) {
    const uint32_t colors[] = {0xffff0000, 0xff00ff00, 0xff0000ff, 0xffffffff};
    for (unsigned pass = 0; pass < 4; pass++) {
        uint32_t patch[4];
        for (unsigned i = 0; i < 4; i++)
            patch[i] = colors[(pass + i) % 4];
        upload(&overlay, 0, 2, 2, page_format, patch);
        glClearColor(0, 0, 0, 1);
        glClear(GL_COLOR_BUFFER_BIT);
        for (int i = 0; i < 4; i++) {
            int x = (i % 2 ? 3 : 1) * WIDTH / 4;
            int y = (i / 2 ? 3 : 1) * HEIGHT / 4;
            tile(overlay, (struct rect){i % 2, i / 2, 1, 1},
                 (struct rect){x, y, 1, 1});
        }
        // A swap may queue asynchronously. Pass four reuses the first
        // buffer even if the Flip callback is still waiting for the TV.
        // Hold the drawing thread until all four markers have been read.
        uint8_t grant;
        if (glGetError() != GL_NO_ERROR || !present() ||
            take(&grant, 1) != 1 || grant != 'Q')
            return false;
    }
    return true;
}
#endif

// Convert the smaller source once. A separate bilinear copy uses
// one texture sample for each large display pixel. Keep full-size
// material on the single pass. Limit RGBA storage to 960 x 540.
static bool intermediate(int w, int h) {
    static bool unavailable;
    if (unavailable)
        return false;
    if (target && converted.width == w && converted.height == h)
        return true;
    if (!target)
        glGenFramebuffers(1, &target);
    if (!target)
        return false;
    upload(&converted, 0, w, h, GL_RGBA, NULL);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
    glBindFramebuffer(GL_FRAMEBUFFER, target);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, converted.id, 0);
    bool complete = glCheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE;
    glBindFramebuffer(GL_FRAMEBUFFER, 0);
    if (!complete) {
        unavailable = true;
        glDeleteFramebuffers(1, &target);
        glDeleteTextures(1, &converted.id);
        target = 0;
        converted = (struct texture){0};
    }
    return complete;
}

static void colors(struct command c) {
    glUseProgram(video.id);
#ifdef LUMO_LOCAL_VIDEO
    // The retained command also carries the turn for paused redraws.
    const int quarters = local_movie(c) ? (c.op - LOCAL_FIRST) / 4 : 0;
    glUniform3fv(across, 1, turns[quarters][0]);
    glUniform3fv(down, 1, turns[quarters][1]);
    if (local_movie(c))
        c.op = I420_601 + (c.op - LOCAL_FIRST) % 4;
#endif
    // SDR Y'CbCr. Derive the inverse matrix from the specified luma
    // coefficients. Limited range has 219 luma steps and 224 chroma steps.
    bool hd = c.op == I420_709 || c.op == I420_FULL_709;
    bool full = c.op == I420_JPEG || c.op == I420_FULL_709;
    float kr = hd ? .2126f : .299f, kb = hd ? .0722f : .114f;
    float kg = 1 - kr - kb, y = full ? 1 : 255.f / 219;
    float scale = full ? 1 : 255.f / 224;
    float red = 2 * (1 - kr) * scale, blue = 2 * (1 - kb) * scale;
    const GLfloat column[] = {y, y, y, 0, -kb * blue / kg, blue, red, -kr * red / kg, 0};
    glUniformMatrix3fv(matrix, 1, GL_FALSE, column);
    glUniform3f(zero, full ? 0 : 16.f / 255, 128.f / 255, 128.f / 255);
}

static void player_controls(void) {
    if (!title_rows && !transport_rows)
        return;
    glActiveTexture(GL_TEXTURE0);
    glEnable(GL_BLEND);
    // WPE premultiplies RGB. The same source-over equation also keeps
    // both the picture and its black bars opaque: A + (1 - A) * 1.
    glBlendFunc(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
    if (title_rows) {
        struct rect top = {0, 0, WIDTH, title_rows};
        tile(player, top, top);
    }
    if (transport_rows)
        tile(player, (struct rect){0, title_rows, WIDTH, transport_rows},
             (struct rect){0, HEIGHT - transport_rows, WIDTH, transport_rows});
    glBlendFuncSeparate(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA, GL_ZERO, GL_ONE);
    glDisable(GL_BLEND);
}

#ifdef LUMO_CAST_WINDOW
#include "../../cast/gpu/page.h"
#endif

// Upload first so Cast can release the one shared picture slot without
// waiting for a browser page or a display exchange. The Web socket
// continues to supply the same packed planes immediately before drawing.
static void stage_movie(struct command c, const uint8_t *data) {
    const int w = c.a, h = c.b, n = w * h;
    scaled = 2 * w <= c.area.w && 2 * h <= c.area.h &&
#ifdef LUMO_LOCAL_VIDEO
             // One draw for local samples. The upload marker precedes
             // every draw, including on small or unturned samples.
             !local_movie(c) &&
#endif
             intermediate(w, h);
    upload(&planes[0], 0, w, h, GL_LUMINANCE, data);
    upload(&planes[1], 1, w / 2, h / 2, GL_LUMINANCE, data + n);
    upload(&planes[2], 2, w / 2, h / 2, GL_LUMINANCE, data + n + n / 4);
    last_movie = c;
    if (scaled) {
        colors(c);
        glBindFramebuffer(GL_FRAMEBUFFER, target);
        glViewport(0, 0, w, h);
        // The first row of the texture lives at the GL bottom.
        glUniform4f(video.region, 0, 1, 1, -1);
        glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);
        glBindFramebuffer(GL_FRAMEBUFFER, 0);
    }
}

#ifdef LUMO_LOCAL_VIDEO
// Straight alpha, like TV notices. These overlays are already in screen
// coordinates. Only the film has a turn or a letterbox.
static void local_control(struct command c, int index) {
    struct rect r = controls[index].area;
    if (!r.w || !local_movie(c))
        return;
    glActiveTexture(GL_TEXTURE0);
    glEnable(GL_BLEND);
    tile(controls[index].t, (struct rect){0, 0, r.w, r.h}, r);
    glDisable(GL_BLEND);
}
#endif

static void movie(struct command c, bool repeat) {
    if (!repeat) {
        stage_movie(c, pixels);
    } else if (!scaled) {
        for (int i = 0; i < 3; ++i) {
            glActiveTexture(GL_TEXTURE0 + i);
            glBindTexture(GL_TEXTURE_2D, planes[i].id);
        }
    }
    if (scaled) {
        glUseProgram(blit.id);
        glUniform4f(blit.region, 0, 0, 1, 1);
        glActiveTexture(GL_TEXTURE0);
        glBindTexture(GL_TEXTURE_2D, converted.id);
    } else {
        colors(c);
        glUniform4f(video.region, 0, 0, 1, 1);
    }
    glClearColor(0, 0, 0, 1);
    glClear(GL_COLOR_BUFFER_BIT);
    bounds(c.area);
    glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);
    player_controls();
#ifdef LUMO_CAST_WINDOW
    cast_blend();
#endif
#ifdef LUMO_LOCAL_VIDEO
    local_control(c, 2); // Player's controls and subtitles, below TV notices.
#endif
    if (controls[0].area.w || controls[1].area.w) {
        glActiveTexture(GL_TEXTURE0);
        glEnable(GL_BLEND);
        for (int i = 0; i < 2; ++i) {
            struct rect r = controls[i].area;
            if (r.w)
                tile(controls[i].t, (struct rect){0, 0, r.w, r.h}, r);
        }
        glDisable(GL_BLEND);
    }
#ifdef LUMO_LOCAL_VIDEO
    local_control(c, 3); // Cursor, above everything else.
#endif
}

static bool inside(struct rect r) {
    return r.x >= 0 && r.y >= 0 && r.w > 0 && r.h > 0 &&
           r.w <= WIDTH - r.x && r.h <= HEIGHT - r.y;
}

// EOF between commands is the normal end of a visit.
static int take(void *data, size_t n) {
    uint8_t *p = data;
    size_t left = n;
    while (left) {
        ssize_t amount = read(0, p, left);
        if (amount < 0 && errno == EINTR)
            continue;
        if (amount <= 0)
            return !amount && left == n ? 0 : -1;
        p += amount;
        left -= amount;
    }
    return 1;
}

// PLAYER_ROWS is little-endian like the command. Each full-width row
// has one literal span, with the same premultiplied BGRA on both sides.
static bool take_rows(int rows) {
    struct row {
        uint16_t left, count;
        uint8_t color[4];
    } table[HEIGHT / 2];
    _Static_assert(sizeof(struct row) == 8, "unexpected player row header");
    size_t headers = rows * sizeof *table, full = rows * WIDTH * 4;
    if (!rows || take(table, headers) != 1)
        return false;
    size_t literals = 0;
    for (int i = 0; i < rows; ++i) {
        const struct row *r = &table[i];
        const uint8_t *p = r->color;
        if (r->left + r->count > WIDTH || p[0] > p[3] || p[1] > p[3] || p[2] > p[3])
            return false;
        literals += r->count * 4;
    }
    if (headers + literals >= full)
        return false;

    // The gap before the unread spans equals all remaining fill bytes.
    // Move the current span first. Its destination can overlap the source
    // but the end of this row cannot reach the next unread span.
    uint8_t *src = pixels + full - literals;
    if (take(src, literals) != 1)
        return false;
    for (int i = 0; i < rows; ++i) {
        const struct row *r = &table[i];
        uint8_t *dst = pixels + i * WIDTH * 4;
        memmove(dst + r->left * 4, src, r->count * 4);
        src += r->count * 4;
        for (int x = 0; x < r->left; ++x)
            memcpy(dst + x * 4, r->color, 4);
        for (int x = r->left + r->count; x < WIDTH; ++x)
            memcpy(dst + x * 4, r->color, 4);
    }
    return true;
}

static bool dispatch(struct command c) {
    struct rect r = c.area;
    bool empty = !r.x && !r.y && !r.w && !r.h;
#ifdef LUMO_LOCAL_VIDEO
    if (local_movie(c)) {
        // The largest picture of the TV's decoder, as in Base.
        if (motion.op || !inside(r) || c.a <= 0 || c.b <= 0 || c.a > WIDTH || c.b > 1088 ||
            ((c.a | c.b) & 1) ||
            take(pixels, c.a * c.b * 3 / 2) != 1)
            return false;
        stage_movie(c, pixels);
        // Mark upload completion without waiting for GPU execution.
        // The flip socket separately marks the finished draw.
        if (glGetError() != GL_NO_ERROR || write(0, "U", 1) != 1)
            return false;
        movie(c, true);
        return glGetError() == GL_NO_ERROR && present();
    }
#endif
    switch (c.op) {
    case UPLOAD:
    case SCROLL:
    case FADE:
        last_movie.op = 0;
        title_rows = transport_rows = 0;
        if (motion.op || !inside(r) ||
            (!loaded && (c.op != UPLOAD || r.w != WIDTH || r.h != HEIGHT)))
            return false;
        if (c.op == SCROLL) {
            if (((c.a == 0) == (c.b == 0)) ||
                c.a < -r.w || c.a > r.w || c.b < -r.h || c.b > r.h)
                return false;
        } else if (c.a || c.b) {
            return false;
        }
        if (take(pixels, r.w * r.h * 4) != 1)
            return false;
        if (c.op == UPLOAD) {
            update(r);
        } else {
            upload(&overlay, 0, r.w, r.h, page_format, pixels);
            motion = c;
        }
        break;
    case DRAW:
        if (!loaded || c.a < 0 || c.a > ONE)
            return false;
        draw(c.a);
        return glGetError() == GL_NO_ERROR && present();
    case FINISH:
        if (!motion.op)
            return false;
        // The next update uses the complete endpoint even if a new key
        // cancelled the draws. A full-page overlay already holds it.
        if (full_motion()) {
            struct texture old = background;
            background = overlay;
            overlay = old;
        } else {
            // Keep the rest of the page and commit only the staged patch.
            update(motion.area);
        }
        motion.op = 0;
        break;
    case I420_601:
    case I420_709:
    case I420_JPEG:
    case I420_FULL_709:
        if (motion.op || !inside(r) || c.a <= 0 || c.b <= 0 || c.a > WIDTH || c.b > HEIGHT ||
            ((c.a | c.b) & 1) || take(pixels, c.a * c.b * 3 / 2) != 1)
            return false;
        movie(c, false);
        return glGetError() == GL_NO_ERROR && present();
    case PLAYER_CONTROLS:
    case PLAYER_ROWS: {
        if (motion.op || !empty || c.a < 0 || c.b < 0 || c.a > HEIGHT / 2 - c.b)
            return false;
        int rows = c.a + c.b;
        if (c.op == PLAYER_ROWS) {
            if (!take_rows(rows))
                return false;
        } else if (take(pixels, WIDTH * rows * 4) != 1) {
            return false;
        }
        if (rows)
            upload(&player, 0, WIDTH, rows, page_format, pixels);
        title_rows = c.a;
        transport_rows = c.b;
        break;
    }
#ifdef LUMO_CAST_WINDOW
    case CAST_601:
    case CAST_709:
    case CAST_JPEG:
    case CAST_FULL_709: {
        // A movie from a phone can have the long side up. Both ways it fits into the slot.
        if (motion.op || !cast_pixels || !inside(r) || c.a <= 0 || c.b <= 0 ||
            c.a > WIDTH || c.b > WIDTH || (c.a > HEIGHT && c.b > HEIGHT) || ((c.a | c.b) & 1))
            return false;
        c.op = I420_601 + (c.op - CAST_601);
        struct timespec start = {0};
        int got = clock_gettime(CLOCK_MONOTONIC, &start);
        stage_movie(c, cast_pixels);
        if (!cast_elapsed(start, got))
            return false;
        break;
    }
    case CAST_PAGE:
    case CAST_PAGE_PAIR:
        if (motion.op || c.a || c.b || !cast_stage(r, c.op == CAST_PAGE_PAIR))
            return false;
        break;
#endif
    case CONTROL:
        if (motion.op || c.a < 0 || c.a >= CONTROL_COUNT || c.b || (!empty && !inside(r)))
            return false;
        if ((c.a == 2 && r.h > HEIGHT / 2) || (c.a == 3 && (r.w > 64 || r.h > 64)))
            return false;
        controls[c.a].area = r;
        if (!empty) {
            if (take(pixels, r.w * r.h * 4) != 1)
                return false;
            upload(&controls[c.a].t, 0, r.w, r.h, page_format, pixels);
        }
        break;
    case REPEAT_VIDEO:
        if (motion.op || !last_movie.op || c.a || c.b || !empty)
            return false;
        movie(last_movie, true);
        return glGetError() == GL_NO_ERROR && present();
    case MENU_UPLOAD:
        if (motion.op || c.a || c.b || r.x || r.y || !inside(r) ||
            take(pixels, r.w * r.h * 4) != 1)
            return false;
        upload(&menu, 0, r.w, r.h, page_format, pixels);
        break;
    case MENU_MOVE:
        // Compare before adding offsets. A slide may leave just one
        // pixel on screen. Preserve straight alpha for the HDMI mixer.
        if (motion.op || !empty || !menu.id || c.a <= -menu.width ||
            c.b <= -menu.height || c.a >= WIDTH || c.b >= HEIGHT)
            return false;
        glActiveTexture(GL_TEXTURE0);
        glClearColor(0, 0, 0, 0);
        glClear(GL_COLOR_BUFFER_BIT);
        tile(menu, (struct rect){0, 0, menu.width, menu.height},
             (struct rect){c.a, c.b, menu.width, menu.height});
        return glGetError() == GL_NO_ERROR && present();
    default:
        return false;
    }
    return glGetError() == GL_NO_ERROR;
}

bool compose(void) {
    // DirectFB can report a flip on a different thread. Production has
    // one bidirectional socket for commands and one for flips, so the
    // two completions cannot be mistaken for one another in either order.
#ifdef LUMO_OFFSCREEN
    const int status = 1;
#else
    const int status = 0;
#endif
    if (!programs())
        return false;
#ifndef LUMO_OFFSCREEN
    if (!check_window())
        return false;
#endif
    if (write(status, "R", 1) != 1)
        return false;
#ifdef LUMO_CAST_WINDOW
    if (!cast_open_frame(0) || write(status, "K", 1) != 1 ||
        !cast_open_patch(0) || write(status, "K", 1) != 1) {
        cast_close_frame();
        return false;
    }
#endif
    bool done = false;
    for (;;) {
        struct command c;
        int got = take(&c, sizeof c);
        if (!got) {
            done = true;
            break;
        }
        if (got < 0 || memcmp(c.magic, "LGP1", 4) || !dispatch(c) || write(status, "K", 1) != 1)
            break;
    }
#ifdef LUMO_CAST_WINDOW
    cast_close_frame();
#endif
    return done;
}
