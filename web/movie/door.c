// SPDX-License-Identifier: GPL-2.0-or-later
// The private connection from a page to the TV's base, with the messages of
// line/src/cast/media.rs.
//
// The base opens the socket for one visit of an app, and the launcher puts it into the page's
// sandbox. The first film connects, and later ones use the same connection. A film that begins
// takes it over from the one before, because the TV has one decoder.
//
// Only the thread in `carry` reads and writes the socket. All others add messages to a queue, so
// that a pause or a seek never waits for a picture. The base must get data early enough and not
// too much of it: it keeps everything in memory while the film is held. So `film_put` waits for
// the clock that the base reports. If a track runs dry, the film is held until there is enough
// again, or its clock would run away from pictures that arrive later.
//
// The base also stops its clock by itself when the sound runs dry, because the sound processor
// could not go on after that. It has to hear when no sound is missing: at the end of the track and
// in a gap. And it always gets more than it needs to go on.
#define _GNU_SOURCE
#include "door.h"
#include <errno.h>
#include <poll.h>
#include <string.h>
#include <sys/eventfd.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

enum {
    HEADER = 20,
    START = 1,
    SAMPLES,
    PICTURE,
    PAUSE,
    RESUME,
    STOP,
    CLOCK,
    FAILED,
    VIDEO_END,
    READY,
    HELD,
    DRAINED,
    CREDIT,
    TAKEN,
    REFUSED,
    SHAPE,
    SOUND_END = 20,
    COUNTS = 22 // VideoCounts in line/src/cast/media.rs
};

#define MS G_TIME_SPAN_MILLISECOND
// How far the tracks are ahead of the clock. When the base has stopped it, it goes on with 0.3
// seconds of sound, and with 0.7 seconds or 4.5 MB of pictures, see base/src/media/supply.rs.
#define SOUND_LEAD (400 * MS)
#define PICTURE_LEAD (1000 * MS)
// The decoder wants up to 17 pictures before it shows the first one. They can last over a second.
#define FEW_PICTURES 18
// Large pictures count by their bytes. The decoder's queue has room for two of the largest ones. It
// must not be full while the film is held, or the message to go on would wait behind a picture.
// Only 4K has such large ones, and there the decoder needs up to 8, one in work and the next one.
#define ENOUGH_BYTES MOST_PICTURE
#define FEW_LARGE_PICTURES 10
// A track has run dry with so much left, and there is enough again with that much.
#define DRY (60 * MS)
#define ENOUGH (300 * MS)
// The base reports every 30 ms. Go on from the last report for a little longer than that.
#define BETWEEN (60 * MS)

struct Packet {
    gsize size, sent;
    guint8 bytes[];
};

typedef struct {
    gint64 pts;
    gsize size;
} Ahead;

typedef struct {
    gboolean joined, flushing, ended;
    guint seek;       // which start or seek its data belongs to
    gboolean repeats; // it delivers again what the base has already
    // The pictures from the last key frame on as one number, those in the base and those that came
    // again. See `mark`.
    guint64 sent, again;
    gboolean is_fed;  // the base has some of it since the last seek
    gboolean is_closed; // and knows its `end`. After that it takes sound, but no pictures
    gint64 last;      // the latest time in the base,
    gint64 end;       // when that is over,
    gint64 whole;     // and up to when nothing is missing
} Track;

struct Film {
    GObject *pipeline;
    Track tracks[TRACKS];
    guint seek;     // the one that the base plays, or 0
    guint32 number; // of this film in the base
    guint32 first;  // the one with which its pictures in this code began
    gboolean playing, is_dry, is_held, has_failed, is_drained;
    gboolean runs; // the clock of the base
    gint64 position, at, told;
    int code, told_code;
    guint32 shape, told_shape;
    GArray *ahead; // pictures that the clock has not passed yet
    gsize ahead_size;
    guint64 pictures; // packets for the clock estimate on older bases
    gboolean reports;
    guint32 shown, omitted; // from this Start
    guint64 total, dropped; // in this film, including before a seek
};

static struct {
    GMutex lock;
    GCond change;
    int fd, wake;
    GQueue out;
    gsize waiting;
    guint32 number;
    Film *film;
} door = {.fd = -1, .wake = -1};

