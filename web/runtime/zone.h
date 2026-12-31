// SPDX-License-Identifier: GPL-2.0-or-later
// The TV's time zone for the clocks of a page, by its name in the zone database, such as
// America/Los_Angeles. ICU in WebKit has the rules of all zones and takes no rule from here. The
// launcher hears the name from the base through lumo-web and hands it to every sandbox with pages as the
// very last argument, for the reason in films.h. Without a name the pages have UTC.
#ifndef LUMO_ZONE_H
#define LUMO_ZONE_H
#include <string.h>

#define ZONE "TZ="
enum { ZONE_MOST = 40 };
// The form in which the programs in the sandbox find it.
static char zone[sizeof ZONE + ZONE_MOST] = ZONE "UTC";

static int zone_is_known(void) { return strchr(zone, '/') != NULL; }

// Each name that the base has for a place has a part of the world before it.
static int zone_learn(const char *name) {
    if (!name || !strchr(name, '/') || strlen(name) > ZONE_MOST ||
        name[strspn(name, "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789/_+-")])
        return 0;
    strcpy(zone + sizeof ZONE - 1, name);
    return 1;
}

static int zone_hear(const char *argument) {
    return !strncmp(argument, ZONE, sizeof ZONE - 1) && zone_learn(argument + sizeof ZONE - 1);
}
#endif
