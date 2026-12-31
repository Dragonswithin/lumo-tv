// SPDX-License-Identifier: GPL-2.0-or-later
// How the page's process of one visit gets to the graphics chip, for a page that is drawn with WebGL.
// The list of the streaming apps asks for it with one word (line/src/streaming.rs), which arrives in
// the argument that service.h reads. For every other page nothing here happens.
//
// The TV's own node /dev/mali is for root and its group, and stays as it is. The launcher makes a
// second one on a small file system of its own. Only the user of the page's process may open it, only
// that process sees it, and it is gone with the visit.
//
// The process then finds one more folder with libraries, before all others. There our libEGL.so.1
// (web/gpu/webgl/front.c) stands in for Mesa's, under both of its names. It loads the owner's driver
// from the engine's gpu folder, the same file that the renderer of the pages uses.
#ifndef LUMO_GRAPHICS_H
#define LUMO_GRAPHICS_H
#include "ipc.h"
#include <sys/sysmacros.h>

#define CHIP "/dev/mali"
#define CHIP_PLACE "chip"
#define CHIP_FILES "/webgl"
#define CHIP_PARTS MULTI "/webgl"
// The words for the page's process, instead of its label, and its two more settings.
#define CHIP_ROLE "webgl"
#define CHIP_LIBRARIES "LD_LIBRARY_PATH=" CHIP_FILES ":" CHIP_PARTS
#define CHIP_DRIVER "LUMO_GL_DRIVER=" CHIP_FILES "/libMali.so"
static int graphics;

// In the launcher's new folder, as root and before it becomes the root folder.
static int graphics_prepare(void) {
    struct stat chip;
    if (stat(CHIP, &chip) || !S_ISCHR(chip.st_mode))
        return 0;
    CHECK(mkdir(CHIP_PLACE, 0755));
    // Every other file system of the launcher refuses device nodes.
    CHECK(mount("tmpfs", CHIP_PLACE, "tmpfs", MS_NOSUID | MS_NOEXEC, "size=64k,mode=0755"));
    CHECK(mknod(CHIP_PLACE "/mali", S_IFCHR | 0600, chip.st_rdev));
    CHECK(chown(CHIP_PLACE "/mali", UI_UID + WEB, UI_UID + WEB));
    return 1;
}

// Bubblewrap's arguments for the page's process. The C library knows a library that it has loaded by
// its file, so the link keeps the second name from loading everything again.
static const char *const graphics_binds[] = {
    "--dev-bind", "/" CHIP_PLACE "/mali", CHIP,
    "--perms", "0755", "--dir", CHIP_FILES,
    "--ro-bind", ROOT CHIP_PARTS "/libEGL.so.1", CHIP_FILES "/libEGL.so.1",
    "--symlink", "libEGL.so.1", CHIP_FILES "/libGLESv2.so.2",
    "--ro-bind", "/data/gpu/liblumo_window.so", CHIP_FILES "/liblumo_window.so",
    "--ro-bind", "/data/gpu/libMali.so", CHIP_FILES "/libMali.so",
};
enum { GRAPHICS_BINDS = sizeof graphics_binds / sizeof *graphics_binds };
#endif