gboolean base_offers(const char *what) {
    const char *all = g_getenv("LUMO_MOVIE_ALSO");
    char **words = g_strsplit(all ? all : "", " ", -1);
    gboolean plays = g_strv_contains((const char *const *)words, what);
    g_strfreev(words);
    return plays;
}

Packet *packet_new(gsize size) {
    Packet *packet = g_malloc(sizeof *packet + HEADER + size);
    packet->size = HEADER + size;
    packet->sent = 0;
    return packet;
}

guint8 *packet_data(Packet *packet) { return packet->bytes + HEADER; }

static void clear_queue(void) {
    // The rest of a message that is on its way has to follow, or the base would lose its place.
    Packet *first = g_queue_pop_head(&door.out);
    if (first && (!first->sent || door.fd < 0))
        g_clear_pointer(&first, g_free);
    g_queue_clear_full(&door.out, g_free);
    if (first)
        g_queue_push_head(&door.out, first);
    door.waiting = first ? first->size : 0;
}

static void lose(void) {
    if (door.fd >= 0)
        close(door.fd);
    door.fd = -1;
    clear_queue();
    if (door.film)
        door.film->has_failed = TRUE;
    g_cond_broadcast(&door.change);
}

static void send_packet(guint32 number, guint32 kind, gint64 pts, Packet *packet) {
    guint32 word[] = {GUINT32_TO_LE(number), GUINT32_TO_LE(kind)};
    guint64 time = GUINT64_TO_LE((guint64)pts);
    guint32 length = GUINT32_TO_LE((guint32)(packet->size - HEADER));
    memcpy(packet->bytes, word, 8);
    memcpy(packet->bytes + 8, &time, 8);
    memcpy(packet->bytes + 16, &length, 4);
    g_queue_push_tail(&door.out, packet);
    door.waiting += packet->size;
    eventfd_write(door.wake, 1);
}

static void say(Film *film, guint32 kind, gint64 pts) {
    if (film->number && door.film == film && door.fd >= 0)
        send_packet(film->number, kind, pts, packet_new(0));
}

static gint64 reached(const Film *film) {
    gint64 since = film->runs ? g_get_monotonic_time() - film->at : 0;
    return film->position + CLAMP(since, 0, BETWEEN);
}

static void hold(Film *film) {
    gboolean held = !film->playing || film->is_dry;
    if (held == film->is_held)
        return;
    film->is_held = held;
    say(film, held ? PAUSE : RESUME, 0);
}

static gboolean has(const Film *film, gint64 lead) {
    for (int kind = 0; kind < TRACKS; kind++) {
        const Track *track = &film->tracks[kind];
        if (track->joined && track->is_fed && !track->ended &&
            track->whole - film->position < lead)
            return FALSE;
    }
    return TRUE;
}

static void check_supply(Film *film) {
    gboolean is_dry = !has(film, film->is_dry ? ENOUGH : DRY);
    if (film->playing && is_dry != film->is_dry) {
        film->is_dry = is_dry;
        hold(film);
    }
}

// Nothing comes for this track any more.
static void end_track(Film *film, TrackKind kind) {
    Track *track = &film->tracks[kind];
    if (film->number && track->seek == film->seek && !track->ended && !track->is_closed) {
        track->is_closed = track->is_fed;
        if (track->is_fed)
            say(film, kind == PICTURES ? VIDEO_END : SOUND_END, track->end);
        else if (kind == PICTURES)
            // The base waits for the first picture, but a seek can go behind the last one. The rest
            // is sound alone.
            say(film, READY, 0);
    }
    track->ended = TRUE;
}

// Where the page has been told that the film is.
static gint64 place(Film *film) {
    gint64 now = reached(film), end = G_MININT64;
    for (int kind = 0; kind < TRACKS; kind++) {
        const Track *track = &film->tracks[kind];
        if (track->joined && track->is_fed)
            end = MAX(end, track->ended || track->is_closed ? track->end : G_MAXINT64);
    }
    // The clock of the base goes on after the end.
    return film->told = MAX(film->told, end == G_MININT64 ? now : MIN(now, end));
}

// Nothing is missing before this time. Some files just go on later and do not say so before.
static void skip(Film *film, TrackKind kind, gint64 until) {
    Track *track = &film->tracks[kind];
    if (!track->is_fed || until <= track->end + DRY)
        return;
    if (kind == SOUND)
        say(film, SOUND_END, track->end);
    track->whole = track->end = until;
    check_supply(film);
}

