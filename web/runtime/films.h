// SPDX-License-Identifier: GPL-2.0-or-later
// What the base's player learned after its first films, in words such as "vp8", for WebKit and our
// sinks. The launcher hears them from the base and then starts itself again in every sandbox, where
// nothing but its arguments arrives. So the words travel as the last argument (before the time zone of
// zone.h). It also says that this visit has films at all. It has the form in which the page's process
// finds it.
#ifndef LUMO_FILMS_H
#define LUMO_FILMS_H
#include <string.h>

#define FILMS_ALSO "LUMO_MOVIE_ALSO="
enum { MOST_WORDS = 80 };
static char films_also[sizeof FILMS_ALSO + MOST_WORDS] = FILMS_ALSO;

// Without words, or with anything but simple ones, the first films still play.
static int films_learn(const char *words) {
    if (!words || strlen(words) > MOST_WORDS ||
        strspn(words, "abcdefghijklmnopqrstuvwxyz0123456789- ") != strlen(words))
        return 0;
    strcpy(films_also + sizeof FILMS_ALSO - 1, words);
    return 1;
}

static int films_hear(const char *argument) {
    size_t name = sizeof FILMS_ALSO - 1;
    return !strncmp(argument, FILMS_ALSO, name) && films_learn(argument + name);
}
#endif
