// SPDX-License-Identifier: GPL-2.0-or-later
// The view can have one asynchronous focus or navigation check in
// progress. Preserve the TV's key order and leave space for OK and Back.
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

// Down, eleven Rights and four reserved actions, matching Base's
// bounded input channel. Keep outstanding work finite on a stuck page.
enum { REMOTE_MOVES = 12, REMOTE_ACTIONS = 4 };

enum key_wait { KEY_READY, KEY_FOCUS, KEY_MOTION };

struct remote {
    uint32_t serial, active;
    enum key_wait pending;
    bool discard_text;
    unsigned count;
    char waiting[REMOTE_MOVES + REMOTE_ACTIONS];
};

// The TV sends one text or cancel response per keyboard request. A
// second load must not erase the obligation to drain the first answer.
static void new_document(struct remote *r, bool editing) {
    r->active = 0;
    r->count = 0;
    r->pending = KEY_READY;
    r->discard_text |= editing;
}

// Call for a complete text line or a cancellation, never for a
// partial field. Only the next answer can belong to the old page.
static bool take_answer(struct remote *r) {
    bool accept = !r->discard_text;
    r->discard_text = false;
    return accept;
}

static bool finish_key(struct remote *r, enum key_wait wait, uint32_t id) {
    if (!id || r->active != id || r->pending != wait)
        return false;
    r->pending = KEY_READY;
    return true;
}

static bool enqueue(struct remote *r, char key) {
    if (!key || !strchr("UDLROB", key))
        return false;
    if (r->count >= REMOTE_MOVES && key != 'O' && key != 'B')
        return true;
    if (r->count == sizeof r->waiting)
        return false;
    r->waiting[r->count++] = key;
    return true;
}

static char dequeue(struct remote *r) {
    if (!r->count)
        return 0;
    char key = r->waiting[0];
    memmove(r->waiting, r->waiting + 1, --r->count);
    // A new document also invalidates pending callbacks. Keep serial
    // across loads so an old document's delayed hint cannot match.
    if (!++r->serial)
        ++r->serial;
    r->active = r->serial;
    return key;
}

// Only an exact decimal navigation number, followed by a comma, can
// precede a motion hint or keyboard kind. Zero means disarmed.
static size_t prefix(uint32_t active, const char *bytes, size_t length) {
    if (!active || !length || bytes[0] == '0')
        return 0;
    uint32_t id = 0;
    for (size_t i = 0; i < length && i <= 10; ++i) {
        if (bytes[i] == ',')
            return id == active ? i + 1 : 0;
        unsigned digit = (unsigned char)bytes[i] - '0';
        if (digit > 9 || id > (UINT32_MAX - digit) / 10)
            return 0;
        id = id * 10 + digit;
    }
    return 0;
}

// The isolated keyboard script reports the matching OK and a field
// kind, never the field contents or its name.
static unsigned keyboard_kind(const struct remote *r, const char *data, size_t n) {
    if (r->pending != KEY_FOCUS || r->discard_text)
        return 0;
    size_t k = prefix(r->active, data, n);
    if (!k || k + 1 != n || (data[k] != '1' && data[k] != '2'))
        return 0;
    return data[k] - '0';
}
