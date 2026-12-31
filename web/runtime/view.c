// SPDX-License-Identifier: GPL-2.0-or-later
// The view owns no TV handles. It receives directions and OK, and returns frames. They are
// opaque except where the page shows a film: the TV plays that one below the page.
// The base keeps Back, Exit, source changes, power, audio and the menus.
#define _GNU_SOURCE
#include <wpe/webkit.h>
#include <wpe/wpe-platform.h>
#include <wpe/headless/wpe-headless.h>
#include <libsoup/soup.h>
#include <xkbcommon/xkbcommon-keysyms.h>
#include <glib-unix.h>
#include <sys/prctl.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <errno.h>
#include <signal.h>
#include <sys/stat.h>
#include <fcntl.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include "range.h"
#include "service.h"
#ifdef LUMO_MEDIA_RANGE
#include "../media/range/asset.h"
#endif

#define WIDTH 1920
#define HEIGHT 1080
static char origin[64];
static char *policy_header;
static GMainLoop *loop;
static gboolean ready, presented;
#include "tv.h"
// Only for an app that opens a website: a page has begun to arrive, and the app's own page is there
// instead because the website can't be reached.
static gboolean arrived, fallen;

static gboolean in_bundle(const char *uri) { return uri && g_str_has_prefix(uri, origin); }

static gboolean on_website(void) { return *service && !fallen; }

// Only regular files under the read-only /app mount, with a cap per request.
// Canonicalize after unescaping. Missing files do not reveal host paths.
static void asset(WebKitURISchemeRequest *request, gpointer unused) {
    const char *url = webkit_uri_scheme_request_get_uri(request);
    const char *path = webkit_uri_scheme_request_get_path(request);
    const char *method = webkit_uri_scheme_request_get_http_method(request);
    char *relative = path ? g_uri_unescape_string(path, NULL) : NULL;
    char *location = NULL, *name = NULL, *type = NULL;
    GMappedFile *file = NULL;
    struct stat st;
    if (!in_bundle(url) || g_strcmp0(method, "GET") || !relative || relative[0] != '/' ||
        strstr(relative, ".."))
        goto reject;
    location = g_build_filename("/app", relative, NULL);
    name = realpath(location, NULL);
    if (!name || !g_str_has_prefix(name, "/app/") || stat(name, &st) || !S_ISREG(st.st_mode) ||
        st.st_size > 8 * 1024 * 1024)
        goto reject;
#ifdef LUMO_MEDIA_RANGE
    if (!strcmp(name, "/app/clip.mp4")) {
        if (policy_header || st.st_size <= 0 || !test_movie_request(request, name, st.st_size))
            goto reject;
        goto out;
    }
#endif
    file = g_mapped_file_new(name, FALSE, NULL);
    if (!file)
        goto reject;
    gsize length = g_mapped_file_get_length(file), first, count;
    if (g_str_has_suffix(name, ".js") || g_str_has_suffix(name, ".mjs"))
        type = g_strdup("text/javascript");
    else if (g_str_has_suffix(name, ".json"))
        type = g_strdup("application/json");
    else if (g_str_has_suffix(name, ".css"))
        type = g_strdup("text/css");
    else if (g_str_has_suffix(name, ".html"))
        type = g_strdup("text/html");
    else
        type = g_content_type_guess(name, (const guchar *)g_mapped_file_get_contents(file), length,
                                    NULL);
    // Several Range headers come as one list, which range_part refuses.
    SoupMessageHeaders *asked = webkit_uri_scheme_request_get_http_headers(request);
    int status = range_part(asked ? soup_message_headers_get_list(asked, "Range") : NULL, length,
                            &first, &count);
    GBytes *whole = g_mapped_file_get_bytes(file);
    GBytes *part = g_bytes_new_from_bytes(whole, first, count);
    GInputStream *stream = g_memory_input_stream_new_from_bytes(part);
    WebKitURISchemeResponse *response = webkit_uri_scheme_response_new(stream, count);
    SoupMessageHeaders *headers = soup_message_headers_new(SOUP_MESSAGE_HEADERS_RESPONSE);
    soup_message_headers_append(headers, "Accept-Ranges", "bytes");
    if (status != 200) {
        char place[48];
        if (count)
            g_snprintf(place, sizeof place, "bytes %zu-%zu/%zu", first, first + count - 1, length);
        else
            g_snprintf(place, sizeof place, "bytes */%zu", length);
        soup_message_headers_append(headers, "Content-Range", place);
    }
    if (policy_header) {
        // Apply the policy to workers and additional documents as well
        // as the entry page. Responses never expose an account token.
        soup_message_headers_append(headers, "Content-Security-Policy", policy_header);
        soup_message_headers_append(headers, "Referrer-Policy", "no-referrer");
    }
    webkit_uri_scheme_response_set_http_headers(response, headers);
    webkit_uri_scheme_response_set_status(response, status, NULL);
    webkit_uri_scheme_response_set_content_type(response, type);
    webkit_uri_scheme_request_finish_with_response(request, response);
    g_object_unref(response);
    g_object_unref(stream);
    g_bytes_unref(part);
    g_bytes_unref(whole);
    goto out;
reject:;
    GError *error = g_error_new_literal(G_IO_ERROR, G_IO_ERROR_NOT_FOUND, "Unavailable");
    webkit_uri_scheme_request_finish_error(request, error);
    g_error_free(error);
out:
    g_clear_pointer(&file, g_mapped_file_unref);
    free(name);
    g_free(location);
    g_free(type);
    g_free(relative);
}

