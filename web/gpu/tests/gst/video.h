// SPDX-License-Identifier: GPL-2.0-or-later
// Private guest only. The real viewer's GLib loop services the local
// sinks. Nothing from a socket can select an opcode, a pathname or a
// display location in the TV. At most one complete picture is buffered.
#include <sys/un.h>
#include <stdio.h>
#include "trace.h"

#if defined(LUMO_PCM_CONTROLS) || defined(LUMO_LITEFIN_SEEK)
#define LUMO_PCM_GENERATIONS
#endif

static gboolean test_video_showing, test_full_page, test_play;
#ifdef LUMO_PLAYER_CONTROLS
#include "strips.h"

static void test_player_setup(WebKitWebView *web, WebKitUserContentManager *manager) {
#ifdef LUMO_LITEFIN_SEEK
    WebKitSettings *settings = webkit_web_view_get_settings(web);
    WebKitFeatureList *features = webkit_settings_get_all_features();
    const char *names[] = {"AcceleratedCompositing", "ForceCompositingMode",
                           "ThreadedScrolling", "HardwareAcceleration"};
    for (gsize i = 0; i < G_N_ELEMENTS(names); i++) {
        int value = -1;
        for (gsize j = 0; j < webkit_feature_list_get_length(features); j++) {
            WebKitFeature *f = webkit_feature_list_get(features, j);
            if (!g_strcmp0(webkit_feature_get_identifier(f), names[i])) {
                value = webkit_settings_get_feature_enabled(settings, f);
                break;
            }
        }
        g_printerr("lab feature %s %d\n", names[i], value);
    }
    webkit_feature_list_unref(features);
#endif
    WebKitColor empty = {0};
    webkit_web_view_set_background_color(web, &empty);
    // Only the external video's own backing is transparent. Keep the
    // original title, gradients, labels, focus and key handling.
    WebKitUserStyleSheet *style = webkit_user_style_sheet_new(
        "html.player-active, body.player-active, .player-active #app, .player-active #page-container,"
        ".player-active .player-page, .player-active .player-container, .player-active video"
        " {background: transparent !important;}",
        WEBKIT_USER_CONTENT_INJECT_TOP_FRAME, WEBKIT_USER_STYLE_LEVEL_USER, NULL, NULL);
    webkit_user_content_manager_add_style_sheet(manager, style);
    webkit_user_style_sheet_unref(style);
}
#endif
static guint test_frames, test_received;
static guint8 test_frame[10 + WIDTH * HEIGHT * 3 / 2];
#ifdef LUMO_TIMED_AUDIO
#include "timing.h"
static guint8 test_pcm[PCM_MAX];
#endif
#ifdef LUMO_PCM_TEST
// The one-play fixtures revoke on any interruption. Only the separate
// control test allows a bounded sequence of fresh plays.
// A verified audio END stops new data, but the base can still have a
// quarter second queued. Keep cancellation live through the last picture.
static gboolean test_sound_open, test_sound_permitted;
#if !defined(LUMO_PCM_GENERATIONS) && !defined(LUMO_LITEFIN_TEST)
static gboolean test_sound_started;
#endif

static void test_silence(void) {
    if (test_sound_permitted && !write_all("LPX1", 4))
        g_main_loop_quit(loop);
    test_sound_open = test_sound_permitted = FALSE;
}
#endif
struct test_reader {
    gboolean audio, active;
    gsize used, size;
    guint8 report[16];
#ifdef LUMO_TIMED_AUDIO
    gboolean pcm;
    guint8 header[STAMP_SIZE];
    struct test_stamp stamp;
    struct test_track track;
#ifdef LUMO_PCM_GENERATIONS
    guint source;
    int fd;
#endif
#endif
};

static void test_stop(void) {
    test_play = FALSE;
#ifdef LUMO_PLAYER_CONTROLS
    test_player_hide(TRUE);
#endif
#ifdef LUMO_PCM_TEST
    test_silence();
#endif
    if (test_video_showing) {
        test_video_showing = FALSE;
        test_full_page = TRUE;
        if (!write_all("LWX1", 4))
            g_main_loop_quit(loop);
    }
}

#ifdef LUMO_PCM_GENERATIONS
#include "cycle.h"
static struct cycle session;
static struct test_reader *streams[2];

#ifdef LUMO_LITEFIN_SEEK
static gboolean seeking_rewind;
#endif

