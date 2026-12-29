// SPDX-License-Identifier: GPL-2.0-or-later
// Only this small process knows about Mali. WebKit and its network
// processes never open a driver, own a layer or submit GL commands.
#include "compositor.h"
#include <EGL/egl.h>
#include <GLES2/gl2.h>
#include <stdlib.h>
#include <unistd.h>

static EGLDisplay display;
static EGLContext context;
static EGLSurface surface;

#ifdef LUMO_OFFSCREEN
// The hardware measurement executable can only use a private pbuffer.
#define SURFACE EGL_PBUFFER_BIT
#else
#define SURFACE EGL_WINDOW_BIT
// ARM's DirectFB platform asks the adapter for a window of this size.
static struct {
    uint32_t kind;
    uint16_t width, height;
    void *window, *surface;
} window = {3, WIDTH, HEIGHT, NULL, NULL};
#endif

bool open_surface(void) {
    const EGLint requirements[] = {
        EGL_SURFACE_TYPE, SURFACE, EGL_RENDERABLE_TYPE, EGL_OPENGL_ES2_BIT,
        EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, 8, EGL_NONE
    };
    EGLConfig config;
    EGLint count = 0;
    display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
    if (display == EGL_NO_DISPLAY || !eglInitialize(display, NULL, NULL) ||
        !eglBindAPI(EGL_OPENGL_ES_API) ||
        !eglChooseConfig(display, requirements, &config, 1, &count) || !count)
        return false;
#ifdef LUMO_OFFSCREEN
    const EGLint size[] = {EGL_WIDTH, WIDTH, EGL_HEIGHT, HEIGHT, EGL_NONE};
    surface = eglCreatePbufferSurface(display, config, size);
#else
    surface = eglCreateWindowSurface(display, config, (EGLNativeWindowType)&window, NULL);
#endif
    const EGLint version[] = {EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE};
    context = eglCreateContext(display, config, EGL_NO_CONTEXT, version);
    EGLint w = 0, h = 0;
    GLint max = 0;
    if (surface == EGL_NO_SURFACE || context == EGL_NO_CONTEXT ||
        !eglMakeCurrent(display, surface, surface, context) ||
        !eglQuerySurface(display, surface, EGL_WIDTH, &w) ||
        !eglQuerySurface(display, surface, EGL_HEIGHT, &h) || w != WIDTH || h != HEIGHT)
        return false;
    glGetIntegerv(GL_MAX_TEXTURE_SIZE, &max);
    return max >= WIDTH && glGetError() == GL_NO_ERROR;
}

bool present(void) {
#ifdef LUMO_OFFSCREEN
    // In the measurement build only, wait for the actual draw. Test
    // observations are defined in a separate file never installed on the TV.
    extern bool check_frame(void);
    glFinish();
    return glGetError() == GL_NO_ERROR && check_frame();
#else
    // The window driver can defer completion until swap. Waiting here
    // deadlocks its first frame. Flush now and let the DirectFB Flip
    // callback signal completion on its own socket. The controller has
    // to receive that signal as well as the reply to the draw command.
    glFlush();
    if (glGetError() != GL_NO_ERROR)
        return false;
    return eglSwapBuffers(display, surface) == EGL_TRUE;
#endif
}

void close_surface(void) {
    if (display != EGL_NO_DISPLAY) {
        eglMakeCurrent(display, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
        if (surface != EGL_NO_SURFACE)
            eglDestroySurface(display, surface);
        if (context != EGL_NO_CONTEXT)
            eglDestroyContext(display, context);
        eglTerminate(display);
    }
}

// The TV's locked loader predates the cross toolchain's C startup objects.
// Only the system loader, driver and libraries initialize before this entry.
__attribute__((noreturn)) void lumo_graphics(void) {
    if (geteuid() == 0 || !open_surface())
        _exit(21);
    bool ok = compose();
    close_surface();
    _exit(ok ? 0 : 22);
}
