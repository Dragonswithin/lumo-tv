/* SPDX-License-Identifier: GPL-2.0-or-later
 * lumo-bridge: calls the TV's settings service for Lumo's manager.
 *
 * Only the TV's own library knows the way there, and that library needs the
 * TV's C library. This program is all that has to do with either of them. The
 * manager (home/service/src/bridge.rs) starts it and holds the other ends of
 * its two connections. Numbers are little-endian.
 *
 * Standard input is a pair of datagram sockets, for what the TV says unasked:
 *   'E' text                 an event, as the library hands it over
 *   'P' number (4) missed (1)   the TV asks for a sign of life. If `missed` is
 *                            not 0, events were lost since the last question.
 *   'A' number (4)           the TV has taken the answer to this question
 * The manager sends the number back, and only then the TV gets its answer. The
 * first question has the number STARTED and comes from this program itself.
 * Its answer tells the TV that the manager is ready. A question waits here while
 * a call is open, because an answer to the TV is a change, and the library can only
 * make one at a time.
 *
 * Standard output is a stream socket, for one call at a time:
 *   'G' or 'S' (1) length of the path (1) length of the value (4) path value
 *   result (1) status (4) length of the value (4) value
 * 'G' reads and 'S' changes a value. A result other than 0 means that the call
 * itself has failed, and then the status says nothing about the TV. The library
 * also prints to standard output, sometimes with values of the TV, so
 * keep_calls() moves the socket away first.
 *
 * The end of the stream, or anything unexpected on it, ends this program. The
 * manager then has to end as well. Nothing here is ever written to a log.
 */
#include "tv.h"
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <unistd.h>

enum { NOTICES = STDIN_FILENO, STARTED = -1 };
enum { HEAD = 6, ANSWER = 9, VALUE_LIMIT = 8192, REPLY_LIMIT = 65536 };
/* No status of the TV. The library leaves it there if it has not even asked. */
enum { UNASKED = INT_MIN };
static int calls = -1;
/* From the library's thread to the main one, which alone may make calls. */
static int questions[2] = {-1, -1};
static int missed;

static void put(unsigned char *to, uint32_t number) {
    for (int i = 0; i < 4; ++i) to[i] = (unsigned char)(number >> 8 * i);
}

static uint32_t get(const unsigned char *from) {
    uint32_t number = 0;
    for (int i = 0; i < 4; ++i) number |= (uint32_t)from[i] << 8 * i;
    return number;
}

/* The number in the TV's question for a sign of life, or -1. */
static int number(const char *text) {
    const char *at = strstr(text, "\"VALUE\"");
    if (!at) return -1;
    at += 7;
    at += strspn(at, " \t:");
    if (*at < '0' || *at > '9') return -1;
    long long value = 0;
    for (; *at >= '0' && *at <= '9' && value <= INT_MAX; ++at) value = value * 10 + (*at - '0');
    return value <= INT_MAX ? (int)value : -1;
}

/* Runs on the library's threads and must never wait. */
static void notice(unsigned type, const char *text, unsigned size) {
    size = text ? (unsigned)strnlen(text, size) : 0;
    if (type == TV_ALIVE) {
        char question[256];
        if (size >= sizeof(question)) return;
        memcpy(question, text, size);
        question[size] = 0;
        int value = number(question);
        /* Without an answer the TV asks again, and later starts anew. */
        if (value >= 0) send(questions[1], &value, sizeof(value), MSG_DONTWAIT | MSG_NOSIGNAL);
        return;
    }
    struct iovec parts[2] = {{(void *)"E", 1}, {(void *)text, size}};
    struct msghdr message = {.msg_iov = parts, .msg_iovlen = 2};
    if (!size) return;
    if (size > VALUE_LIMIT ||
        sendmsg(NOTICES, &message, MSG_DONTWAIT | MSG_NOSIGNAL) != (ssize_t)size + 1)
        __atomic_store_n(&missed, 1, __ATOMIC_RELAXED);
}

static int keep_calls(void) {
    int nowhere = open("/dev/null", O_WRONLY | O_CLOEXEC);
    calls = dup(STDOUT_FILENO);
    return calls >= 0 && !ioctl(calls, FIOCLEX) && nowhere >= 0 &&
           dup2(nowhere, STDOUT_FILENO) == STDOUT_FILENO && !close(nowhere);
}

/* The manager may take its time. */
static int tell(const unsigned char *text, size_t size) {
    ssize_t sent;
    do sent = send(NOTICES, text, size, MSG_NOSIGNAL);
    while (sent < 0 && errno == EINTR);
    return sent == (ssize_t)size;
}

