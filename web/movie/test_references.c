// SPDX-License-Identifier: GPL-2.0-or-later
// Says for each H.264 stream that is named whether `references_fit`, in a line of its own. test.py
// builds it with sanitizers. To find a read behind the end, it also asks for every shorter part of
// the stream's beginning in a piece of memory of just that size, and for damaged copies of it.
#include "references.h"
#include <stdio.h>
#include <string.h>

enum { BEGINNING = 300 };

static void ask(const gchar *data, gsize size, gssize broken) {
    guint8 *copy = g_malloc(size);
    memcpy(copy, data, size);
    if (broken >= 0)
        copy[broken / 8] ^= (guint8)(1 << broken % 8);
    references_fit(copy, size);
    g_free(copy);
}

int main(int count, char **names) {
    for (int i = 1; i < count; i++) {
        gchar *data = NULL;
        gsize size = 0;
        if (!g_file_get_contents(names[i], &data, &size, NULL) || size < BEGINNING)
            return 1;
        puts(references_fit((guint8 *)data, size) ? "fits" : "too many");
        for (gsize part = 1; part <= BEGINNING; part++)
            ask(data, part, -1);
        for (gssize broken = 0; broken < BEGINNING * 8; broken++)
            ask(data, BEGINNING, broken);
        g_free(data);
    }
    return 0;
}
