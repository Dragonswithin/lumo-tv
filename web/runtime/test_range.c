// SPDX-License-Identifier: GPL-2.0-or-later
#include "range.h"
#include <assert.h>
#include <stdio.h>

static void check(const char *field, size_t length, int status, size_t offset, size_t bytes) {
    size_t first = SIZE_MAX, count = SIZE_MAX;
    assert(range_part(field, length, &first, &count) == status);
    assert(first == offset && count == bytes);
    assert(first <= length && count <= length - first);
}

int main(void) {
    check(NULL, 0, 200, 0, 0);
    check(NULL, 163987, 200, 0, 163987);
    check("bytes=0-", 0, 416, 0, 0);
    check("bytes=-1", 0, 416, 0, 0);
    check("bytes=0-0", 1, 206, 0, 1);
    check("bytes=4-4", 10, 206, 4, 1);
    check("ByTeS=002-0007", 10, 206, 2, 6);
    check("bytes=9-99", 10, 206, 9, 1);
    check("bytes=0-", 10, 206, 0, 10);
    check("bytes=163986-", 163987, 206, 163986, 1);
    check("bytes=-32", 3252160, 206, 3252128, 32);
    check("bytes=-10", 10, 206, 0, 10);
    check("bytes=-11", 10, 206, 0, 10);
    check("bytes=8388607-8388608", 8u << 20, 206, 8388607, 1);
    check("bytes=8388608-", 8u << 20, 416, 0, 0);

    const char *bad[] = {
        "", "b", "bytes", "bytes=", "items=1-3", "bytes=-", "bytes=0", "bytes=+1-3",
        "bytes=1-+2", "bytes=-0", "bytes=-00", "bytes=--2", "bytes=1--2", "bytes=3-2",
        "bytes=10-10", "bytes=11-", "bytes=1-2,3-4", "bytes=1-,", "bytes=-1x",
        " bytes=0-", "bytes =0-", "bytes= 0-", "bytes=0 -", "bytes=0- 2", "bytes=0-2 ",
        "bytes=\t0-", "bytes=0-2\r\n", "bytes=0-2x", "bytes=0x1-2",
        "bytes=18446744073709551616-", "bytes=0-18446744073709551616",
        "bytes=-18446744073709551617"
    };
    for (size_t i = 0; i < sizeof bad / sizeof *bad; ++i)
        check(bad[i], 10, 416, 0, 0);
    char field[32 + 3 * sizeof(size_t)];
    snprintf(field, sizeof field, "bytes=1-%zu", SIZE_MAX);
    check(field, 10, 206, 1, 9);
    snprintf(field, sizeof field, "bytes=-%zu", SIZE_MAX);
    check(field, 10, 206, 0, 10);
    puts("Offline movie byte ranges passed.");
}
