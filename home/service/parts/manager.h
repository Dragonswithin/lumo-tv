/* SPDX-License-Identifier: GPL-2.0-or-later
 * How each of Lumo's small programs (bridge.c, color.c and window.c) ends with
 * the manager that has started it.
 *
 * A library of the TV may wait without an end, so a program cannot rely on
 * noticing that its connection is closed. Linux can send it a signal instead,
 * but only if the manager ends after the program has asked for that. If the
 * manager was faster, its end of the connection is closed by now, because Linux
 * closes the files of a program before it tells anyone about the end. So one of
 * the two always works, in this order.
 */
#ifndef LUMO_MANAGER_H
#define LUMO_MANAGER_H

#include <poll.h>
#include <sys/prctl.h>

/* From now on the manager's end brings the signal `ending`. Returns 0 if there is
 * no manager any more. Only the manager may hold the other end of `connection`,
 * and it has to be a stream. A pair of datagram sockets does not show the end. */
static int has_manager(int connection, int ending) {
    struct pollfd other = {.fd = connection};
    return !prctl(PR_SET_PDEATHSIG, ending, 0, 0, 0) && !poll(&other, 1, 0);
}

#endif
