// SPDX-License-Identifier: GPL-2.0-or-later
// The TV's own graphics driver inside a page's process. driver.c maps the file, front.c hands its
// functions to WebKit under the names of libEGL and libGLESv2.
#pragma once
#include <stddef.h>

// Map and start the driver once. Returns NULL, or what went wrong as a constant text.
const char *driver_open(const char *file);
// The address of a function that the driver exports, or NULL.
void *driver_find(const char *name);
// The pieces of the chip's memory that the driver has mapped for reading right now. Returns how many
// there are and writes at most `most` of them.
struct piece {
    void *start;
    size_t bytes;
};
unsigned driver_memory(struct piece *out, unsigned most);