static void control_key(guint sym) {
    enum cue_action action = C_STOP;
#ifdef LUMO_LITEFIN_SEEK
    static guint step;
    char key = sym == XKB_KEY_Down ? 'D' : sym == XKB_KEY_Return ? 'O' :
               sym == XKB_KEY_Left ? 'L' : sym == XKB_KEY_Escape ? 'B' : 0;
    action = publisher_key(&session, &step, key, presented, test_video_showing,
                           test_sound_permitted);
    if (action == C_PASS)
        return;
    seeking_rewind = action == C_REWIND;
#else
    if (presented && sym == XKB_KEY_Return)
        action = !session.generation ? C_START : session.action == C_HOLD ? C_RESUME : C_HOLD;
    if (sym == XKB_KEY_Left)
        action = C_LEFT;
    if (sym == XKB_KEY_Right)
        action = C_RIGHT;
#endif
    // The old sinks can still be writing. A flushing seek opens a fresh
    // connection per track. Never let a delayed HUP close the new one.
    for (unsigned i = 0; i < G_N_ELEMENTS(streams); ++i) {
        struct test_reader *r = streams[i];
        if (!r->active)
            continue;
        g_source_remove(r->source);
        close(r->fd);
        r->active = FALSE;
        test_track_report(&r->track, r->pcm, FALSE);
    }
    if (!cycle_action(&session, action)) {
        test_silence();
        test_stop();
#ifdef LUMO_LITEFIN_SEEK
        if (action == C_DISMISS)
            g_main_loop_quit(loop);
#endif
        return;
    }
    // Sound is authorized independently by the TV on the same key.
    // Leave the last video picture visible during pause and seek.
    test_sound_permitted = test_sound_open = test_play = action != C_HOLD;
#ifdef LUMO_LITEFIN_SEEK
    // The base has already revoked PCM. Keep LWV1 on the panel and
    // grant the first Back even if the controls were already visible.
    if (action == C_HOLD && !write_all("LWB1", 4))
        g_main_loop_quit(loop);
#endif
}

static gboolean control_packet(struct test_reader *r) {
    switch (cycle_packet(&session, r->pcm, &r->stamp)) {
    case P_BOUNDARY: {
        guint8 header[16];
        cycle_header(&session, header);
        g_printerr("lab generation %u %" G_GUINT64_FORMAT "\n", session.generation, session.start);
        return write_all(header, sizeof header);
    }
    case P_CONTINUE:
        return TRUE;
    case P_REFUSE:
        return FALSE;
    }
    return FALSE;
}
#endif

static void test_key(guint sym) {
    if (sym == XKB_KEY_Left)
        test_mark("key", sym);
    g_printerr("lab key %u page %d\n", sym, presented);
#ifdef LUMO_PCM_GENERATIONS
    control_key(sym);
#else
#ifdef LUMO_PCM_TEST
#ifdef LUMO_LITEFIN_TEST
    // Only the reviewed fixture's path to Sample 01 can arm this test.
    // The guest controller checks the same sequence independently.
    static const guint route[] = {XKB_KEY_Down, XKB_KEY_Return, XKB_KEY_Return};
    static guint step;
    if (step < G_N_ELEMENTS(route) && presented && sym == route[step]) {
        if (++step == G_N_ELEMENTS(route))
            test_sound_permitted = test_sound_open = TRUE;
    } else {
        step = G_N_ELEMENTS(route);
        test_silence();
    }
#else
    if (!test_sound_started && presented && sym == XKB_KEY_Return)
        test_sound_started = test_sound_permitted = test_sound_open = TRUE;
    else if (test_sound_started)
        test_silence();
#endif
#endif
    if (sym == XKB_KEY_Return && presented)
        test_play = TRUE;
#ifndef LUMO_LITEFIN_TEST
    if (sym == XKB_KEY_Down || sym == XKB_KEY_Escape)
        test_stop();
#endif
#endif
}

static void test_next(struct test_reader *r) {
    r->used = 0;
#ifdef LUMO_TIMED_AUDIO
    r->stamp = (struct test_stamp){0};
    r->size = r->audio ? 16 : STAMP_SIZE;
#else
    r->size = r->audio ? 16 : 10;
#endif
}

