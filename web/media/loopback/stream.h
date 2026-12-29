// SPDX-License-Identifier: GPL-2.0-or-later
// Private fixture only. WebKit owns the player and all of its requests.
#pragma once
#ifndef LUMO_LAB_STREAM
#error "The source override belongs only to the isolated HTTPS trial"
#endif
#include <gst/gst.h>

#define FIXTURE_URI "https://127.0.0.1:18443/clip.mp4"

// Neither signal closures nor markers hold references to the player or
// source. The marker also distinguishes an originally disabled download.
static GQuark lab_uri_watch;
enum { LAB_WATCHING = 1, LAB_OVERRIDDEN };

static void lab_uri_changed(GObject *, GParamSpec *, gpointer);

static void lab_uri_forget(GObject *source) {
    gpointer state = g_object_steal_qdata(source, lab_uri_watch);
    if (!state)
        return;
    g_signal_handlers_disconnect_by_func(source, lab_uri_changed, NULL);
    if (state == GINT_TO_POINTER(LAB_OVERRIDDEN))
        g_object_set(source, "download", TRUE, NULL);
}

static void lab_uri_removed(GstBin *player, GstBin *bin, GstElement *element, gpointer unused) {
    (void)player;
    (void)bin;
    (void)unused;
    if (g_str_equal(G_OBJECT_TYPE_NAME(element), "GstURISourceBin"))
        lab_uri_forget(G_OBJECT(element));
}

// Playbin can set download again after adding the source. Check the URI
// on every assignment and release the override if the source is reused.
static void lab_uri_changed(GObject *source, GParamSpec *change, gpointer unused) {
    (void)change;
    (void)unused;
    gchar *uri = NULL;
    gboolean download = FALSE;
    g_object_get(source, "uri", &uri, "download", &download, NULL);
    gboolean allowed = g_strcmp0(uri, FIXTURE_URI) == 0;
    g_free(uri);
    if (!allowed) {
        lab_uri_forget(source);
    } else if (download && g_object_get_qdata(source, lab_uri_watch)) {
        g_object_set_qdata(source, lab_uri_watch, GINT_TO_POINTER(LAB_OVERRIDDEN));
        g_object_set(source, "download", FALSE, NULL);
        g_printerr("lab uri switched\n");
    }
}

static gboolean lab_uri_property(GObject *node, const gchar *name, GType type, guint flags) {
    GParamSpec *spec = g_object_class_find_property(G_OBJECT_GET_CLASS(node), name);
    return spec && G_PARAM_SPEC_VALUE_TYPE(spec) == type && (spec->flags & flags) == flags;
}

static gboolean lab_uri_added(GSignalInvocationHint *hint, guint n, const GValue *v, gpointer unused) {
    (void)hint;
    (void)unused;
    if (n != 3)
        return TRUE;
    GObject *app = g_value_get_object(v), *node = g_value_get_object(v + 2);
    if (!app || !node || !g_str_equal(G_OBJECT_TYPE_NAME(app), "GstPlayBin3"))
        return TRUE;
    if (g_str_equal(G_OBJECT_TYPE_NAME(node), "GstDownloadBuffer")) {
        g_printerr("lab uri spool\n");
        return TRUE;
    }
    if (!g_str_equal(G_OBJECT_TYPE_NAME(node), "GstURISourceBin") ||
        !lab_uri_property(node, "uri", G_TYPE_STRING, G_PARAM_READABLE) ||
        !lab_uri_property(node, "download", G_TYPE_BOOLEAN, G_PARAM_READWRITE) ||
        !lab_uri_property(node, "use-buffering", G_TYPE_BOOLEAN, G_PARAM_READABLE))
        return TRUE;

    gchar *uri = NULL;
    gboolean download = FALSE, buffering = FALSE;
    g_object_get(node, "uri", &uri, "download", &download, "use-buffering", &buffering, NULL);
    gboolean allowed = g_strcmp0(uri, FIXTURE_URI) == 0;
    g_free(uri);
    g_printerr("lab uri source %d %d %d\n", allowed, download, buffering);
    if (!allowed || !gst_object_has_as_ancestor(GST_OBJECT(node), GST_OBJECT(app)))
        return TRUE;

    gpointer watching = GINT_TO_POINTER(LAB_WATCHING);
    if (g_object_replace_qdata(app, lab_uri_watch, NULL, watching, NULL, NULL))
        g_signal_connect(app, "deep-element-removed", G_CALLBACK(lab_uri_removed), NULL);
    if (g_object_replace_qdata(node, lab_uri_watch, NULL, watching, NULL, NULL)) {
        g_signal_connect(node, "notify::download", G_CALLBACK(lab_uri_changed), NULL);
        g_signal_connect(node, "notify::uri", G_CALLBACK(lab_uri_changed), NULL);
    }
    lab_uri_changed(node, NULL, NULL);
    return TRUE;
}

// One hook for the lifetime of the private plugin. It can be registered
// before WebKit constructs any players or loads the playback plugin.
static gboolean local_web_source(void) {
    static gsize installed;
    if (g_once_init_enter(&installed)) {
        gpointer klass = g_type_class_ref(GST_TYPE_BIN);
        guint id = g_signal_lookup("deep-element-added", GST_TYPE_BIN);
        GSignalQuery query = {0};
        gulong token = 0;
        if (id)
            g_signal_query(id, &query);
        if (query.n_params == 2 && query.param_types[0] == GST_TYPE_BIN &&
            query.param_types[1] == GST_TYPE_ELEMENT && !(query.signal_flags & G_SIGNAL_NO_HOOKS) &&
            g_signal_lookup("deep-element-removed", GST_TYPE_BIN)) {
            lab_uri_watch = g_quark_from_string("lumo-private-uri-watch");
            token = g_signal_add_emission_hook(id, 0, lab_uri_added, NULL, NULL);
        }
        g_type_class_unref(klass);
        g_printerr("lab uri installed %d\n", token != 0);
        g_once_init_leave(&installed, token ? 1 : 2);
    }
    return installed == 1;
}