static gboolean policy(WebKitWebView *view, WebKitPolicyDecision *decision,
                       WebKitPolicyDecisionType type, gpointer unused) {
    if (type == WEBKIT_POLICY_DECISION_TYPE_RESPONSE) {
        // Only an answer says whether it is for the page or for a frame. Redirects are over by then.
        WebKitResponsePolicyDecision *response = WEBKIT_RESPONSE_POLICY_DECISION(decision);
        const char *uri =
            webkit_uri_response_get_uri(webkit_response_policy_decision_get_response(response));
        gboolean strange =
            on_website() && !service_page(uri) &&
            webkit_response_policy_decision_is_main_frame_main_resource(response);
        if (!strange && webkit_response_policy_decision_is_mime_type_supported(response))
            return FALSE;
    } else if (type == WEBKIT_POLICY_DECISION_TYPE_NAVIGATION_ACTION) {
        WebKitNavigationAction *action = webkit_navigation_policy_decision_get_navigation_action(
            WEBKIT_NAVIGATION_POLICY_DECISION(decision));
        const char *uri = webkit_uri_request_get_uri(webkit_navigation_action_get_request(action));
        if (says_goodbye(uri))
            g_main_loop_quit(loop);
        if (on_website() ? service_frame(uri) : in_bundle(uri))
            return FALSE;
    }
    webkit_policy_decision_ignore(decision);
    return TRUE;
}

static gboolean refuse(WebKitWebView *view, WebKitPermissionRequest *request, gpointer unused) {
    webkit_permission_request_deny(request);
    return TRUE;
}

static gboolean no_dialog(WebKitWebView *view, WebKitScriptDialog *dialog, gpointer unused) {
    // Nobody can answer whether to leave a page, and without a yes it would keep Back for itself.
    if (webkit_script_dialog_get_dialog_type(dialog) == WEBKIT_SCRIPT_DIALOG_BEFORE_UNLOAD_CONFIRM)
        webkit_script_dialog_confirm_set_confirmed(dialog, TRUE);
    return TRUE;
}

static gboolean write_all(const void *start, gsize len) {
    const guint8 *p = start;
    while (len) {
        ssize_t n = write(STDOUT_FILENO, p, len);
        if (n < 0 && errno == EINTR)
            continue;
        if (n <= 0)
            return FALSE;
        p += n;
        len -= n;
    }
    return TRUE;
}

#include "region.h"
#include "transition.h"
#ifdef LUMO_MEDIA_TEST
#include "../gpu/tests/gst/fixture.h"
#ifdef LUMO_MEDIA_TRACKS
#include "../media/reader/view.h"
#else
#include "../gpu/tests/gst/video.h"
#endif
#endif

// From now on the page gets the keys.
static void listens(WebKitWebView *web) {
    ready = TRUE;
    // Every Back is for the page then, see history() and 'B'.
    if (tv_width && !write_all("LWB1", 4))
        g_main_loop_quit(loop);
    wpe_view_focus_in(webkit_web_view_get_wpe_view(web));
}

