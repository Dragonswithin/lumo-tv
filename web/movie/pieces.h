// SPDX-License-Identifier: GPL-2.0-or-later
// The element that corrects the pieces of a film before WebKit reads them, see pieces.c.
#pragma once
#include <gst/gst.h>

// Give the plugin the element `lumopieces`.
gboolean pieces_register(GstPlugin *plugin);
