// SPDX-License-Identifier: GPL-2.0-or-later
// Offline guest only. Base's sole writer prefixes the fixed clock sample
// with 0xff, which cannot be a command or a valid UTF-8 byte. No socket,
// identifier, position or phase comes from the page. This code runs on
// the same GLib thread as accept, dispatch and close.
#pragma once

static gboolean media_clock_byte(guint8 byte) {
    static guint8 packet[32];
    static guint next;
    if (!next) {
        if (byte != 0xff)
            return FALSE;
        next = 1;
        return TRUE;
    }
    packet[next - 1] = byte;
    if (++next <= sizeof packet)
        return TRUE;
    next = 0;
    guint32 phase = mr_u32(packet + 20);
    if (memcmp(packet, "LCK1", 4) || !mr_u32(packet + 4) ||
        mr_u32(packet + 4) >= mr_u32(packet + 8) ||
        mr_u32(packet + 8) >= mr_u32(packet + 12) ||
        !mr_u32(packet + 16) || phase < 1 || phase > 3 ||
        mr_u64(packet + 24) > G_MAXUINT64 / 1000) {
        mr_fail();
        return TRUE;
    }
    const struct mr_reader *route = &mr_tracks[1];
    if (route->fd < 0 || (route->state != MR_RUN && route->state != MR_ENDED) ||
        route->pipeline != mr_u32(packet + 4) || route->track != mr_u32(packet + 8) ||
        route->segment != mr_u32(packet + 12))
        return TRUE;
    ssize_t n;
    do {
        n = send(route->fd, packet, sizeof packet, MSG_DONTWAIT | MSG_NOSIGNAL);
    } while (n < 0 && errno == EINTR);
    // Never wait for a clock consumer at the expense of Exit. A missed
    // whole sample can be replaced. A partial stream record cannot.
    if (n != (ssize_t)sizeof packet &&
        !(n < 0 && (errno == EWOULDBLOCK || errno == EAGAIN ||
                    (route->state == MR_ENDED && (errno == EPIPE || errno == ECONNRESET)))))
        mr_fail();
    return TRUE;
}