// Use the already drawn output. WebKit owns this buffer until release.
// Never keep its bytes into the next frame or ask for another full paint.
static void frame(WPEView *view, WPEBuffer *buffer, gpointer web) {
    gboolean known = begin_page(buffer);
    WPERectangle area = known ? damage : whole;
#ifdef LUMO_MEDIA_TEST
#ifndef LUMO_PLAYER_CONTROLS
    if (test_video_showing)
        return;
#endif
    if (test_full_page) {
        known = FALSE;
        area = whole;
        test_full_page = FALSE;
    }
#endif
    if (wpe_buffer_get_width(buffer) != WIDTH || wpe_buffer_get_height(buffer) != HEIGHT)
        return;
    if (!WPE_IS_BUFFER_SHM(buffer)) {
        g_main_loop_quit(loop);
        return;
    }
    WPEBufferSHM *shm = WPE_BUFFER_SHM(buffer);
    gsize length = 0;
    const guint8 *pixels = g_bytes_get_data(wpe_buffer_shm_get_data(shm), &length);
    if (!pixels || wpe_buffer_shm_get_format(shm) != WPE_PIXEL_FORMAT_ARGB8888 ||
        wpe_buffer_shm_get_stride(shm) != WIDTH * 4 || length != WIDTH * HEIGHT * 4) {
        g_main_loop_quit(loop);
        return;
    }
#ifdef LUMO_PLAYER_CONTROLS
    test_player_paint(pixels);
    if (test_video_showing)
        return;
#endif
    if (!presented && (!ready || !pixels[0] || pixels[0] == 255)) {
        // Preserve Hub's opening card through the blank initial clear.
        for (gsize i = 4; i < length; i += 4) {
            if (pixels[i] != pixels[0] || pixels[i + 1] != pixels[1] || pixels[i + 2] != pixels[2]) {
                presented = TRUE;
                break;
            }
        }
        if (!presented)
            return;
    }
    presented = TRUE;
    // A website can go on loading for minutes, so what a person sees there takes keys at once.
    if (!ready && arrived)
        listens(web);
    gboolean fade = FALSE;
    WPERectangle patch = page_area(pixels, area, known);
    if (!send_motion(area, patch, &fade) || !send_page(pixels, patch))
        g_main_loop_quit(loop);
    else if (fade)
        fade_until = g_get_monotonic_time() + 150 * G_TIME_SPAN_MILLISECOND;
}
static void change_document(void);
static void page(WebKitWebView *web, WebKitLoadEvent event, gpointer unused) {
    disarm_motion();
    if (event == WEBKIT_LOAD_STARTED) {
        ready = FALSE;
        change_document();
    }
    if (event == WEBKIT_LOAD_COMMITTED)
        arrived = *service != 0;
    // A load that failed ends like this too, with nothing to show as long as no page has arrived.
    if (event == WEBKIT_LOAD_FINISHED && (!*service || arrived))
        listens(web);
}

static void open_own_page(WebKitWebView *web) {
    char *uri = g_strconcat(origin, "index.html", NULL);
    webkit_web_view_load_uri(web, uri);
    g_free(uri);
}

// The website can't be reached. The app's own page says so. A page for this TV has none, and Hub says
// that the app closed.
static void fall_back(WebKitWebView *web) {
    if (tv_width) {
        g_main_loop_quit(loop);
        return;
    }
    fallen = TRUE;
    arrived = FALSE;
    if (!write_all("LWB0", 4))
        g_main_loop_quit(loop);
    open_own_page(web);
}

static gboolean is_late(gpointer web) {
    if (!presented && !arrived && !fallen)
        fall_back(web);
    return G_SOURCE_REMOVE;
}

// The base takes one Back for each LWB1 and closes the app with the next, so say it after every change.
static void history(WebKitBackForwardList *list, WebKitBackForwardListItem *added, gpointer removed,
                    gpointer web) {
    if (on_website() && !write_all(webkit_web_view_can_go_back(web) ? "LWB1" : "LWB0", 4))
        g_main_loop_quit(loop);
}

static void died(WebKitWebView *web, WebKitWebProcessTerminationReason code, gpointer unused) {
    g_main_loop_quit(loop);
}
static gboolean load_error(WebKitWebView *web, WebKitLoadEvent event, const char *uri,
                           GError *error, gpointer unused) {
    if (*service && !in_bundle(uri)) {
        // A page that is there already stays there if it only went nowhere: the load was given up, or
        // it led to another host or to something that is no page.
        gboolean nowhere =
            g_error_matches(error, WEBKIT_NETWORK_ERROR, WEBKIT_NETWORK_ERROR_CANCELLED) ||
            g_error_matches(error, WEBKIT_POLICY_ERROR,
                            WEBKIT_POLICY_ERROR_FRAME_LOAD_INTERRUPTED_BY_POLICY_CHANGE);
        if (!fallen && !(presented && nowhere))
            fall_back(web);
        return TRUE;
    }
    // A superseded load is allowed to return to the displayed page.
    // A failed first visit has no page to fall back to.
    if (!presented || !g_error_matches(error, WEBKIT_NETWORK_ERROR, WEBKIT_NETWORK_ERROR_CANCELLED))
        g_main_loop_quit(loop);
    return TRUE;
}

