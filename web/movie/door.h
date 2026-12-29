// SPDX-License-Identifier: GPL-2.0-or-later
// Films of a web page on their way to the TV's base, which owns the decoder, the sound
// and the clock. `sinks.c` has the two GStreamer elements that use this.
//
// One media element of the page is one `Film`, with up to two tracks. Its two sinks find it
// through the pipeline that they are in. Every start and every seek is a new number in the
// base, and so is a film that gets more pictures after its end. All times are microseconds of
// the film. The functions can be called from any thread.
#pragma once
#include <gst/gst.h>

typedef enum { PICTURES, SOUND, TRACKS } TrackKind;
typedef struct Film Film;
gboolean base_offers(const char *word);

// The most that fits into one message, see line/src/cast/media.rs.
enum { MOST_SOUND = 48000, MOST_PICTURE = 6 * 1024 * 1024 - 4096 };

// One message with room for its data. `film_put` takes it over.
typedef struct Packet Packet;
Packet *packet_new(gsize size);
guint8 *packet_data(Packet *packet);

typedef struct {
    gint64 origin; // where the film starts after the last seek
    gint64 pts, end;
    gboolean is_key; // a picture that needs no other
} Times;

// A sink that is part of a pipeline from now on, until `film_leave`.
Film *film_join(GstElement *sink, TrackKind kind);
void film_leave(Film *film, TrackKind kind);

// Another stream for the same sink.
void film_stream(Film *film, TrackKind kind);
// The number of their code, as in line/src/cast/video.rs, and the width and height that they would
// have with square dots.
void film_pictures_are(Film *film, int code, guint width, guint height);
// Nobody waits in the functions below between the two. `seeks` says that the film goes on at
// another time. Otherwise the track only delivers its data again.
void film_flush(Film *film, TrackKind kind);
void film_flushed(Film *film, TrackKind kind, gboolean seeks);

// Wait until the base needs this and hand it over. GST_FLOW_CUSTOM_SUCCESS is for data from
// before a seek that the other track has already begun, and GST_FLOW_ERROR for a film that the
// base does not play.
GstFlowReturn film_put(Film *film, TrackKind kind, Packet *packet, const Times *times);
// The sink does not take what comes. The film is over until a seek, and another one may begin.
void film_fail(Film *film);
// The track has nothing up to this time.
void film_gap(Film *film, TrackKind kind, gint64 end);
// No more data comes. Wait until all of it has been played.
GstFlowReturn film_end(Film *film, TrackKind kind);

void film_play(Film *film, gboolean playing);
// The answer is false before the first data after a start or a seek.
gboolean film_position(Film *film, gint64 *position);
// The two counts belong to one clock report. Before any measurement
// or with an older base, no drop count is available.
gboolean film_pictures(Film *film, guint64 *total, guint64 *dropped);
