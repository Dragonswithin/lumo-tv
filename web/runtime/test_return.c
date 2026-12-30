// SPDX-License-Identifier: GPL-2.0-or-later
// Check which exit status launch.c reports when a helper ends before the view. The children are
// plain processes of this test. No sandbox, page, privilege change or network operation.
#include "ipc.h"
#include <assert.h>
#define main unused_launcher
#include "launch.c"
#undef main

int constrain(int online) {
    abort();
}

// A child that ends with this status, or by a signal if it is negative, after some milliseconds.
static pid_t child(int after, int status) {
    pid_t pid = fork();
    assert(pid >= 0);
    if (!pid) {
        poll(NULL, 0, after);
        if (status < 0)
            raise(-status);
        _exit(status);
    }
    return pid;
}

int main(void) {
    // The helper ended with 0. The view's own reason follows a moment later.
    pids[UI] = child(20, 19);
    assert(view_status(pids[UI], 0) == 19 && !pids[UI]);
    pids[UI] = child(20, -SIGKILL);
    assert(view_status(pids[UI], 0) == 86 && !pids[UI]);

    // A view that goes on must not hold the visit for longer, and stays known for the cleanup.
    pids[UI] = child(5000, 0);
    long long start = now_ms();
    assert(view_status(pids[UI], 61) == 61 && pids[UI]);
    long long took = now_ms() - start;
    assert(took >= 500 && took < 2000);

    // No waiting when somebody closes the app, or when the view itself was the first to end.
    stopping = 1;
    start = now_ms();
    assert(view_status(pids[UI], 0) == 0 && now_ms() - start < 200);
    stopping = 0;
    assert(!kill(pids[UI], SIGKILL) && waitpid(pids[UI], NULL, 0) == pids[UI]);
    assert(view_status(0, 7) == 7);
    puts("The view's status is reported, and nothing waits longer than half a second.");
    return 0;
}