static void key_event(WebKitWebView *web, guint code, guint sym) {
#ifdef LUMO_MEDIA_TEST
    test_key(sym);
#endif
    WPEView *view = webkit_web_view_get_wpe_view(web);
    WPEEventType types[2] = {WPE_EVENT_KEYBOARD_KEY_DOWN, WPE_EVENT_KEYBOARD_KEY_UP};
    for (int j = 0; j < 2; j++) {
        WPEEvent *evt =
            wpe_event_keyboard_new(types[j], view, WPE_INPUT_SOURCE_KEYBOARD,
                                   (guint32)(g_get_monotonic_time() / 1000), 0, code, sym);
        wpe_view_event(view, evt);
        wpe_event_unref(evt);
    }
}

// The TV supplies the keyboard. This one isolated-world request spans the
// edit. Only an actual OK starts it. No page code can call this handler,
// and no field contents, URL or account are sent back to the TV process.
#define WORLD "Lumo keyboard"
static const char examine[] =
#include "keyboard.h"
    "\nreturn edit(request);";
static WebKitScriptMessageReply *entry;
static JSCContext *entry_context;
static gboolean keyboard(WebKitUserContentManager *manager, JSCValue *value,
                         WebKitScriptMessageReply *reply, gpointer unused) {
    if (entry || !jsc_value_is_string(value))
        return FALSE;
    char *data = jsc_value_to_string(value);
    unsigned kind = data ? keyboard_kind(&buttons, data, strlen(data)) : 0;
    g_free(data);
    if (!kind)
        return FALSE;
    if (buttons.count) {
        // A key arrived while OK was asking about focus. Never open a
        // modal keyboard behind that key and wait forever for its reply.
        JSCValue *cancel = jsc_value_new_null(jsc_value_get_context(value));
        webkit_script_message_reply_return_value(reply, cancel);
        g_object_unref(cancel);
        return TRUE;
    }
    disarm_motion();
    entry = webkit_script_message_reply_ref(reply);
    entry_context = g_object_ref(jsc_value_get_context(value));
    if (!write_all(kind == 1 ? "LWK1" : "LWP1", 4))
        g_main_loop_quit(loop);
    return TRUE;
}

static void complete(const char *text) {
    if (!entry)
        return;
    JSCValue *value =
        text ? jsc_value_new_string(entry_context, text) : jsc_value_new_null(entry_context);
    webkit_script_message_reply_return_value(entry, value);
    g_object_unref(value);
    g_clear_pointer(&entry, webkit_script_message_reply_unref);
    g_clear_object(&entry_context);
}

static void change_document(void) {
    new_document(&buttons, entry != NULL);
    complete(NULL);
}

static void answer_keyboard(const char *text) {
    if (take_answer(&buttons))
        complete(text);
}

static void dispatch_keys(WebKitWebView *web);
static guint active_code, active_sym;

static void armed(GObject *obj, GAsyncResult *result, gpointer request) {
    WebKitWebView *web = WEBKIT_WEB_VIEW(obj);
    JSCValue *value = webkit_web_view_evaluate_javascript_finish(web, result, NULL);
    if (!finish_key(&buttons, KEY_MOTION, GPOINTER_TO_UINT(request))) {
        g_clear_object(&value);
        return;
    }
    if (ready) {
        if (!buttons.count && value && jsc_value_is_boolean(value) && jsc_value_to_boolean(value)) {
            gint64 now = g_get_monotonic_time();
            movement_until = now + 400 * G_TIME_SPAN_MILLISECOND;
            scene_until = now + 5 * G_TIME_SPAN_SECOND;
        }
        key_event(web, active_code, active_sym);
    }
    g_clear_object(&value);
    dispatch_keys(web);
}

static void navigate(WebKitWebView *web, guint code, guint sym) {
    if (!animate || buttons.count || sym == XKB_KEY_Escape) {
        key_event(web, code, sym);
        return;
    }
    // Send only the TV's integer to an isolated world. Wait for that
    // world before delivering the matching trusted key. A missing
    // observer must not prevent ordinary navigation.
    char script[64];
    g_snprintf(script, sizeof script, "globalThis.lumoArm?.(%u)", buttons.active);
    active_code = code;
    active_sym = sym;
    buttons.pending = KEY_MOTION;
    webkit_web_view_evaluate_javascript(web, script, -1, motion_world, NULL, NULL, armed,
                                        GUINT_TO_POINTER(buttons.active));
}