// The answer is false for something that the base never says.
static gboolean hear(const guint8 *header) {
    guint32 word[2], length;
    guint64 time;
    memcpy(word, header, 8);
    memcpy(&time, header + 8, 8);
    memcpy(&length, header + 16, 4);
    guint32 kind = GUINT32_FROM_LE(word[1]);
    if (length || kind < CLOCK || (kind > REFUSED && kind != COUNTS) || kind == VIDEO_END)
        return FALSE;
    Film *film = door.film;
    if (!film || film->number != GUINT32_FROM_LE(word[0]))
        return TRUE; // about a film from before a seek
    if (kind == CLOCK || kind == HELD) {
        film->position = (gint64)GUINT64_FROM_LE(time);
        film->at = g_get_monotonic_time();
        film->runs = kind == CLOCK;
        if (film->runs)
            check_supply(film);
    } else if (kind == COUNTS) {
        guint32 shown = (guint32)(GUINT64_FROM_LE(time) >> 32);
        guint32 omitted = (guint32)GUINT64_FROM_LE(time);
        if (!film->reports || !shown)
            return FALSE;
        // The counts are absolute within one Start. Never add an old
        // pair or charge the page for pictures buffered across a seek.
        if (shown >= film->shown && omitted >= film->omitted) {
            film->total += (guint64)(shown - film->shown) + (omitted - film->omitted);
            film->dropped += omitted - film->omitted;
            film->shown = shown;
            film->omitted = omitted;
        }
    } else if (kind == DRAINED) {
        film->is_drained = TRUE;
    } else if (kind == FAILED || kind == REFUSED) {
        film->has_failed = TRUE;
    }
    g_cond_broadcast(&door.change);
    return TRUE;
}

static gboolean write_some(void) {
    Packet *first;
    while ((first = g_queue_peek_head(&door.out))) {
        ssize_t n = send(door.fd, first->bytes + first->sent, first->size - first->sent,
                         MSG_DONTWAIT | MSG_NOSIGNAL);
        if (n < 0)
            return errno == EAGAIN || errno == EINTR;
        first->sent += (gsize)n;
        if (first->sent < first->size)
            continue;
        door.waiting -= first->size;
        g_free(g_queue_pop_head(&door.out));
        g_cond_broadcast(&door.change);
    }
    return TRUE;
}

static gpointer carry(gpointer data) {
    guint8 header[HEADER];
    gsize used = 0;
    g_mutex_lock(&door.lock);
    while (door.fd >= 0) {
        struct pollfd files[] = {
            {door.fd, (short)(POLLIN | (g_queue_is_empty(&door.out) ? 0 : POLLOUT)), 0},
            {door.wake, POLLIN, 0}};
        g_mutex_unlock(&door.lock);
        int ready = poll(files, 2, -1);
        gboolean fine = ready > 0 || (ready < 0 && errno == EINTR);
        ssize_t n = 1;
        g_mutex_lock(&door.lock);
        if (files[1].revents & POLLIN) {
            eventfd_t count;
            eventfd_read(door.wake, &count);
        }
        while (fine && ready > 0 && (files[0].revents & ~POLLOUT)) {
            n = recv(door.fd, header + used, HEADER - used, MSG_DONTWAIT);
            if (n < 0 && errno == EINTR)
                continue;
            if (n <= 0)
                break;
            used += (gsize)n;
            if (used == HEADER) {
                used = 0;
                fine = hear(header);
            }
        }
        if (!n || (n < 0 && errno != EAGAIN) || !fine || !write_some()) {
            lose();
            break;
        }
    }
    g_mutex_unlock(&door.lock);
    return data;
}

static gboolean open_door(void) {
    if (door.fd >= 0)
        return TRUE;
    struct sockaddr_un place = {.sun_family = AF_UNIX};
    const char *path = g_getenv("LUMO_MOVIE");
    if (!path || g_strlcpy(place.sun_path, path, sizeof place.sun_path) >= sizeof place.sun_path)
        return FALSE;
    if (door.wake < 0)
        door.wake = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
    door.fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (door.wake < 0 || door.fd < 0 ||
        connect(door.fd, (struct sockaddr *)&place, sizeof place) < 0) {
        lose();
        return FALSE;
    }
    GThread *thread = g_thread_try_new("film", carry, NULL, NULL);
    if (!thread) {
        lose();
        return FALSE;
    }
    g_thread_unref(thread);
    return TRUE;
}