static int ask(int value) {
    unsigned char question[6] = {'P'};
    put(question + 1, (uint32_t)value);
    question[5] = (unsigned char)__atomic_exchange_n(&missed, 0, __ATOMIC_RELAXED);
    return tell(question, sizeof(question));
}

/* The manager has answered a question, so the TV gets its sign of life. */
static int answer(void) {
    unsigned char echo[5], taken[5] = {'A'};
    if (recv(NOTICES, echo, sizeof(echo), MSG_DONTWAIT) != 4) return 0;
    int value = (int)get(echo), start = value == STARTED;
    const char *name = start ? "server/ready" : "system/pong";
    char body[64], *detail = NULL;
    int length = snprintf(body, sizeof(body), "{\"TYPE\":\"T_VALUE_V1\",\"VALUE\":%d}",
                          start ? 1 : value);
    int status = -1, size = 0;
    int rc = Dsl_REST_Set(name, (int)strlen(name), body, length, &status, &detail, &size);
    if ((rc && rc != TV_PASSED_ON) || status) return 0;
    put(taken + 1, (uint32_t)value);
    return tell(taken, sizeof(taken));
}

static int take(void *to, size_t size) {
    return !size || recv(calls, to, size, MSG_WAITALL) == (ssize_t)size;
}

/* The manager has its paths from its own tables. The library is old and
 * closed, so this side checks the letters all the same. */
static int plain(const char *path, size_t length) {
    static const char letters[] =
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_/?=";
    return length && strspn(path, letters) == length;
}

static int call(void) {
    static unsigned char head[HEAD], reply[ANSWER + REPLY_LIMIT];
    static char path[256], value[VALUE_LIMIT + 1];
    if (!take(head, HEAD)) return 0;
    size_t length = head[1], given = get(head + 2);
    if (given > VALUE_LIMIT || !take(path, length) || !take(value, given)) return 0;
    path[length] = value[given] = 0;
    if (!plain(path, length)) return 0;

    int status = UNASKED, rc, size = 0;
    char *found = NULL, *detail = NULL;
    size_t count = 0;
    if (head[0] == 'G')
        rc = Dsl_REST_Get(path, length, "", 0, &status, &found, &count);
    else if (head[0] == 'S')
        rc = Dsl_REST_Set(path, (int)length, value, (int)given, &status, &detail, &size);
    else
        return 0;
    /* A status other than 0 is the TV's own reason, whatever the call says. */
    int failed = status == UNASKED || (rc && !status && !(rc == TV_PASSED_ON && head[0] == 'S'));
    size_t used = 0;
    if (head[0] == 'G' && !failed && !status) {
        if (found && count && !found[count - 1]) --count;
        failed = !found || !count || count > REPLY_LIMIT;
        /* The library uses its own copy again for the next call. */
        if (!failed) memcpy(reply + ANSWER, found, used = count);
    }
    reply[0] = (unsigned char)failed;
    put(reply + 1, (uint32_t)status);
    put(reply + 5, (uint32_t)used);
    for (size_t done = 0; done < ANSWER + used;) {
        ssize_t sent = send(calls, reply + done, ANSWER + used - done, MSG_NOSIGNAL);
        if (sent < 0 && errno != EINTR) return 0;
        if (sent > 0) done += (size_t)sent;
    }
    return 1;
}

int main(void) {
    pid_t manager = getppid();
    if (prctl(PR_SET_PDEATHSIG, SIGTERM, 0, 0, 0) || getppid() != manager) return 1;
    if (socketpair(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0, questions) || !keep_calls()) return 2;
    if (Dsl_REST_Init(0, 0)) return 3;
    if (Dsl_REST_SetNotifyFunc(notice, 0) || Dsl_REST_SetNotifyFunc(notice, 1)) return 4;
    if (!ask(STARTED)) return 5;
    struct pollfd sources[] = {
        {.fd = questions[0], .events = POLLIN},
        {.fd = NOTICES, .events = POLLIN},
        {.fd = calls, .events = POLLIN},
    };
    for (;;) {
        if (poll(sources, 3, -1) < 0) {
            if (errno == EINTR) continue;
            return 6;
        }
        int value;
        if (sources[0].revents && (recv(questions[0], &value, sizeof(value), MSG_DONTWAIT) !=
                                       sizeof(value) || !ask(value))) return 7;
        if (sources[1].revents && !answer()) return 8;
        if (sources[2].revents && !call()) return 9;
    }
}
