// SPDX-License-Identifier: GPL-2.0-or-later
// The words of films.h on their way through a new start with an empty environment, as from the
// launcher into a sandbox.
#include "films.h"
#include <assert.h>
#include <stdio.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc > 1) {
        assert(!strcmp(films_also, "LUMO_MOVIE_ALSO="));
        assert(films_hear(argv[1]));
        assert(!strcmp(films_also, "LUMO_MOVIE_ALSO=vp8 dolby-vision"));
        puts("The words for films arrive in the sandbox.");
        return 0;
    }
    char most[MOST_WORDS + 2];
    memset(most, 'a', sizeof most);
    most[MOST_WORDS + 1] = 0;
    const char *others[] = {NULL, most, "VP8", "vp8,vp9", "vp8\nLUMO_MOVIE=/tmp"};
    for (size_t i = 0; i < sizeof others / sizeof *others; ++i)
        assert(!films_learn(others[i]) && !strcmp(films_also, "LUMO_MOVIE_ALSO="));
    const char *arguments[] = {"", "films", "regions", "LUMO_MOVIE_ALSO", "LUMO_MOVIE_ALSO=VP8"};
    for (size_t i = 0; i < sizeof arguments / sizeof *arguments; ++i)
        assert(!films_hear(arguments[i]));
    // A base without words still has films.
    assert(films_hear("LUMO_MOVIE_ALSO=") && !strcmp(films_also, "LUMO_MOVIE_ALSO="));
    most[MOST_WORDS] = 0;
    assert(films_learn(most) && strlen(films_also) + 1 == sizeof films_also);

    assert(films_learn("vp8 dolby-vision"));
    char *args[] = {argv[0], films_also, NULL}, *env[] = {NULL};
    execve("/proc/self/exe", args, env);
    return 1;
}
