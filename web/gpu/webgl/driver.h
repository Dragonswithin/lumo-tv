// SPDX-License-Identifier: GPL-2.0-or-later
// The TV's own graphics driver inside a page's process. driver.c maps the file, front.c hands its
// functions to WebKit under the names of libEGL and libGLESv2. picture.c brings finished pictures to
// the page.
#pragma once
#include <stdbool.h>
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
// Show these pieces to `look`, the newest first, until it answers true. None goes away meanwhile, and
// `look` must not call the driver. Returns whether one was right.
bool driver_search(bool (*look)(const struct piece *, void *), void *argument);

int lumo_take_picture(unsigned texture, int w, int h, int straight, void *out, size_t out_stride);