static void focused(GObject *obj, GAsyncResult *result, gpointer request) {
    WebKitWebView *web = WEBKIT_WEB_VIEW(obj);
    JSCValue *value = webkit_web_view_call_async_javascript_function_finish(web, result, NULL);
    gboolean handled = value && jsc_value_is_number(value) && jsc_value_to_int32(value);
    g_clear_object(&value);
    if (!finish_key(&buttons, KEY_FOCUS, GPOINTER_TO_UINT(request)))
        return;
    if (ready && !handled)
        navigate(web, 36, XKB_KEY_Return);
    dispatch_keys(web);
}

static void dispatch_keys(WebKitWebView *web) {
    while (ready && buttons.pending == KEY_READY && buttons.count) {
        disarm_motion();
        switch (dequeue(&buttons)) {
        case 'U':
            navigate(web, 111, XKB_KEY_Up);
            break;
        case 'D':
            navigate(web, 116, XKB_KEY_Down);
            break;
        case 'L':
            navigate(web, 113, XKB_KEY_Left);
            break;
        case 'R':
            navigate(web, 114, XKB_KEY_Right);
            break;
        case 'B':
            if (tv_width) {
                // The key that a page for this TV waits for. The next one is for the page too.
                navigate(web, 22, XKB_KEY_BackSpace);
                if (!write_all("LWB1", 4))
                    g_main_loop_quit(loop);
            } else if (on_website())
                webkit_web_view_go_back(web);
            else
                navigate(web, 9, XKB_KEY_Escape);
            break;
        case 'O': {
            char script[sizeof examine + 32];
            g_snprintf(script, sizeof script, "const request=%u;%s", buttons.active, examine);
            buttons.pending = KEY_FOCUS;
            webkit_web_view_call_async_javascript_function(
                web, script, -1, NULL, WORLD, NULL, NULL, focused, GUINT_TO_POINTER(buttons.active));
            break;
        }
        }
    }
}

static gboolean input(int fd, GIOCondition cond, gpointer data) {
    char keys[256];
    static char text[1025];
    static gsize used;
    static gboolean writing;
    WebKitWebView *web = WEBKIT_WEB_VIEW(data);
    ssize_t n;
    if ((cond & (G_IO_HUP | G_IO_ERR)) || (n = read(fd, keys, sizeof keys)) <= 0) {
        g_main_loop_quit(loop);
        return G_SOURCE_REMOVE;
    }
    for (ssize_t i = 0; i < n; i++) {
#if defined(LUMO_MEDIA_TEST) && defined(LUMO_MEDIA_CLOCK)
        // Only outside text entry. Clock updates never disarm a pending
        // key or enter WebKit's keyboard / focus handlers.
        if (!writing && media_clock_byte((guint8)keys[i]))
            continue;
#endif
        disarm_motion();
        if (writing) {
            if (keys[i] == '\n') {
                text[used] = 0;
                if (!g_utf8_validate(text, used, NULL) || g_utf8_strlen(text, used) > 256)
                    goto invalid;
                answer_keyboard(text);
                explicit_bzero(text, used);
                used = 0;
                writing = FALSE;
            } else if (used == sizeof text - 1 || (guint8)keys[i] < 32)
                goto invalid;
            else
                text[used++] = keys[i];
            continue;
        }
        if (keys[i] == 'T') {
            writing = TRUE;
            continue;
        }
        if (keys[i] == 'C') {
            answer_keyboard(NULL);
            continue;
        }
        // After publishing a keyboard request only the TV's answer can
        // release it. Already queued navigation must never redirect the
        // text for one field to a different field.
        if (entry || buttons.discard_text || !ready)
            continue;
        if (!enqueue(&buttons, keys[i]))
            goto invalid;
        dispatch_keys(web);
    }
    return G_SOURCE_CONTINUE;
invalid:
    g_main_loop_quit(loop);
    return G_SOURCE_REMOVE;
}

// Only owner-configured visits have a datagram socket on fd 3. No
// website gets this descriptor or access to the controller's storage.
#define ACCOUNT "Lumo saved account"
static const char login_script[] =
#include "login.h"
;
static void navigation(WebKitUserContentManager *manager, JSCValue *value, gpointer unused) {
    if (jsc_value_is_boolean(value) && !write_all(jsc_value_to_boolean(value) ? "LWB1" : "LWB0", 4))
        g_main_loop_quit(loop);
}