// A film that had no picture would have none after a jump in it either. The base saves the viewer
// that wait. It knows the film by the number with which it began. Another code gets its own try.
static void tell_code(Film *film) {
    if (!film->first || film->code != film->told_code)
        film->first = film->number;
    film->told_code = film->code;
    say(film, SHAPE, (gint64)film->first << 32 | film->code);
}

static void start(Film *film, guint seek, gint64 origin) {
    if (door.film && door.film != film)
        door.film->has_failed = TRUE;
    film->seek = seek;
    film->number = 0;
    if (!open_door()) {
        film->has_failed = TRUE;
        return;
    }
    door.film = film;
    clear_queue();
    door.number = door.number == G_MAXUINT32 ? 1 : door.number + 1;
    film->number = door.number;
    film->position = film->told = origin;
    film->runs = film->is_dry = film->is_drained = film->has_failed = film->is_held = FALSE;
    film->told_shape = 0;
    // Discard unplayed packets even for the legacy clock estimate.
    film->pictures -= film->ahead->len;
    film->ahead_size = 0;
    g_array_set_size(film->ahead, 0);
    for (int kind = 0; kind < TRACKS; kind++) {
        film->tracks[kind].is_fed = film->tracks[kind].repeats = FALSE;
        film->tracks[kind].is_closed = FALSE;
        film->tracks[kind].last = film->tracks[kind].end = film->tracks[kind].whole = origin;
    }
    say(film, START, origin);
    film->shown = film->omitted = 0;
    if (film->reports)
        say(film, COUNTS, 0);
    hold(film);
    // The sound can be here first. Then this is the code of the last film or H.264, and the right
    // one follows before the first picture.
    if (film->tracks[PICTURES].joined && !film->tracks[PICTURES].ended)
        tell_code(film);
    film->told_code = film->code;
    g_cond_broadcast(&door.change);
}

static void forget_shown(Film *film) {
    for (guint i = 0; i < film->ahead->len;) {
        Ahead *picture = &g_array_index(film->ahead, Ahead, i);
        if (picture->pts <= film->position) {
            film->ahead_size -= picture->size;
            g_array_remove_index_fast(film->ahead, i);
        } else {
            i++;
        }
    }
}

static gboolean has_room(Film *film, TrackKind kind, const Packet *packet, gint64 pts) {
    if (door.waiting && door.waiting + packet->size > MOST_PICTURE + MOST_SOUND)
        return FALSE;
    if (kind == SOUND)
        return pts - film->position <= SOUND_LEAD;
    forget_shown(film);
    // What is there counts, and not the next one. That can be far ahead of the others and still has
    // to come first, because they need it.
    guint count = film->ahead->len;
    gboolean in_time = film->tracks[PICTURES].last - film->position >= PICTURE_LEAD;
    return !(in_time && count >= FEW_PICTURES) &&
           !(film->ahead_size >= ENOUGH_BYTES && count >= FEW_LARGE_PICTURES);
}

// Add a picture to such a number. Another quality has other sizes at the same times.
static guint64 mark(guint64 before, const Times *times, gsize size) {
    const guint64 prime = 0x100000001b3;
    guint64 sum = times->is_key ? 0xcbf29ce484222325 : before;
    sum = (sum ^ (guint64)times->pts) * prime;
    return (sum ^ (sum >> 32) ^ size) * prime;
}

// Whether the base has this already, after a flush without a seek. Such pictures begin with a key
// frame. If the same ones have come again up to the last that the base has, the next goes on from
// there. If the page has replaced some of them, the next builds on pictures that the base never got.
// Then only a later key frame helps.
static gboolean is_repeated(Track *track, TrackKind kind, const Times *times, gsize size) {
    if (!track->repeats)
        return FALSE;
    if (kind == SOUND) {
        track->repeats = times->pts + MS < track->end;
    } else {
        track->repeats = track->again != track->sent &&
                         (!times->is_key || times->pts <= track->last);
        track->again = mark(track->again, times, size);
    }
    return track->repeats;
}

