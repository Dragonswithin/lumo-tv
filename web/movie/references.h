// SPDX-License-Identifier: GPL-2.0-or-later
// Whether the TV's decoder can play an H.264 film, see references.c.
#pragma once
#include <glib.h>

// `data` is a picture as the decoder gets it, with the settings of the film in front of it. The
// answer is true as well if it has none, or some that nobody can read.
gboolean references_fit(const guint8 *data, gsize size);