static gboolean back_key(WebKitUserContentManager *manager) {
    static const char script[] =
#include "navigation.h"
    ;
    g_signal_connect(manager, "script-message-received::lumoBack", G_CALLBACK(navigation), NULL);
    if (!webkit_user_content_manager_register_script_message_handler(manager, "lumoBack", WORLD))
        return FALSE;
    WebKitUserScript *observe = webkit_user_script_new_for_world(
        script, WEBKIT_USER_CONTENT_INJECT_TOP_FRAME, WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_END,
        WORLD, NULL, NULL);
    webkit_user_content_manager_add_script(manager, observe);
    webkit_user_script_unref(observe);
    return TRUE;
}

// The process owns one WebView. Only the initial document gets the
// profile received over the private socket. Before the app starts its
// own navigation the isolated script acknowledges receipt. Replace it
// with the same observer configured with just the server and app.
static WebKitUserScript *opening_login, *later_login;

static WebKitUserScript *login_observer(const guint8 *profile, gsize n) {
    char *encoded = g_base64_encode(profile, n);
    char *source = g_strdup_printf("(%s)(JSON.parse(atob('%s')));", login_script, encoded);
    WebKitUserScript *script = webkit_user_script_new_for_world(
        source, WEBKIT_USER_CONTENT_INJECT_TOP_FRAME, WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START,
        ACCOUNT, NULL, NULL);
    explicit_bzero(encoded, strlen(encoded));
    g_free(encoded);
    explicit_bzero(source, strlen(source));
    g_free(source);
    return script;
}

static void save_login(WebKitUserContentManager *manager, JSCValue *value, gpointer unused) {
    if (opening_login && jsc_value_is_boolean(value) && !jsc_value_to_boolean(value)) {
        webkit_user_content_manager_remove_script(manager, opening_login);
        g_clear_pointer(&opening_login, webkit_user_script_unref);
        webkit_user_content_manager_add_script(manager, later_login);
        g_clear_pointer(&later_login, webkit_user_script_unref);
        return;
    }
    if (!jsc_value_is_string(value))
        return;
    char *data = jsc_value_to_string(value);
    size_t len = data ? strlen(data) : 0;
    // The socket limit is in bytes. Never drop an oversized change
    // silently, since that would restore the previous account later.
    const char *report = len && len <= 4096 ? data : "null";
    size_t size = report == data ? len : sizeof("null") - 1;
    if (send(3, report, size, MSG_NOSIGNAL | MSG_DONTWAIT) != (ssize_t)size)
        g_main_loop_quit(loop);
    if (data)
        explicit_bzero(data, len);
    g_free(data);
}

static gboolean account(WebKitUserContentManager *manager, const char *app) {
    char site[241];
    ssize_t n = recv(3, site, sizeof site, MSG_DONTWAIT);
    if (n <= 8 || (size_t)n >= sizeof site)
        return FALSE;
    site[n] = 0;
    if (strncmp(site,"https://",8) ||
        strspn(site+8,"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789.-_:/~") != (size_t)n-8)
        return FALSE;
    char *socket = !strcmp(app,"litefin") ? g_strdup_printf(" wss://%s/",site+8) : g_strdup("");
    policy_header = g_strdup_printf(
        "default-src 'none'; base-uri 'none'; object-src 'none'; frame-ancestors 'none'; "
        "form-action 'none'; frame-src 'none'; worker-src 'self' blob:; "
        "script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; "
        "font-src 'self' data:; connect-src 'self' blob: %s/%s; "
        "img-src 'self' data: blob: %s/; media-src 'self' blob: data: %s/",site,socket,site,site);
    g_free(socket);
    guint8 input[4097];
    ssize_t len = recv(3, input, sizeof input, MSG_DONTWAIT);
    if (len < 1 || (size_t)len >= sizeof input)
        return FALSE;
    g_signal_connect(manager, "script-message-received::lumoLogin", G_CALLBACK(save_login), NULL);
    if (!webkit_user_content_manager_register_script_message_handler(manager, "lumoLogin", ACCOUNT))
        return FALSE;
    opening_login = login_observer(input, len);
    explicit_bzero(input, sizeof input);
    // The site alphabet above excludes quotes, backslashes and control
    // bytes. Only one of these two literal app names enters the envelope.
    const char *name = !strcmp(app, "litefin") ? "litefin" : "immich-lite";
    char *observer = g_strdup_printf("{\"app\":\"%s\",\"site\":\"%s\"}", name, site);
    later_login = login_observer((const guint8 *)observer, strlen(observer));
    g_free(observer);
    webkit_user_content_manager_add_script(manager, opening_login);
    return TRUE;
}

