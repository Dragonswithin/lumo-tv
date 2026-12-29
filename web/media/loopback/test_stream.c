// SPDX-License-Identifier: GPL-2.0-or-later
// Inactive GStreamer objects only. No URI handler plugin, state change,
// network listener, audio device or display is needed.
#include "stream.h"

static guint alive;
static GString *messages;

static void capture(const gchar *text) {
    g_string_append(messages, text);
}

static void expect(const gchar *text) {
    g_assert_cmpstr(messages->str, ==, text);
    g_string_truncate(messages, 0);
}

static void released(gpointer unused, GObject *object) {
    (void)unused;
    (void)object;
    g_assert(alive);
    --alive;
}

static GstElement *make(const gchar *name) {
    GstElement *node = name ? gst_element_factory_make(name, NULL) : gst_bin_new(NULL);
    g_assert(node && GST_STATE(node) == GST_STATE_NULL);
    gst_object_ref_sink(node);
    g_object_weak_ref(G_OBJECT(node), released, NULL);
    ++alive;
    return node;
}

static void check(GstElement *source, const gchar *uri, gboolean download, gboolean buffering) {
    gchar *actual = NULL;
    gboolean flag = !download, use = !buffering;
    g_assert(GST_STATE(source) == GST_STATE_NULL);
    g_object_get(source, "uri", &actual, "download", &flag, "use-buffering", &use, NULL);
    g_assert_cmpstr(actual, ==, uri);
    g_assert(flag == download && use == buffering);
    g_free(actual);
}

static void handlers(GstElement *node, GCallback function, guint expected) {
    g_assert_cmpuint(g_signal_handlers_block_by_func(node, function, NULL), ==, expected);
    g_assert_cmpuint(g_signal_handlers_unblock_by_func(node, function, NULL), ==, expected);
}

static void untouched(void) {
    GstElement *src = make("urisourcebin");
    g_object_set(src, "uri", FIXTURE_URI, "download", TRUE, "use-buffering", FALSE, NULL);
    const gchar *classes[] = {NULL, "playbin"};
    for (guint i = 0; i < G_N_ELEMENTS(classes); ++i) {
        GstElement *other = make(classes[i]);
        g_assert(gst_bin_add(GST_BIN(other), src));
        check(src, FIXTURE_URI, TRUE, FALSE);
        handlers(src, G_CALLBACK(lab_uri_changed), 0);
        g_assert(gst_bin_remove(GST_BIN(other), src));
        gst_object_unref(other);
    }
    GstElement *player = make("playbin3");
    GstElement *other = make("uridecodebin3");
    g_object_set(other, "uri", FIXTURE_URI, "download", TRUE, "use-buffering", FALSE, NULL);
    g_assert(gst_bin_add(GST_BIN(player), other));
    check(other, FIXTURE_URI, TRUE, FALSE);
    gst_object_unref(other);
    expect("");
    const gchar *uris[] = {
        FIXTURE_URI "?x", FIXTURE_URI "#part", "http://127.0.0.1:18443/clip.mp4",
        "https://localhost:18443/clip.mp4", "https://127.0.0.1:18443/other.mp4",
        "https://127.0.0.1:18444/clip.mp4"
    };
    for (guint i = 0; i < G_N_ELEMENTS(uris); ++i) {
        g_object_set(src, "uri", uris[i], NULL);
        g_assert(gst_bin_add(GST_BIN(player), src));
        check(src, uris[i], TRUE, FALSE);
        handlers(src, G_CALLBACK(lab_uri_changed), 0);
        g_assert(gst_bin_remove(GST_BIN(player), src));
        expect("lab uri source 0 1 0\n");
    }
    handlers(player, G_CALLBACK(lab_uri_removed), 0);
    gst_object_unref(src);
    gst_object_unref(player);
    g_assert_cmpuint(alive, ==, 0);
}