GstFlowReturn film_put(Film *film, TrackKind kind, Packet *packet, const Times *times) {
    Track *track = &film->tracks[kind];
    GstFlowReturn flow = GST_FLOW_OK;
    g_mutex_lock(&door.lock);
    for (;; g_cond_wait(&door.change, &door.lock)) {
        if (track->flushing) {
            flow = GST_FLOW_FLUSHING;
            break;
        }
        if (track->seek > film->seek) {
            // One that only loads ahead must not take the decoder from the one that plays. A page
            // can leave a broken one as it is, and nothing else would tell that it is over.
            if (door.film && door.film != film && door.film->playing && !door.film->has_failed)
                continue;
            start(film, track->seek, times->origin);
        } else if (kind == PICTURES && track->is_closed && track->seek == film->seek &&
                   !film->has_failed) {
            // The page has added pictures after the last one, or put others in its place. The film
            // begins again where it is, as after a jump to there, but only for the base.
            start(film, film->seek, place(film));
        }
        if (film->has_failed) {
            flow = GST_FLOW_ERROR;
            break;
        }
        if (track->seek < film->seek) {
            flow = GST_FLOW_CUSTOM_SUCCESS;
            break;
        }
        if (is_repeated(track, kind, times, packet->size))
            break;
        if (kind == SOUND)
            skip(film, kind, times->pts);
        if (!has_room(film, kind, packet, times->pts))
            continue;
        if (kind == PICTURES) {
            if (film->code != film->told_code) {
                // The decoder is open for one code. A film that changes it has to begin again.
                if (track->is_fed) {
                    film->has_failed = TRUE;
                    flow = GST_FLOW_ERROR;
                    break;
                }
                tell_code(film);
            }
            if (film->shape && film->shape != film->told_shape)
                say(film, SHAPE, film->told_shape = film->shape);
            Ahead picture = {times->pts, packet->size};
            g_array_append_val(film->ahead, picture);
            film->ahead_size += packet->size;
            film->pictures++;
            track->sent = mark(track->sent, times, packet->size);
        }
        send_packet(film->number, kind == PICTURES ? PICTURE : SAMPLES, times->pts, packet);
        packet = NULL;
        track->is_fed = TRUE;
        track->is_closed = FALSE;
        // A picture can come before others that are shown earlier. They are all there when the
        // next one goes further.
        if (kind == PICTURES && times->pts > track->last)
            track->whole = track->end;
        track->last = MAX(track->last, times->pts);
        track->end = MAX(track->end, times->end);
        if (kind == SOUND)
            track->whole = track->end;
        check_supply(film);
        break;
    }
    g_mutex_unlock(&door.lock);
    g_free(packet);
    return flow;
}

void film_fail(Film *film) {
    g_mutex_lock(&door.lock);
    film->has_failed = TRUE;
    g_cond_broadcast(&door.change);
    g_mutex_unlock(&door.lock);
}

void film_gap(Film *film, TrackKind kind, gint64 end) {
    g_mutex_lock(&door.lock);
    if (film->number && film->tracks[kind].seek == film->seek)
        skip(film, kind, end);
    g_mutex_unlock(&door.lock);
}

GstFlowReturn film_end(Film *film, TrackKind kind) {
    Track *track = &film->tracks[kind];
    GstFlowReturn flow = GST_FLOW_OK;
    g_mutex_lock(&door.lock);
    end_track(film, kind);
    if (film->number)
        check_supply(film);
    const guint32 number = film->number;
    const guint seek = track->seek;
    if (number && seek == film->seek && track->is_fed) {
        for (;;) {
            // A complete flush can happen before this waiter gets the lock
            // again. Never let an old EOS consume the next stream's reply.
            // The end of the sound stays when only the pictures begin again.
            if (track->flushing || !track->ended || track->seek != seek || film->seek != seek ||
                (kind == PICTURES && film->number != number)) {
                flow = GST_FLOW_FLUSHING;
                break;
            }
            if (film->has_failed) {
                flow = GST_FLOW_ERROR;
                break;
            }
            gboolean over = kind == PICTURES ? film->is_drained : reached(film) >= track->end;
            if (over && film->playing)
                break;
            // The time between two reports passes without a message.
            g_cond_wait_until(&door.change, &door.lock, g_get_monotonic_time() + BETWEEN);
        }
    }
    if (track->flushing)
        flow = GST_FLOW_FLUSHING;
    g_mutex_unlock(&door.lock);
    return flow;
}

void film_stream(Film *film, TrackKind kind) {
    g_mutex_lock(&door.lock);
    film->tracks[kind].seek = MAX(film->tracks[kind].seek, film->seek);
    film->tracks[kind].ended = FALSE;
    g_mutex_unlock(&door.lock);
}