static gboolean test_receive(int fd, GIOCondition cond, gpointer data) {
    struct test_reader *r = data;
#ifdef LUMO_PCM_TEST
    gboolean complete = FALSE;
#endif
    while (!(cond & (G_IO_ERR | G_IO_NVAL))) {
        guint8 *buffer = r->audio ? r->report : test_frame;
#ifdef LUMO_TIMED_AUDIO
        if (!r->audio)
            buffer = !r->stamp.bytes ? r->header : r->pcm ? test_pcm : test_frame;
#endif
        ssize_t n = read(fd, buffer + r->used, r->size - r->used);
        if (n < 0 && (errno == EWOULDBLOCK || errno == EAGAIN))
            return G_SOURCE_CONTINUE;
        if (n < 0 && errno == EINTR)
            continue;
        if (n <= 0)
            break;
        r->used += (size_t)n;
        if (r->used < r->size)
            continue;
        if (r->audio) {
            guint64 bytes;
            guint32 nonzero;
            memcpy(&bytes, buffer + 4, 8);
            memcpy(&nonzero, buffer + 12, 4);
            if (!memcmp(buffer, "LWA1", 4) && GUINT32_FROM_LE(nonzero) <= 1)
                g_printerr("lab audio %" G_GUINT64_FORMAT " %u\n",
                    GUINT64_FROM_LE(bytes), GUINT32_FROM_LE(nonzero));
            break;
        }
#ifdef LUMO_TIMED_AUDIO
        if (!r->stamp.bytes) {
            if (!test_stamp_read(buffer, r->pcm, &r->track, &r->stamp)) {
                g_printerr("lab invalid %u\n", r->pcm);
                break;
            }
            r->used = 0;
            if (r->stamp.flags == T_END) {
#ifdef LUMO_PCM_TEST
                complete = TRUE;
                if (r->pcm && test_sound_open) {
                    // Drain the remaining quarter-second on valid EOS.
                    if (!write_all(r->header, STAMP_SIZE))
                        g_main_loop_quit(loop);
                    test_sound_open = FALSE;
                }
#endif
                test_track_report(&r->track, r->pcm, TRUE);
                break;
            }
            r->size = r->pcm ? r->stamp.bytes : 10;
            continue;
        }
        if (r->pcm) {
            test_track_add(&r->track, &r->stamp, TRUE);
#ifdef LUMO_PCM_GENERATIONS
            if (!control_packet(r))
                break;
#endif
#ifdef LUMO_PCM_TEST
            if (test_sound_open && (!write_all(r->header, STAMP_SIZE) ||
                                    !write_all(test_pcm, r->stamp.bytes))) {
                g_main_loop_quit(loop);
                break;
            }
#endif
            test_next(r);
            return G_SOURCE_CONTINUE;
        }
#endif
        if (r->size == 10) {
            guint w = buffer[4] | (buffer[5] << 8), h = buffer[6] | (buffer[7] << 8);
            if (memcmp(buffer, "LWV1", 4) || w < 2 || h < 2 || w > WIDTH || h > HEIGHT ||
                ((w | h) & 1) || buffer[8] > 1 || buffer[9] > 1)
                break;
            r->size += w * h * 3 / 2;
#ifdef LUMO_TIMED_AUDIO
            if (r->size != r->stamp.bytes)
                break;
#endif
            continue;
        }
#ifdef LUMO_TIMED_AUDIO
        test_track_add(&r->track, &r->stamp, FALSE);
#ifdef LUMO_PCM_GENERATIONS
        if (!control_packet(r))
            break;
#endif
#endif
        test_received++;
        if (test_play) {
            // Suppress web paints only after the first decoded picture.
            // A playback error cannot strand the page behind a blank plane.
            disarm_motion();
            if (!write_all("LWV1", 4) || !write_all(buffer + 4, r->size - 4)) {
                g_main_loop_quit(loop);
                break;
            }
            if (!test_video_showing) {
                test_video_showing = TRUE;
#ifdef LUMO_PLAYER_CONTROLS
                test_player_present();
#endif
            }
            if (!test_frames++)
                g_printerr("lab first %zu %u %u\n", r->size, buffer[8], buffer[9]);
        }
        test_next(r);
        // Give input and WebKit events a turn between complete pictures.
        return G_SOURCE_CONTINUE;
    }
#ifdef LUMO_TIMED_AUDIO
#ifdef LUMO_PCM_TEST
    if (!r->audio && !complete)
        test_silence();
#endif
    if (!r->audio)
        test_track_report(&r->track, r->pcm, FALSE);
    if (!r->pcm && !r->audio)
#else
    if (!r->audio)
#endif
        g_printerr("lab frames %u seen %u pending %zu\n", test_frames, test_received, r->used);
    r->active = FALSE;
    close(fd);
    return G_SOURCE_REMOVE;
}

static gboolean test_accept(int listener, GIOCondition cond, gpointer data) {
    struct test_reader *r = data;
    int fd = accept4(listener, NULL, NULL, SOCK_CLOEXEC | SOCK_NONBLOCK);
    if (fd < 0)
        return G_SOURCE_CONTINUE;
    struct ucred cred;
    socklen_t len = sizeof cred;
#ifdef LUMO_PCM_GENERATIONS
    if (!r->audio && !test_play) {
        close(fd);
        return G_SOURCE_CONTINUE;
    }
#endif
    if (r->active || getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &cred, &len) ||
        len != sizeof cred || cred.uid != 26184) {
        close(fd);
        return G_SOURCE_CONTINUE;
    }
    r->active = TRUE;
    test_next(r);
    guint source = g_unix_fd_add(fd, G_IO_IN | G_IO_HUP | G_IO_ERR, test_receive, r);
    if (!source) {
        r->active = FALSE;
        close(fd);
        return G_SOURCE_CONTINUE;
    }
