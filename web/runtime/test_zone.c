// SPDX-License-Identifier: GPL-2.0-or-later
// What zone.h takes as a time zone, from the base and as the argument of a sandbox.
#include "zone.h"
#include <assert.h>
#include <stdio.h>

int main(void) {
    char most[ZONE_MOST + 2];
    memset(most, 'a', sizeof most);
    most[1] = '/';
    most[ZONE_MOST + 1] = 0;
    // Among them the words of POSIX, which other programs of the TV get in TZ.
    const char *others[] = {NULL, "", "UTC", "PST8PDT,M3.2.0,M11.1.0", "Europe/Pa ris", "a/b\nc", most};
    for (size_t i = 0; i < sizeof others / sizeof *others; ++i)
        assert(!zone_learn(others[i]) && !zone_is_known() && !strcmp(zone, "TZ=UTC"));
    const char *arguments[] = {"", "TZ=", "TZ=UTC", "America/Denver", "LUMO_MOVIE_ALSO=vp8", "u"};
    for (size_t i = 0; i < sizeof arguments / sizeof *arguments; ++i)
        assert(!zone_hear(arguments[i]) && !zone_is_known());
    most[ZONE_MOST] = 0;
    assert(zone_learn(most) && strlen(zone) + 1 == sizeof zone);
    assert(zone_learn("Etc/GMT+8") && !strcmp(zone, "TZ=Etc/GMT+8"));
    assert(zone_hear("TZ=America/Los_Angeles") && zone_is_known());
    assert(!strcmp(zone, "TZ=America/Los_Angeles"));
    puts("A page gets the time zone by its name.");
    return 0;
}
