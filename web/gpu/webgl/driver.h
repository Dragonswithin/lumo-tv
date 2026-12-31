// SPDX-License-Identifier: GPL-2.0-or-later
// The TV's own graphics driver inside a page's process. driver.c maps the file, front.c hands its
// functions to WebKit under the names of libEGL and libGLESv2.
#pragma once

// Map and start the driver once. Returns NULL, or what went wrong as a constant text.
const char *driver_open(const char *file);
// The address of a function that the driver exports, or NULL.
void *driver_find(const char *name);
