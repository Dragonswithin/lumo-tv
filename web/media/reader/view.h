// SPDX-License-Identifier: GPL-2.0-or-later
// Included only in the offline, one-Web-process viewer fixture. The
// page sees neither these sockets nor the record headers. It cannot
// authorize a route or pick a layer by posting a script message.
#pragma once
#if !defined(LUMO_MEDIA_TEST) || !defined(LUMO_MEDIA_AUTOPLUG) || !defined(LUMO_ONE_WEB_NAMESPACE)
#error "Use the offline, per-visit platform fixture"
#endif
#include <stdint.h>
#include "receiver.h"

static gboolean test_video_showing, test_full_page;
static gboolean may_show;
#ifndef LUMO_TRACK_PREVIEW
static gboolean retained_preroll;
#endif
static guint picture_count, sound_count;
static guint64 sound_pairs;

#ifdef LUMO_PLAYER_CONTROLS
#include "../../gpu/tests/gst/strips.h"

static void test_player_setup(WebKitWebView *web, WebKitUserContentManager *manager) {
    WebKitColor empty = {0};
    webkit_web_view_set_background_color(web, &empty);
    WebKitUserStyleSheet *style = webkit_user_style_sheet_new(
        "html.player-active, body.player-active, .player-active #app, .player-active #page-container,"
        ".player-active .player-page, .player-active .player-container, .player-active video"
        " {background: transparent !important;}",
        WEBKIT_USER_CONTENT_INJECT_TOP_FRAME, WEBKIT_USER_STYLE_LEVEL_USER, NULL, NULL);
    webkit_user_content_manager_add_style_sheet(manager, style);
    webkit_user_style_sheet_unref(style);
}
#endif

static void test_key(guint sym) {
    if (sym == XKB_KEY_Return && presented)
        may_show = TRUE;
}

static void media_broken(void) {
    // A truncated or stalled record closes the whole disposable visit.
    g_printerr("lab track fault\n");
    g_main_loop_quit(loop);
}

static gboolean media_forward(const guint8 header[56], const guint8 *data, gsize size) {
    const gboolean pcm = header[1] == 'P';
    guint32 code;
    memcpy(&code, header + 24, sizeof code);
    code = GUINT32_FROM_LE(code);
    if (!size) {
        g_printerr("lab track %c %u %u %u %" G_GUINT64_FORMAT "\n", pcm ? 'a' : 'v',
                   code, picture_count, sound_count, sound_pairs);
    } else if (pcm) {
        ++sound_count;
        sound_pairs += size / 4;
    } else {
        ++picture_count;
    }
#ifdef LUMO_TRACK_PREVIEW
    // Validate the decoder and transport before involving the speaker
    // route. This build only offers complete LWV1 pictures to Base.
    if (!size || pcm || !may_show)
        return TRUE;
    if (!write_all(data, size))
        return FALSE;
#else
    // One callback per fully validated record. Keep it on the sole UI
    // writer so page, player and keyboard messages never interleave.
    if (!write_all(header, 56) || (size && !write_all(data, size)))
        return FALSE;
#endif
    gboolean picture = size && !pcm;
#ifndef LUMO_TRACK_PREVIEW
    if (!pcm) {
        if (size && !may_show)
            retained_preroll = TRUE;
        if (code == MR_PLAYING && retained_preroll)
            picture = TRUE;
        const gboolean boundary = code == MR_SEGMENT || code == MR_FLUSH || code == MR_STOP;
        if (boundary || code == MR_PLAYING)
            retained_preroll = FALSE;
#ifdef LUMO_PLAYER_CONTROLS
        if (boundary && test_video_showing)
            test_player_segment();
        if (picture && may_show)
            player_controls.await_picture = FALSE;
#endif
    }
#endif
    if (picture && may_show && !test_video_showing) {
        disarm_motion();
        test_video_showing = TRUE;
#ifdef LUMO_CAPTION_TEST
        // Only a validated movie can open the transport strip reader.
        player_controls.visible = TRUE;
#endif
#ifdef LUMO_PLAYER_CONTROLS
        test_player_present();
#endif
    }
    return TRUE;
}

#ifdef LUMO_MEDIA_CLOCK
#include "feedback.h"
#endif

static void withdraw_movie(void) {
    may_show = FALSE;
#ifdef LUMO_PLAYER_CONTROLS
    test_player_hide(TRUE);
#endif
    if (test_video_showing) {
        test_video_showing = FALSE;
        test_full_page = TRUE;
        if (!write_all("LWX1", 4))
            g_main_loop_quit(loop);
    }
}

static void media_event(WebKitUserContentManager *manager, JSCValue *value, gpointer unused) {
    if (!jsc_value_is_number(value))
        return;
    int code = jsc_value_to_int32(value);
    // These events can withdraw a picture or update an existing
    // control strip. No DOM assertion starts a stream or unmutes audio.
    if (code < 0 || code > 45)
        return;
    g_printerr("lab event %d frames %u\n", code, picture_count);
#if defined(LUMO_PLAYER_CONTROLS) && !defined(LUMO_CAPTION_TEST)
    if (code == 31)
        player_controls.visible = TRUE;
    if (code == 30)
        test_player_hide(FALSE);
    if ((code == 30 || code == 33) && test_video_showing && !write_all("LWB1", 4))
        g_main_loop_quit(loop);
#endif
    if (code == 9 || code == 12 || code == 32)
        withdraw_movie();
    if (code == 13 && test_video_showing)
        withdraw_movie();
}

static gboolean test_media(WebKitUserContentManager *manager) {
    if (!media_listen())
        return FALSE;
    g_signal_connect(manager, "script-message-received::testEvent", G_CALLBACK(media_event), NULL);
#ifdef LUMO_LITEFIN_TEST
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
