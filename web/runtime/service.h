// SPDX-License-Identifier: GPL-2.0-or-later
// The website that an app `opens`, for the launcher and the view. lumo-web has already checked the
// address with stricter rules (service_host in line/src/web.rs). What is left to do here is that it
// can be nothing else as an argument, and to say where the page and its frames may go.
#ifndef LUMO_SERVICE_H
#define LUMO_SERVICE_H
#include <string.h>

enum { SERVICE_MOST = 200 };
// Empty for every other app.
static char service[SERVICE_MOST + 1];
// How much of it is https://HOST/.
static size_t service_root;

static int begins(const char *text, const char *start) {
    return !strncmp(text, start, strlen(start));
}

static int service_learn(const char *address) {
    if (!address || strlen(address) > SERVICE_MOST || !begins(address, "https://"))
        return 0;
    const char *host = address + strlen("https://");
    const char *path = host + strspn(host, "abcdefghijklmnopqrstuvwxyz0123456789.-");
    if (path == host || *path != '/' ||
        path[strspn(path, "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"
                          "-._~!$&'()*+,;=:@%/")])
        return 0;
    strcpy(service, address);
    service_root = path + 1 - address;
    return 1;
}

// The page itself stays with the host that the person has seen before the installation.
static inline int service_page(const char *uri) {
    return service_root && uri && !strncmp(uri, service, service_root);
}

// Players and advertisements come in frames from other hosts, but never without https.
static inline int service_frame(const char *uri) {
    return uri && (begins(uri, "https://") || begins(uri, "blob:https://") ||
                   !strcmp(uri, "about:blank") || !strcmp(uri, "about:srcdoc"));
}
#endif