void film_pictures_are(Film *film, int code, guint width, guint height) {
    g_mutex_lock(&door.lock);
    film->code = code;
    film->shape = width && height && width <= G_MAXINT16 && height <= G_MAXUINT16
                      ? width << 16 | height : 0;
    g_mutex_unlock(&door.lock);
}

void film_flush(Film *film, TrackKind kind) {
    g_mutex_lock(&door.lock);
    film->tracks[kind].flushing = TRUE;
    // Keep the picture until the new place is there. The pipeline plays again after that.
    film->playing = FALSE;
    hold(film);
    g_cond_broadcast(&door.change);
    g_mutex_unlock(&door.lock);
}

void film_flushed(Film *film, TrackKind kind, gboolean seeks) {
    g_mutex_lock(&door.lock);
    Track *track = &film->tracks[kind];
    track->flushing = track->ended = FALSE;
    // Each seek flushes both tracks, and the first one to deliver begins it in the base.
    // Counting per track would lose a track for good if it ever missed a flush.
    if (seeks)
        track->seek = track->seek < film->seek ? film->seek : film->seek + 1;
    else
        track->repeats = track->is_fed;
    track->again = 0;
    g_mutex_unlock(&door.lock);
}

void film_play(Film *film, gboolean playing) {
    g_mutex_lock(&door.lock);
    film->playing = playing;
    if (film->number) {
        // What arrived during a pause may be enough now, and nothing else would tell.
        check_supply(film);
        hold(film);
    }
    g_cond_broadcast(&door.change);
    g_mutex_unlock(&door.lock);
}

gboolean film_position(Film *film, gint64 *position) {
    g_mutex_lock(&door.lock);
    gboolean known = film->number != 0;
    for (int kind = 0; kind < TRACKS; kind++)
        if (film->tracks[kind].joined && film->tracks[kind].seek > film->seek)
            known = FALSE;
    if (known)
        *position = place(film);
    g_mutex_unlock(&door.lock);
    return known;
}

gboolean film_pictures(Film *film, guint64 *total, guint64 *dropped) {
    g_mutex_lock(&door.lock);
    gboolean measured = film->total != 0;
    if (film->reports) {
        *total = film->total;
        *dropped = film->dropped;
    } else {
        forget_shown(film);
        *total = film->pictures - film->ahead->len;
    }
    g_mutex_unlock(&door.lock);
    return measured;
}

static GQuark film_of(void) { return g_quark_from_static_string("lumo-film"); }

Film *film_join(GstElement *sink, TrackKind kind) {
    GstObject *top = gst_object_ref(GST_OBJECT(sink)), *parent;
    while (!GST_IS_PIPELINE(top) && (parent = gst_object_get_parent(top))) {
        gst_object_unref(top);
        top = parent;
    }
    g_mutex_lock(&door.lock);
    Film *film = g_object_get_qdata(G_OBJECT(top), film_of());
    if (!film) {
        film = g_new0(Film, 1);
        film->ahead = g_array_new(FALSE, FALSE, sizeof(Ahead));
        film->reports = base_offers("video-counts");
        film->pipeline = g_object_ref(G_OBJECT(top));
        g_object_set_qdata(film->pipeline, film_of(), film);
    }
    film->tracks[kind] = (Track){.joined = TRUE, .seek = MAX(film->seek, 1)};
    g_mutex_unlock(&door.lock);
    gst_object_unref(top);
    return film;
}

void film_leave(Film *film, TrackKind kind) {
    GObject *pipeline = NULL;
    g_mutex_lock(&door.lock);
    film->tracks[kind].joined = FALSE;
    if (film->tracks[PICTURES].joined || film->tracks[SOUND].joined) {
        if (kind == SOUND)
            end_track(film, kind);
        if (film->number)
            check_supply(film);
    } else {
        if (door.film == film) {
            if (door.fd >= 0)
                clear_queue();
            say(film, STOP, 0);
            door.film = NULL;
            g_cond_broadcast(&door.change);
        }
        pipeline = film->pipeline;
        g_object_set_qdata(pipeline, film_of(), NULL);
        g_array_free(film->ahead, TRUE);
        g_free(film);
    }
    g_mutex_unlock(&door.lock);
    g_clear_object(&pipeline);
}
