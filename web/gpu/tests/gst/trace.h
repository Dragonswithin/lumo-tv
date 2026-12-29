// SPDX-License-Identifier: GPL-2.0-or-later
// Compare the same offline Left key in the viewer and the streaming
// process. Both clocks refer to the same guest monotonic clock. Use
// literal tags only. No page strings, credentials or media are logged.
#pragma once

#ifdef LUMO_LITEFIN_SEEK
static inline void test_mark(const char *tag, guint number) {
    g_printerr("lab stamp %s %u %" G_GINT64_FORMAT "\n", tag, number, g_get_monotonic_time());
}
#else
#define test_mark(tag, number) ((void)0)
#endif
