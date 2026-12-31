// SPDX-License-Identifier: GPL-2.0-or-later
// libEGL.so.1 and libGLESv2.so.2 for the page's process of a web app with WebGL. Both names lead to
// this one library. It loads the TV's own driver (driver.c) when WebKit opens it and passes each
// call on.
//
// WebKit draws the page itself with the processor and only wants a context without a window. It
// asks EGL for Mesa's platform "surfaceless" and gives up without it. The driver doesn't know that
// name but can do the same: it has one display, and contexts draw into pictures of their own. So
// this file offers the platform and answers with the driver's only display. ANGLE sees from the
// display's own extensions that a context still needs a small surface in memory, and makes one.
// WebKit does the same since web/gpu/tests/wpe-build/webkit-webgl.patch. No window, no layer and no
// screen memory is asked for here.
//
// One function is new: lumoTakePicture (picture.c) brings a finished picture to the page.
//
// Without the driver every call answers 0. WebKit then says that there is no display and ends.
// LUMO_GL_DRIVER names another file for the driver.
//
// The driver is in the TV's original system partition. Where Lumo's release lies over /system, that
// is /system/original, as for line/src/streaming.rs.
#include "driver.h"
#include "functions.h"
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define EXPORT __attribute__((visibility("default")))
#define LATER(name) (*(__typeof__(name) *)slot_##name)

// One place per function, and four instructions that jump there without touching an argument.
#define PLACE(name) __attribute__((used)) void *slot_##name;
#define JUMP(name)                                                                                 \
    __asm__(".pushsection .text\n.arm\n.balign 4\n.globl " #name "\n.type " #name ", %function\n"  \
            #name ":\n ldr ip, 1f\n0: add ip, pc, ip\n ldr pc, [ip]\n"                             \
            "1: .word slot_" #name " - (0b + 8)\n.size " #name ", . - " #name "\n.popsection");
EGL_FUNCTIONS(PLACE)
GL_FUNCTIONS(PLACE)
EGL_FUNCTIONS(JUMP)
GL_FUNCTIONS(JUMP)
static PFNEGLGETPROCADDRESSPROC find_more;
static PFNEGLQUERYSTRINGPROC query;

static uintptr_t nothing(void) { return 0; }

EXPORT const char *eglQueryString(EGLDisplay display, EGLint name) {
    if (display == EGL_NO_DISPLAY && name == EGL_EXTENSIONS)
        return "EGL_EXT_client_extensions EGL_EXT_platform_base EGL_MESA_platform_surfaceless";
    return query ? query(display, name) : NULL;
}

EXPORT EGLDisplay eglGetPlatformDisplayEXT(EGLenum platform, void *native, const EGLint *wishes) {
    (void)native;
    (void)wishes;
    return platform == EGL_PLATFORM_SURFACELESS_MESA ? LATER(eglGetDisplay)(EGL_DEFAULT_DISPLAY)
                                                     : EGL_NO_DISPLAY;
}

EXPORT __eglMustCastToProperFunctionPointerType eglGetProcAddress(const char *name) {
    if (!strcmp(name, "eglGetProcAddress"))
        return (__eglMustCastToProperFunctionPointerType)eglGetProcAddress;
    if (!strcmp(name, "eglQueryString"))
        return (__eglMustCastToProperFunctionPointerType)eglQueryString;
    if (!strcmp(name, "eglGetPlatformDisplayEXT"))
        return (__eglMustCastToProperFunctionPointerType)eglGetPlatformDisplayEXT;
    if (!strcmp(name, "lumoTakePicture"))
        return (__eglMustCastToProperFunctionPointerType)lumo_take_picture;
    void *found = driver_find(name);
    if (found)
        return (__eglMustCastToProperFunctionPointerType)found;
    return find_more ? find_more(name) : NULL;
}

// For measure.c.
EXPORT unsigned lumo_gl_memory(struct piece *out, unsigned most) {
    return driver_memory(out, most);
}

__attribute__((constructor)) static void begin(void) {
    const char *file = getenv("LUMO_GL_DRIVER");
    if (!file)
        file = access("/system/original/lib/libMali.so", R_OK) ? "/system/lib/libMali.so"
                                                               : "/system/original/lib/libMali.so";
    const char *wrong = driver_open(file);
    if (wrong)
        fprintf(stderr, "WebGL: %s\n", wrong);
    find_more = (PFNEGLGETPROCADDRESSPROC)driver_find("eglGetProcAddress");
    query = (PFNEGLQUERYSTRINGPROC)driver_find("eglQueryString");
#define FILL(name) slot_##name = driver_find(#name) ? driver_find(#name) : (void *)nothing;
    EGL_FUNCTIONS(FILL)
    GL_FUNCTIONS(FILL)
}
