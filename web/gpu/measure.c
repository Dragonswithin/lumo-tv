// SPDX-License-Identifier: GPL-2.0-or-later
// ARM measurement only. Run beside the offscreen boot and renderer.
// A real window sends slot numbers instead of simple completion bytes.
// Refuse it and never acknowledge a display exchange.
#define _GNU_SOURCE
#include "compositor.h"
#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static int peer;
static unsigned char bytes[WIDTH * HEIGHT * 4];

static uint64_t now(void) {
    struct timespec t;
    if (clock_gettime(CLOCK_MONOTONIC, &t))
        exit(3);
    return t.tv_sec * 1000000ull + t.tv_nsec / 1000;
}

static void send_all(const void *data, size_t n) {
    const unsigned char *p = data;
    while (n) {
        ssize_t sent = send(peer, p, n, MSG_NOSIGNAL);
        if (sent < 0 && errno == EINTR)
            continue;
        if (sent <= 0)
            exit(4);
        n -= sent;
        p += sent;
    }
}

static void expect(char c) {
    char reply;
    if (read(peer, &reply, 1) != 1 || reply != c)
        exit(5);
}

static void step(const char *name, enum operation op, struct rect rect, int a, int b, size_t n) {
    const struct command c = {{'L', 'G', 'P', '1'}, op, rect, a, b};
    uint64_t start = now();
    send_all(&c, sizeof c);
    send_all(bytes, n);
    expect('K');
    if (name)
        printf("%s %llu\n", name, (unsigned long long)(now() - start));
}

int main(void) {
    alarm(60);
    int fds[2];
    if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, fds))
        return 1;
    pid_t child = fork();
    if (child < 0)
        return 2;
    if (!child) {
        if (dup2(fds[1], 0) < 0 || dup2(fds[1], 1) < 0)
            _exit(7);
        execl("./boot", "boot", NULL);
        _exit(8);
    }
    close(fds[1]);
    peer = fds[0];
    expect('R');
    const struct rect page = {0, 0, WIDTH, HEIGHT};
    // The controller makes page pixels opaque before uploading them.
    for (unsigned i = 0; i < sizeof bytes; ++i)
        bytes[i] = i % 4 == 3 ? 255 : (i * 17) ^ (i >> 3);
    step("page", UPLOAD, page, 0, 0, sizeof bytes);
    step("first", DRAW, page, 0, 0, 0);
    for (int pass = 0; pass < 6; ++pass) {
        struct rect shelf = {136, 384, 1696, 448};
        step("patch", pass % 2 ? FADE : SCROLL, shelf, pass % 2 ? 0 : 940, 0,
             shelf.w * shelf.h * 4);
        for (int frame = 1; frame <= 8; ++frame)
            step(pass % 2 ? "fade" : "scroll", DRAW, page, frame * ONE / 9, 0, 0);
        step("finish", FINISH, page, 0, 0, 0);
    }
    // Scale each frame to 1080p. Include socket transfer, texture upload,
    // Y'CbCr conversion, draw, glFinish and the completion reply.
    for (unsigned i = 3; i < sizeof bytes; i += 4)
        bytes[i] = (i * 17) ^ (i >> 3);
    for (int i = 0; i < 3; i++) {
        int w = (int[]){640, 1280, 1920}[i], h = (int[]){360, 720, 1080}[i];
        for (int frame = 0; frame < 25; frame++) {
            bytes[frame * 32] ^= 127;
            step(frame ? (const char *[]){"sd", "hd", "full"}[i] : "resize",
                 I420_709, page, w, h, w * h * 3 / 2);
        }
    }
    close(peer);
    int status;
    return waitpid(child, &status, 0) == child && WIFEXITED(status) && !WEXITSTATUS(status) ? 0 : 6;
}
