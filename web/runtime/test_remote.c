// SPDX-License-Identifier: GPL-2.0-or-later
// Simulate the TV input pipe while a WebKit focus check is outstanding.
#include <assert.h>
#include <stdio.h>
#include "remote.h"

static void submit(struct remote *r, const char *input) {
    while (*input)
        assert(enqueue(r, *input++));
}

static void expect(struct remote *r, const char *keys) {
    while (*keys)
        assert(dequeue(r) == *keys++);
    assert(!r->count && !dequeue(r));
}

static void page_change(void) {
    struct remote r = {0};
    submit(&r, "OR");
    assert(dequeue(&r) == 'O');
    uint32_t old = r.active;
    r.pending = KEY_FOCUS;
    new_document(&r, false);
    assert(!r.active && !r.count && r.pending == KEY_READY);
    submit(&r, "O");
    assert(dequeue(&r) == 'O' && r.active != old);
    r.pending = KEY_FOCUS;
    assert(!finish_key(&r, KEY_FOCUS, old));
    assert(!finish_key(&r, KEY_MOTION, r.active));
    assert(r.pending == KEY_FOCUS && r.active == 2);
    assert(keyboard_kind(&r, "2,1", 3) == 1);
    assert(keyboard_kind(&r, "2,2", 3) == 2);
    const char *bad[] = {"1,2", "2", "2,", "2,0", "2,3", "2,11", "2,1,2", "02,1"};
    for (size_t i = 0; i < sizeof bad / sizeof *bad; i++)
        assert(!keyboard_kind(&r, bad[i], strlen(bad[i])));
    // A keyboard is already visible. A reply can arrive in pieces
    // across multiple loads. Drain that one line before editing again.
    new_document(&r, true);
    new_document(&r, false);
    assert(r.discard_text && !take_answer(&r));
    assert(!r.discard_text && take_answer(&r));
    submit(&r, "D");
    assert(dequeue(&r) == 'D');
    r.pending = KEY_MOTION;
    old = r.active;
    new_document(&r, false);
    submit(&r, "U");
    assert(dequeue(&r) == 'U');
    r.pending = KEY_MOTION;
    assert(!finish_key(&r, KEY_MOTION, old));
    assert(!keyboard_kind(&r, "4,1", 3));
    assert(finish_key(&r, KEY_MOTION, r.active));
    assert(!finish_key(&r, KEY_MOTION, r.active));
    assert(r.pending == KEY_READY);
}

int main(void) {
    page_change();
    struct remote r = {0};
    assert(!enqueue(&r, 0) && !enqueue(&r, 'T') && !enqueue(&r, 'C'));
    submit(&r, "OB");
    assert(dequeue(&r) == 'O' && r.count == 1);
    assert(prefix(r.active, "1,0", 3) == 2);
    expect(&r, "B");
    assert(!prefix(r.active, "1,0", 3));
    submit(&r, "OR");
    expect(&r, "OR");
    assert(r.active == 4 && prefix(r.active, "4,", 2) == 2);
    const char *bad[] = {"", ",", "4", " 4,", "04,", "-4,", "4\n,", "4294967300,", "5,"};
    for (size_t i = 0; i < sizeof bad / sizeof *bad; i++)
        assert(!prefix(r.active, bad[i], strlen(bad[i])));
    assert(!prefix(r.active, "4,\0", 1));
    assert(!prefix(0, "0,", 2));
    r.serial = UINT32_MAX - 1;
    submit(&r, "LR");
    assert(dequeue(&r) == 'L' && prefix(r.active, "4294967295,", 11) == 11);
    assert(dequeue(&r) == 'R' && r.active == 1);
    // The viewer can be waiting for a focus reply during a shelf traversal.
    const char *last_movie = "DRRRRRRRRRRRO";
    submit(&r, last_movie);
    expect(&r, last_movie);
    submit(&r, "DDDDDDDDDDDDUDOBUDOB");
    assert(!enqueue(&r, 'O'));
    expect(&r, "DDDDDDDDDDDDOBOB");
    puts("Web remote ordering and navigation IDs passed.");
}
