// SPDX-License-Identifier: GPL-2.0-or-later
// The website that an app `opens`, for the launcher and the view. lumo-web has already checked the
// address with stricter rules (service_host in line/src/web.rs). What is left to do here is that it
// can be nothing else as an argument, and to say where the page and its frames may go.
//
// The page of a streaming service for this TV is one too, with three things more: how wide the page
// takes the screen to be, whether it is drawn with WebGL, and what the browser adds to its name. All
// come in one argument, for which tv_learn has to be asked first. See web/src/service.rs. The launcher
// adds to it if somebody wants to read what the page says, see line/src/look.rs.
#ifndef LUMO_SERVICE_H
#define LUMO_SERVICE_H
#include <string.h>

enum { SERVICE_MOST = 200 };
#define SERVICE_SIGNS                                                                              \
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~!$&'()*+,;=:@%/"
// Empty for every other app.
static char service[SERVICE_MOST + 1];
// How much of it is https://HOST/.
static size_t service_root;

#define TV_PAGE "LUMO_TV="
#define TV_WEBGL ",webgl"
#define TV_LOOK ",look"
enum { TV_MARKS_MOST = 160 };
// 0 for every other app.
static int tv_width;
static int tv_webgl;
static int tv_look;
static char tv_marks[TV_MARKS_MOST + 1];

static int begins(const char *text, const char *start) {
    return !strncmp(text, start, strlen(start));
}

// LUMO_TV=1280 or LUMO_TV=1920, then maybe ",webgl", then the marks, which may be missing, and then
// maybe ",look". No mark has a comma.
static int tv_learn(const char *argument) {
    if (!argument || !begins(argument, TV_PAGE))
        return 0;
    const char *width = argument + sizeof TV_PAGE - 1;
    if (!begins(width, "1280") && !begins(width, "1920"))
        return 0;
    const char *marks = width + 4;
    int webgl = begins(marks, TV_WEBGL);
    if (webgl)
        marks += strlen(TV_WEBGL);
    size_t length = strspn(marks, "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"
                                  " ()/._-");
    int look = !strcmp(marks + length, TV_LOOK);
    if ((length && *marks != ' ') || length > TV_MARKS_MOST || (marks[length] && !look))
        return 0;
    tv_width = begins(width, "1280") ? 1280 : 1920;
    tv_webgl = webgl;
    tv_look = look;
    memcpy(tv_marks, marks, length);
    tv_marks[length] = 0;
    return 1;
}

static int service_learn(const char *address) {
    if (!address || strlen(address) > SERVICE_MOST || !begins(address, "https://"))
        return 0;
    const char *host = address + strlen("https://");
    const char *path = host + strspn(host, "abcdefghijklmnopqrstuvwxyz0123456789.-");
    if (path == host || *path != '/' ||
        path[strspn(path, tv_width ? SERVICE_SIGNS "?#" : SERVICE_SIGNS)])
        return 0;
    strcpy(service, address);
    service_root = path + 1 - address;
    return 1;
}

// The page itself stays with the host that the person has seen before the installation. A streaming
// service has its parts in many places, and the list of Lumo's own names no more than the first.
static inline int service_page(const char *uri) {
    if (tv_width)
        return uri && begins(uri, "https://");
    return service_root && uri && !strncmp(uri, service, service_root);
}

// Players and advertisements come in frames from other hosts, but never without https.
static inline int service_frame(const char *uri) {
    return uri && (begins(uri, "https://") || begins(uri, "blob:https://") ||
                   !strcmp(uri, "about:blank") || !strcmp(uri, "about:srcdoc"));
}
#endif
