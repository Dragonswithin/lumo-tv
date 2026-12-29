// SPDX-License-Identifier: GPL-2.0-or-later
// The view can have one asynchronous focus or navigation check in
// progress. Preserve the TV's key order and leave space for OK and Back.
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

// Down, eleven Rights and four reserved actions, matching Base's
// bounded input channel. Keep outstanding work finite on a stuck page.
enum { REMOTE_MOVES = 12, REMOTE_ACTIONS = 4 };

struct remote {
    uint32_t serial, active;
    unsigned count;
    char waiting[REMOTE_MOVES + REMOTE_ACTIONS];
};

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
// precede the six geometry fields. A zero active number means disarmed.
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