#ifdef LUMO_PCM_GENERATIONS
    r->source = source;
    r->fd = fd;
#endif
    return G_SOURCE_CONTINUE;
}

// Observe only enumerated HTMLMediaElement events in the local test.
// Never send untrusted strings to a log or treat these as GPU evidence.
static void test_event(WebKitUserContentManager *manager, JSCValue *value, gpointer unused) {
    if (jsc_value_is_number(value)) {
        int code = jsc_value_to_int32(value);
        if (code >= 1 && code <= 45)
            test_mark("event", code);
#ifdef LUMO_PLAYER_CONTROLS
        if (code == 31)
            player_controls.visible = TRUE;
        if (code == 30)
            test_player_hide(FALSE);
        if (code == 32)
            test_full_page = TRUE;
#endif
#ifdef LUMO_PCM_TEST
        // Only a real end with a finished PCM track can drain the tail.
        // A stalled sink, error, navigation or early stop must cut it.
        if (code == 9 && !test_sound_open)
            test_sound_permitted = FALSE;
        if (code == 12 || code == 13)
            test_silence();
#ifdef LUMO_LITEFIN_SEEK
        if (code == 8)
            seeking_rewind = FALSE;
        if (!seeking_rewind && (code == 6 || code == 7))
            test_silence();
#elif !defined(LUMO_PCM_GENERATIONS)
        if (code == 6 || code == 7)
            test_silence();
#endif
#endif
#ifdef LUMO_LITEFIN_TEST
#ifdef LUMO_LITEFIN_SEEK
        // After the paused player closes, Details gets its own Back
        // even when the publisher didn't change the route fragment.
        if (code == 32 && session.action == C_HOLD && test_video_showing &&
            !write_all("LWB1", 4))
            g_main_loop_quit(loop);
#endif
        // Escape first belongs to the player. Only an actual exit,
        // completion or error releases its picture. A seek can close
        // and re-open the sink without leaving the player.
        if (code == 9 || code == 12 || code == 32)
            test_stop();
        // Give the next Back to Litefin if this one hid controls or
        // left fullscreen. Exit always belongs to the base.
        if ((code == 30 || code == 33) && test_video_showing && !write_all("LWB1", 4))
            g_main_loop_quit(loop);
#endif
        if ((code >= 0 && code < 14000) || (code >= 20000 && code < 20288))
            g_printerr("lab event %d frames %u\n", code, test_frames);
    }
}

static gboolean test_media(WebKitUserContentManager *manager) {
    static const char *paths[] = {"/wire/video", "/wire/audio",
#ifdef LUMO_TIMED_AUDIO
                                  "/wire/pcm",
#endif
    };
    static struct test_reader test_receivers[G_N_ELEMENTS(paths)];
    for (guint i = 0; i < G_N_ELEMENTS(paths); ++i) {
        int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
        struct sockaddr_un addr = {.sun_family = AF_UNIX};
        g_strlcpy(addr.sun_path, paths[i], sizeof addr.sun_path);
        if (fd < 0 || bind(fd, (struct sockaddr *)&addr, sizeof addr) ||
            chmod(paths[i], 0666) || listen(fd, 1))
            return FALSE;
        test_receivers[i].audio = i == 1;
#ifdef LUMO_TIMED_AUDIO
        test_receivers[i].pcm = i == 2;
#ifdef LUMO_PCM_GENERATIONS
        if (i != 1)
            streams[i == 2] = &test_receivers[i];
#endif
#endif
        g_unix_fd_add(fd, G_IO_IN, test_accept, &test_receivers[i]);
    }
    g_signal_connect(manager, "script-message-received::testEvent", G_CALLBACK(test_event), NULL);
#ifdef LUMO_LITEFIN_TEST
    // Observe real HTML media events in the offline client. Never call
    // play(), modify its player, or accept events from the page world.
    static const char observer[] =
#include "player.h"
        ;
    const char *world = "Lumo movie fixture";
    if (!webkit_user_content_manager_register_script_message_handler(manager, "testEvent", world))
        return FALSE;
    WebKitUserScript *script = webkit_user_script_new_for_world(
        observer, WEBKIT_USER_CONTENT_INJECT_TOP_FRAME, WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START,
        world, NULL, NULL);
    webkit_user_content_manager_add_script(manager, script);
    webkit_user_script_unref(script);
    return TRUE;
#else
    return webkit_user_content_manager_register_script_message_handler(manager, "testEvent", NULL);
#endif
}
