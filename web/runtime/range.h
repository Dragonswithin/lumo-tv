// SPDX-License-Identifier: GPL-2.0-or-later
// The one part of a file that a Range header asks for. A player reads a film in parts, and a
// seek in the page starts another one.
#ifndef LUMO_RANGE_H
#define LUMO_RANGE_H
#include <stddef.h>
#include <stdint.h>

static int range_number(const char **p, size_t *number) {
    size_t n = 0;
    const char *s = *p;
    while (*s >= '0' && *s <= '9') {
        size_t digit = *s++ - '0';
        if (n > (SIZE_MAX - digit) / 10)
            return 0;
        n = 10 * n + digit;
    }
    if (s == *p)
        return 0;
    *p = s;
    *number = n;
    return 1;
}

// Only a missing header selects the complete 200 response. Reject lists,
// whitespace and overflow before clipping any endpoint to the asset.
static int range_part(const char *range, size_t length, size_t *first, size_t *count) {
    *first = *count = 0;
    if (!range) {
        *count = length;
        return 200;
    }
    for (const char *unit = "bytes"; *unit; ++unit, ++range)
        if (*range != *unit && *range != *unit - 'a' + 'A')
            return 416;
    if (*range != '=' || !length)
        return 416;
    ++range;
    size_t start = 0, stop = length, value;
    if (*range == '-') {
        ++range;
        if (!range_number(&range, &value) || !value || *range)
            return 416;
        if (value < length)
            start = length - value;
    } else {
        if (!range_number(&range, &start) || start >= length || *range != '-')
            return 416;
        ++range;
        if (*range) {
            if (!range_number(&range, &value) || value < start || *range)
                return 416;
            // Convert the inclusive endpoint only when adding one fits.
            if (value < length)
                stop = value + 1;
        }
    }
    *first = start;
    *count = stop - start;
    return 206;
}
#endif
