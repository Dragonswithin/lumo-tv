// SPDX-License-Identifier: GPL-2.0-or-later
// Which addresses service.h takes from the launcher, and where the page and its frames may go then.
// Plain strings, no browser and no network.
#include "service.h"
#include <assert.h>
#include <stdio.h>

int main(void) {
    // Without a website nothing is one.
    assert(!service_page("https://tv.example.test/") && !service_page(NULL));

    char most[SERVICE_MOST + 2];
    memset(most, 'a', sizeof most);
    memcpy(most, "https://tv.example.test/", 24);
    most[SERVICE_MOST + 1] = 0;
    const char *others[] = {NULL, "", most, "--login", "regions", "http://tv.example.test/",
                            "https://", "https:///live", "https://tv.example.test",
                            "https://TV.example.test/", "https://tv.example.test:8443/",
                            "https://me@tv.example.test/", "https://tv.example.test/a b",
                            "https://tv.example.test/#a", "https://tv.example.test/\n"};
    for (size_t i = 0; i < sizeof others / sizeof *others; ++i)
        assert(!service_learn(others[i]) && !*service);
    most[SERVICE_MOST] = 0;
    assert(service_learn(most) && !strcmp(service, most));

    assert(service_learn("https://tv.example.test/live"));
    const char *same[] = {"https://tv.example.test/", "https://tv.example.test/live",
                          "https://tv.example.test/film?id=1#now"};
    for (size_t i = 0; i < sizeof same / sizeof *same; ++i)
        assert(service_page(same[i]) && service_frame(same[i]));
    const char *elsewhere[] = {"https://tv.example.test.other.test/", "https://other.test/",
                               "https://www.tv.example.test/", "https://tv.example.test:8443/",
                               "https://tv.example.test@other.test/"};
    for (size_t i = 0; i < sizeof elsewhere / sizeof *elsewhere; ++i)
        assert(!service_page(elsewhere[i]) && service_frame(elsewhere[i]));
    const char *never[] = {NULL, "", "http://tv.example.test/", "lumo-app://app-tv/index.html",
                           "file:///etc/hosts", "data:text/html,a", "javascript:0", "blob:http://a/b",
                           "about:config"};
    for (size_t i = 0; i < sizeof never / sizeof *never; ++i)
        assert(!service_page(never[i]) && !service_frame(never[i]));
    assert(service_frame("about:blank") && service_frame("about:srcdoc") &&
           service_frame("blob:https://player.example.test/1") && !service_page("about:blank"));
    puts("A website stays with its host, and its frames with https.");
    return 0;
}