int main(int argc, char **argv) {
    if (getuid() == 0 || getpid() != 2 || getppid() != 1 || prctl(PR_GET_SECCOMP) != 2 ||
        prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) != 1)
        return 2;
    signal(SIGPIPE, SIG_IGN);
    if (argc == 5 && tv_learn(argv[4]))
        argc--;
    if (argc != 3 && argc != 4)
        return 4;
    gboolean remember = argc == 4 && !strcmp(argv[3], "--login");
    if (argc == 4 && !remember && !service_learn(argv[3]))
        return 4;
    // The existing private photo route permits exactly this app origin.
    // Never give another package the same origin, even one named bundle.
    if (!strcmp(argv[1],"immich-lite"))
        g_strlcpy(origin,"lumo-app://bundle/",sizeof origin);
    else
        g_snprintf(origin,sizeof origin,"lumo-app://app-%s/",argv[1]);
    if (remember && fcntl(3, F_SETFD, FD_CLOEXEC) < 0)
        return 5;
    loop = g_main_loop_new(NULL, FALSE);
    WPEDisplay *display = wpe_display_headless_new();
    WebKitWebContext *context = webkit_web_context_get_default();
    webkit_web_context_set_cache_model(context, WEBKIT_CACHE_MODEL_DOCUMENT_VIEWER);
    WebKitSecurityManager *security = webkit_web_context_get_security_manager(context);
    webkit_security_manager_register_uri_scheme_as_cors_enabled(security, "lumo-app");
    webkit_web_context_register_uri_scheme(context, "lumo-app", asset, NULL, NULL);
    // Only the pages of the streaming services keep something, such as who is signed in.
    WebKitNetworkSession *session = tv_width ? keeping() : webkit_network_session_new_ephemeral();
    webkit_network_session_set_tls_errors_policy(session, WEBKIT_TLS_ERRORS_POLICY_FAIL);
    // A film starts when its address has arrived, which can be long after the key. The base decides
    // from when on it accepts one (`web_may_play`), so the page itself needs no such rule.
    WebKitWebsitePolicies *policies =
        webkit_website_policies_new_with_policies("autoplay", WEBKIT_AUTOPLAY_ALLOW, NULL);
    WebKitWebView *web = WEBKIT_WEB_VIEW(g_object_new(WEBKIT_TYPE_WEB_VIEW, "display", display,
                                                      "network-session", session,
                                                      "website-policies", policies, NULL));
    g_object_unref(policies);
    WebKitSettings *settings = webkit_web_view_get_settings(web);
    WebKitUserContentManager *manager = webkit_web_view_get_user_content_manager(web);
    if (remember && !account(manager, argv[1]))
        return 5;
    gboolean motion = !strcmp(argv[2], "motion");
    gboolean partial = motion || !strcmp(argv[2], "regions");
    if (motion && (!strcmp(argv[1], "litefin") || !strcmp(argv[1], "immich-lite") ||
                   !strcmp(argv[1], "screen")) && !observe_motion(manager))
        return 7;
    if (motion && !strcmp(argv[1], "immich-lite")) {
        // Leave the last image at full brightness during the fetch.
        // The GPU can fade directly to the replacement once it paints.
        WebKitUserStyleSheet *style = webkit_user_style_sheet_new(
            "#viewer-img { transition: none !important; } "
            "#viewer-img.loading { opacity: 1 !important; }",
            WEBKIT_USER_CONTENT_INJECT_TOP_FRAME, WEBKIT_USER_STYLE_LEVEL_USER, NULL, NULL);
        webkit_user_content_manager_add_style_sheet(manager, style);
        webkit_user_style_sheet_unref(style);
    }
    if (partial &&
        (!strcmp(argv[1], "litefin") || !strcmp(argv[1], "immich-lite")) && !back_key(manager))
        return 6;
    g_signal_connect(manager, "script-message-with-reply-received::keyboard", G_CALLBACK(keyboard),
                     NULL);
    if (!webkit_user_content_manager_register_script_message_handler_with_reply(manager, "keyboard",
                                                                                WORLD))
        return 4;
    // The headless display has no GPU. Use WebKit's non-composited CPU
    // renderer directly instead of running GPU shaders in Mesa softpipe.
    WebKitFeatureList *features = webkit_settings_get_all_features();
    for (gsize i = 0; i < webkit_feature_list_get_length(features); ++i) {
        WebKitFeature *feature = webkit_feature_list_get(features, i);
        const char *name = webkit_feature_get_identifier(feature);
#if defined(LUMO_MEDIA_TEST) && !defined(LUMO_MEDIA_CONTROL) && !defined(LUMO_MEDIA_EXTERNAL) && \
    !defined(LUMO_MEDIA_AUTOPLUG)
        if (!g_strcmp0(name, "AcceleratedCompositing")) {
            webkit_settings_set_feature_enabled(settings, feature, TRUE);
            continue;
        }
#endif
        if (!g_strcmp0(name, "AcceleratedCompositing") ||
            !g_strcmp0(name, "ForceCompositingMode") ||
            !g_strcmp0(name, "ThreadedScrolling") ||
            !g_strcmp0(name, "HardwareAcceleration"))
            webkit_settings_set_feature_enabled(settings, feature, FALSE);
    }
    webkit_feature_list_unref(features);
