// SPDX-License-Identifier: GPL-2.0-or-later
// Only the generated MP4 can reach here. The ordinary asset reader has
// already checked origin, method, path, file type, mount and length.
#if !defined(LUMO_MEDIA_TEST) || !defined(LUMO_MEDIA_TRACKS) || !defined(LUMO_MEDIA_RANGE) || \
    !defined(LUMO_MEDIA_CLOCK) || !defined(LUMO_ONE_WEB_NAMESPACE) || \
    (defined(LUMO_LITEFIN_TEST) && !defined(LUMO_PLAYER_CONTROLS))
#error "Offline Web media fixture only"
#endif
#include "../../runtime/range.h"

static gboolean test_movie_request(WebKitURISchemeRequest *request, const char *name, gsize length) {
    SoupMessageHeaders *input = webkit_uri_scheme_request_get_http_headers(request);
    const char *range = NULL;
    if (input) {
        const char *key, *value;
        SoupMessageHeadersIter it;
        soup_message_headers_iter_init(&it, input);
        while (soup_message_headers_iter_next(&it, &key, &value)) {
            if (!g_ascii_strcasecmp(key, "Range")) {
                if (range) {
                    range = "";
                    break;
                }
                range = value;
            }
        }
    }
    size_t first, count;
    int status = range_part(range, length, &first, &count);
    // Retain a read-only view of the immutable file until WebKit drops
    // its stream, including when a later range cancels an earlier one.
    GMappedFile *file = g_mapped_file_new(name, FALSE, NULL);
    if (!file || g_mapped_file_get_length(file) != length) {
        g_clear_pointer(&file, g_mapped_file_unref);
        return FALSE;
    }
    GBytes *movie = g_mapped_file_get_bytes(file);
    g_mapped_file_unref(file);
    GBytes *part = g_bytes_new_from_bytes(movie, first, count);
    GInputStream *stream = g_memory_input_stream_new_from_bytes(part);
    WebKitURISchemeResponse *response = webkit_uri_scheme_response_new(stream, count);
    SoupMessageHeaders *headers = soup_message_headers_new(SOUP_MESSAGE_HEADERS_RESPONSE);
    soup_message_headers_append(headers, "Accept-Ranges", "bytes");
    soup_message_headers_append(headers, "Cache-Control", "no-store");
    soup_message_headers_set_content_length(headers, count);
    char field[80];
    if (status == 206) {
        g_snprintf(field, sizeof field, "bytes %zu-%zu/%zu", first, first + count - 1, length);
        soup_message_headers_append(headers, "Content-Range", field);
    } else if (status == 416) {
        g_snprintf(field, sizeof field, "bytes */%zu", length);
        soup_message_headers_append(headers, "Content-Range", field);
    }
    g_printerr("lab range %d %zu %zu %zu\n", status, first, count, length);
    webkit_uri_scheme_response_set_http_headers(response, headers);
    webkit_uri_scheme_response_set_status(response, status, NULL);
    webkit_uri_scheme_response_set_content_type(response, "video/mp4");
    webkit_uri_scheme_request_finish_with_response(request, response);
    g_object_unref(response);
    g_object_unref(stream);
    g_bytes_unref(part);
    g_bytes_unref(movie);
    return TRUE;
}
