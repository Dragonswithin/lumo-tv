// SPDX-License-Identifier: GPL-2.0-or-later
// What the page of a streaming service finds in the view that no other website does. The service
// made this page for this TV: it lays itself out for one size, goes by the words that the TV's first
// browser added to its name, moves its own focus, waits for one key as Back, closes the app by
// itself, and has black where it draws nothing. It may also keep something until the next visit. service.h has the size and the words.
// Included by view.c alone.
#ifndef LUMO_TV_H
#define LUMO_TV_H

// WebKit closes no window that has a history, so window.close() goes to this address, which nothing
// ever loads. A message handler would do as well, but some pages take a browser that has one for a
// phone.
#define GOODBYE "lumo-goodbye:"
static gboolean closed;

static gboolean says_goodbye(const char *uri) {
    if (!tv_width || !uri || !begins(uri, GOODBYE))
        return FALSE;
    closed = TRUE;
    return TRUE;
}

// Where the network process has the folder of this app, see launch.c. The view has an empty folder of
// its own there, because WebKit makes the folders in here and the network process fills them.
#define KEPT "/tmp/kept"
static WebKitNetworkSession *keeping(void) {
    // Pictures and scripts are fetched anew, so the second folder only has what WebKit needs meanwhile.
    WebKitNetworkSession *session = webkit_network_session_new(KEPT "/data", "/tmp/cache/web");
    webkit_cookie_manager_set_persistent_storage(webkit_network_session_get_cookie_manager(session),
                                                 KEPT "/cookies",
                                                 WEBKIT_COOKIE_PERSISTENT_STORAGE_SQLITE);
    return session;
}

// Call this after everything else has been said about the browser's name.
static void be_a_tv(WebKitWebView *web, WebKitSettings *settings, WebKitUserContentManager *manager) {
    char *name = g_strconcat(webkit_settings_get_user_agent(settings), tv_marks, NULL);
    webkit_settings_set_user_agent(settings, name);
    g_free(name);
    WebKitUserScript *script = webkit_user_script_new(
        "window.close=()=>{location.href='" GOODBYE "'}", WEBKIT_USER_CONTENT_INJECT_TOP_FRAME,
        WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START, NULL, NULL);
    webkit_user_content_manager_add_script(manager, script);
    webkit_user_script_unref(script);
    // A page has white where it draws nothing, and these write in white. It would show beside an old
    // film, and behind the text of a page that expects its preview there.
    WebKitColor black = {0, 0, 0, 1};
    webkit_web_view_set_background_color(web, &black);
}

// The page lays itself out for its own size, and WebKit draws it with every pixel of the TV. Returns
// how far a change can reach beyond what WebKit reports: an edge can lie between two pixels then.
static int size_page(WPEToplevel *screen) {
    if (!tv_width || tv_width == WIDTH) {
        wpe_toplevel_resize(screen, WIDTH, HEIGHT);
        return 0;
    }
    wpe_toplevel_scale_changed(screen, (double)WIDTH / tv_width);
    wpe_toplevel_resize(screen, tv_width, tv_width * HEIGHT / WIDTH);
    return 2;
}
#endif
