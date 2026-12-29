// SPDX-License-Identifier: GPL-2.0-or-later
#pragma once

#include <stdbool.h>
#include <stdint.h>

enum { WIDTH = 1920, HEIGHT = 1080, ONE = 65536 };
struct rect {
    int32_t x, y, w, h;
};

enum operation {
    UPLOAD = 1, SCROLL, FADE, DRAW, FINISH, I420_601, I420_709, I420_JPEG, I420_FULL_709,
    CONTROL, REPEAT_VIDEO, PLAYER_CONTROLS, PLAYER_ROWS, MENU_UPLOAD, MENU_MOVE
};

// LGP1, little endian. The sole peer is the TV's presenter. No pointers,
// shader text, filenames, screen coordinates outside the canvas or handles.
// UPLOAD, SCROLL and FADE carry opaque BGRA from the retained page.
// CONTROL uses straight alpha. PLAYER_CONTROLS and PLAYER_ROWS use
// premultiplied alpha. Keep all three conventions distinct.
// MENU_UPLOAD holds a complete straight-alpha panel at the origin.
// MENU_MOVE positions that panel alone over a transparent TV layer.
struct command {
    uint8_t magic[4];
    uint32_t op;
    struct rect area;
    int32_t a, b;
};
_Static_assert(sizeof(struct command) == 32, "unexpected graphics header");

bool open_surface(void);
bool present(void);
bool compose(void);
void close_surface(void);