#ifdef LUMO_MEDIA_TEST
    if (remember || strcmp(argv[1], TEST_APP) || !test_media(manager))
        return 8;
#ifdef LUMO_PLAYER_CONTROLS
    test_player_setup(web, manager);
#endif
    webkit_settings_set_enable_media(settings, TRUE);
#else
    // The launcher names the base's socket for films. Without one the page has no media at all.
    webkit_settings_set_enable_media(settings, getenv("LUMO_MOVIE") != NULL);
    // Sound comes only with a film. A film alone in full screen would leave no hole in the page.
    webkit_settings_set_enable_webaudio(settings, FALSE);
    webkit_settings_set_enable_media_stream(settings, FALSE);
    webkit_settings_set_enable_fullscreen(settings, FALSE);
#endif
    if (*service) {
        // Say what this is. WebKit names other browsers to some websites, and that is never wanted here.
        webkit_settings_set_enable_site_specific_quirks(settings, FALSE);
        webkit_settings_set_user_agent_with_application_details(settings, "LumoTV", "1");
        // Not every website is made for a remote control. A page that moves the focus itself still does.
        webkit_settings_set_enable_spatial_navigation(settings, !tv_width);
        if (tv_width)
            be_a_tv(web, settings, manager);
        else
            g_signal_connect(webkit_web_view_get_back_forward_list(web), "changed",
                             G_CALLBACK(history), web);
        // The base gives the first picture 45 s.
        g_timeout_add_seconds(20, is_late, web);
    }
    webkit_settings_set_enable_webrtc(settings, FALSE);
    // It reaches the graphics chip, so only a page that can't do without it has it, see graphics.h.
    webkit_settings_set_enable_webgl(settings, tv_webgl);
    webkit_settings_set_enable_developer_extras(settings, FALSE);
    webkit_settings_set_allow_file_access_from_file_urls(settings, FALSE);
    webkit_settings_set_allow_universal_access_from_file_urls(settings, FALSE);
    WPEView *view = webkit_web_view_get_wpe_view(web);
    margin = size_page(wpe_view_get_toplevel(view));
    g_signal_connect(web, "load-changed", G_CALLBACK(page), NULL);
    g_signal_connect(web, "load-failed", G_CALLBACK(load_error), NULL);
    g_signal_connect(web, "web-process-terminated", G_CALLBACK(died), NULL);
    g_signal_connect(web, "decide-policy", G_CALLBACK(policy), NULL);
    g_signal_connect(web, "permission-request", G_CALLBACK(refuse), NULL);
    g_signal_connect(web, "script-dialog", G_CALLBACK(no_dialog), NULL);
    if (partial)
        regions(view);
    if (animate)
        last_page = g_try_malloc((gsize)WIDTH * HEIGHT * 4);
    g_signal_connect(view, "buffer-rendered", G_CALLBACK(frame), web);
    g_unix_fd_add(STDIN_FILENO, G_IO_IN | G_IO_HUP | G_IO_ERR, input, web);
    if (*service)
        webkit_web_view_load_uri(web, service);
    else
        open_own_page(web);
    g_main_loop_run(loop);
    g_clear_pointer(&opening_login, webkit_user_script_unref);
    g_clear_pointer(&later_login, webkit_user_script_unref);
    g_free(last_page);
    return closed ? 0 : 3;
}