static void targeted(void) {
    GstElement *player = make("playbin3"), *bin = make(NULL), *src = make("urisourcebin");
    g_assert(gst_bin_add(GST_BIN(player), bin));
    g_object_set(src, "uri", FIXTURE_URI, "download", TRUE, "use-buffering", TRUE, NULL);
    g_assert(gst_bin_add(GST_BIN(bin), src));
    check(src, FIXTURE_URI, FALSE, TRUE);
    expect("lab uri source 1 1 1\nlab uri switched\n");

    // A repeated emission must neither stack observers nor reset the
    // remembered download preference.
    g_signal_emit_by_name(player, "deep-element-added", bin, src);
    expect("lab uri source 1 0 1\n");
    handlers(src, G_CALLBACK(lab_uri_changed), 2);
    handlers(player, G_CALLBACK(lab_uri_removed), 1);
    g_object_set(src, "download", TRUE, NULL);
    check(src, FIXTURE_URI, FALSE, TRUE);
    expect("lab uri switched\n");
    g_object_set(src, "uri", FIXTURE_URI "?next", NULL);
    check(src, FIXTURE_URI "?next", TRUE, TRUE);
    handlers(src, G_CALLBACK(lab_uri_changed), 0);
    g_object_set(src, "download", FALSE, NULL);
    check(src, FIXTURE_URI "?next", FALSE, TRUE);
    g_assert(gst_bin_remove(GST_BIN(bin), src));
    expect("");

    // No automatic change on removal if download was already off.
    g_object_set(src, "uri", FIXTURE_URI, "use-buffering", FALSE, NULL);
    g_assert(gst_bin_add(GST_BIN(bin), src));
    expect("lab uri source 1 0 0\n");
    g_assert(gst_bin_remove(GST_BIN(bin), src));
    check(src, FIXTURE_URI, FALSE, FALSE);
    handlers(src, G_CALLBACK(lab_uri_changed), 0);
    g_assert(gst_bin_add(GST_BIN(bin), src));
    g_object_set(src, "download", TRUE, NULL);
    check(src, FIXTURE_URI, FALSE, FALSE);
    expect("lab uri source 1 0 0\nlab uri switched\n");
    handlers(player, G_CALLBACK(lab_uri_removed), 1);
    GstElement *spool = make("downloadbuffer");
    g_assert(gst_bin_add(GST_BIN(bin), spool));
    expect("lab uri spool\n");
    gst_object_unref(spool);
    gst_object_unref(bin);
    gst_object_unref(player);
    check(src, FIXTURE_URI, TRUE, FALSE);
    handlers(src, G_CALLBACK(lab_uri_changed), 0);
    gst_object_unref(src);
    g_assert_cmpuint(alive, ==, 0);
    expect("");
}

int main(int argc, char **argv) {
    g_assert_cmpint(argc, ==, 2);
    g_setenv("GST_PLUGIN_SYSTEM_PATH_1_0", "", TRUE);
    g_setenv("GST_PLUGIN_PATH_1_0", "", TRUE);
    g_setenv("GST_REGISTRY_FORK", "no", TRUE);
    gchar *registry = g_build_filename(g_get_tmp_dir(), "stream-registry.bin", NULL);
    g_setenv("GST_REGISTRY_1_0", registry, TRUE);
    g_free(registry);
    gst_init(NULL, NULL);
    messages = g_string_new(NULL);
    GPrintFunc previous = g_set_printerr_handler(capture);
    g_assert(local_web_source() && local_web_source());
    expect("lab uri installed 1\n");
    const gchar *plugins[] = {"libgstcoreelements.so", "libgstplayback.so"};
    for (guint i = 0; i < G_N_ELEMENTS(plugins); ++i) {
        gchar *path = g_build_filename(argv[1], plugins[i], NULL);
        GstPlugin *plugin = gst_plugin_load_file(path, NULL);
        g_free(path);
        g_assert(plugin);
        gst_object_unref(plugin);
    }
    untouched();
    targeted();
    g_set_printerr_handler(previous);
    g_string_free(messages, TRUE);
    gst_deinit();
    g_print("Isolated URI streaming and notification lifetime passed.\n");
    return 0;
}
