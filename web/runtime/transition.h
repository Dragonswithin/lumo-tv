// SPDX-License-Identifier: GPL-2.0-or-later
// A hint is attached to exactly one changed picture. Only a remote key
// can arm the observer. There is no polling while the picture is still.
#include "remote.h"
static struct remote buttons;
static const char motion_world[] = "Lumo motion";
static gboolean animate;
static gint64 movement_until, scene_until, fade_until;
static gint16 movement[6];

static void disarm_motion(void) {
    movement_until = scene_until = fade_until = 0;
    movement[2] = 0;
}

static gboolean parse_motion(const char *data, gsize length, gint16 result[6]) {
    char copy[48];
    if (length < 11 || length >= sizeof copy || memchr(data, 0, length))
        return FALSE;
    memcpy(copy, data, length);
    copy[length] = '\0';
    char *start = copy;
    for (int i = 0; i < 6; i++) {
        char *end;
        if (!g_ascii_isdigit(*start) && *start != '-')
            return FALSE;
        gint64 v = g_ascii_strtoll(start, &end, 10);
        if (end == start || *end != (i == 5 ? '\0' : ',') || v < -WIDTH || v > WIDTH)
            return FALSE;
        result[i] = (gint16)v;
        start = end + 1;
    }
    int x = result[0], y = result[1], w = result[2], h = result[3];
    int dx = result[4], dy = result[5];
    return x >= 0 && y >= 0 && w > 0 && h > 0 && x + w <= WIDTH && y + h <= HEIGHT &&
           abs(dx) <= w && abs(dy) <= h && (!dx || !dy);
}

static void moved(WebKitUserContentManager *manager, JSCValue *value, gpointer unused) {
    gint64 now = g_get_monotonic_time();
    if (!presented || now >= scene_until || !jsc_value_is_string(value))
        return;
    GBytes *bytes = jsc_value_to_string_as_bytes(value);
    if (bytes) {
        gint16 fields[6];
        gsize size;
        const char *text = g_bytes_get_data(bytes, &size);
        gsize start = prefix(buttons.active, text, size);
        if (start && parse_motion(text + start, size - start, fields)) {
            // Only a confirmed full-screen route or photo can extend
            // the scroll deadline. Composing a decoded image took about
            // 0.8 s in the ARM guest. Give it a second paint interval,
            // within the original key's five-second limit.
            gboolean fade = fields[2] == WIDTH && fields[3] == HEIGHT && !fields[4] && !fields[5];
            if (fade)
                movement_until = MIN(scene_until, now + 1500 * G_TIME_SPAN_MILLISECOND);
            if (now < movement_until)
                memcpy(movement, fields, sizeof fields);
            scene_until = 0;
        }
        g_bytes_unref(bytes);
    }
}

static gboolean send_motion(WPERectangle area, WPERectangle patch, gboolean *fade) {
    gint64 now = g_get_monotonic_time();
    // A poster or label can arrive a paint after its details page.
    // Only a confirmed fade can group those paints. Never delay a
    // frame, retain a WPE buffer or extend the animation on a repaint.
    if (now < fade_until)
        return write_all("LWF1", 4);
    if (!movement[2] || now >= movement_until)
        return TRUE;
    if (!motion_matches(movement, area, patch))
        return TRUE;
    guint16 header[6];
    for (int i = 0; i < 6; i++)
        header[i] = GUINT16_TO_LE((guint16)movement[i]);
    movement_until = 0;
    *fade = movement[2] == WIDTH && movement[3] == HEIGHT && !movement[4] && !movement[5];
    return write_all("LWM1", 4) && write_all(header, sizeof header);
}

static gboolean observe_motion(WebKitUserContentManager *manager) {
    static const char script[] =
#include "motion.h"
    ;
    g_signal_connect(manager, "script-message-received::lumoMotion", G_CALLBACK(moved), NULL);
    if (!webkit_user_content_manager_register_script_message_handler(manager, "lumoMotion", motion_world))
        return FALSE;
    WebKitUserScript *observe = webkit_user_script_new_for_world(
        script, WEBKIT_USER_CONTENT_INJECT_TOP_FRAME, WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START,
        motion_world, NULL, NULL);
    webkit_user_content_manager_add_script(manager, observe);
    webkit_user_script_unref(observe);
    animate = TRUE;
    return TRUE;
}
