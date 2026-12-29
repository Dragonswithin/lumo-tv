// SPDX-License-Identifier: GPL-2.0-or-later
// Exercise the hand-off after chroot without mounting anything, using
// a driver or executing an external program. See test-build.sh rights.
#define main unused_launcher
#include "boot.c"
#undef main
#include <assert.h>
#include <string.h>

enum ending { NORMAL, CANCEL, LOST };
struct pair { pid_t holder, child; };
static int ready, finish, producer, lease;
static enum ending ending;

// This is the point just before loading the renderer. Report from
// inside the child, then stand in for a draw or an unresponsive one.
int constrain(int online) {
    int signal;
    struct rlimit limit;
    assert(!online);
    assert(fcntl(lease, F_GETFD) == -1 && errno == EBADF);
    assert(fcntl(producer, F_GETFD) == -1 && errno == EBADF);
    assert(getrlimit(RLIMIT_CORE, &limit) == 0 && !limit.rlim_cur && !limit.rlim_max);
    assert(getrlimit(RLIMIT_NOFILE, &limit) == 0 && limit.rlim_cur == 96 && limit.rlim_max == 96);
    assert(prctl(PR_GET_PDEATHSIG, &signal) == 0 && signal == SIGKILL);
    assert(getuid() == 26186 && geteuid() == 26186);
    assert(kill(getppid(), 0) == -1 && errno == EPERM);
    struct pair ids = {getppid(), getpid()};
    assert(write(ready, &ids, sizeof ids) == sizeof ids);
    if (ending == CANCEL)
        raise(SIGSTOP);
    char byte;
    assert(read(finish, &byte, 1) == 1);
    _exit(7);
}

static void inspect(pid_t pid, bool holder, bool stopped) {
    char path[64];
    snprintf(path, sizeof path, "/proc/%d/status", pid);
    for (int i = 0; i < 200; ++i) {
        FILE *status = fopen(path, "r");
        assert(status);
        char line[1024];
        unsigned found = 0;
        bool waiting = false;
        while (fgets(line, sizeof line, status)) {
            unsigned long long cap;
            unsigned a, b, c, d;
            if (sscanf(line, "Uid: %u %u %u %u", &a, &b, &c, &d) == 4) {
                assert(a == (holder ? 26188 : 26186) && a == c);
                assert(b == 26186 && b == d);
                ++found;
            } else if (sscanf(line, "Gid: %u %u %u %u", &a, &b, &c, &d) == 4) {
                assert(a == (holder ? 26188 : 0) && a == b && a == c && a == d);
                ++found;
            } else if (!strncmp(line, "Groups:", 7)) {
                assert(strspn(line + 7, " \t\n") == strlen(line + 7));
                ++found;
            } else if (sscanf(line, "CapEff: %llx", &cap) == 1 ||
                       sscanf(line, "CapPrm: %llx", &cap) == 1 ||
                       sscanf(line, "CapInh: %llx", &cap) == 1) {
                assert(cap == 0);
                ++found;
            } else if (sscanf(line, "NoNewPrivs: %u", &a) == 1) {
                assert(a == 1);
                ++found;
            } else if (!strncmp(line, "State:\tT", 8))
                waiting = true;
        }
        assert(!ferror(status));
        fclose(status);
        assert(found == 7);
        if (!stopped || waiting)
            return;
        usleep(5000);
    }
    assert(!"renderer did not stop");
}

static void reaped(pid_t pid, int code) {
    int status;
    assert(waitpid(pid, &status, 0) == pid);
    assert(WIFEXITED(status) && WEXITSTATUS(status) == code);
}

static void check(enum ending how) {
    int report[2], release[2], stop[2];
    assert(pipe(report) == 0 && pipe(release) == 0 && pipe(stop) == 0);
    pid_t owner = fork();
    assert(owner >= 0);
    if (!owner) {
        close(report[0]);
        close(release[1]);
        close(stop[1]);
        pid_t self = getpid();
        pid_t holder = fork();
        assert(holder >= 0);
        if (!holder) {
            close(stop[0]);
            ready = report[1];
            finish = release[0];
            ending = how;
            lease = open(".", O_DIRECTORY | O_RDONLY);
            producer = open("renderer", O_DIRECTORY | O_RDONLY);
            assert(flock(lease, LOCK_SH | LOCK_NB) == 0);
            assert(acquire(producer) == 0);
            _exit(render(self, producer, lease));
        }
        close(report[1]);
        close(release[0]);
        if (how == LOST) {
            char byte;
            assert(read(stop[0], &byte, 1) == 1);
        } else {
            reaped(holder, how == NORMAL ? 7 : 35);
        }
        _exit(0);
    }
    close(report[1]);
    close(release[0]);
    close(stop[0]);
    struct pair ids;
    assert(read(report[0], &ids, sizeof ids) == sizeof ids);
    close(report[0]);
    assert(ids.holder > 1 && ids.child > 1);
    inspect(ids.holder, true, false);
    inspect(ids.child, false, how == CANCEL);
    int a = open(".", O_DIRECTORY | O_RDONLY);
    int b = open("renderer", O_DIRECTORY | O_RDONLY);
    assert(flock(a, LOCK_EX | LOCK_NB) == -1 && errno == EWOULDBLOCK);
    assert(flock(b, LOCK_EX | LOCK_NB) == -1 && errno == EWOULDBLOCK);
    if (how == NORMAL)
        assert(write(release[1], "x", 1) == 1);
    if (how == CANCEL)
        assert(kill(ids.holder, SIGTERM) == 0);
    if (how == LOST)
        assert(write(stop[1], "x", 1) == 1);
    reaped(owner, 0);
    if (how == LOST)
        reaped(ids.holder, 35);
    assert(waitpid(-1, NULL, WNOHANG) == -1 && errno == ECHILD);
    assert(flock(a, LOCK_EX | LOCK_NB) == 0);
    assert(flock(b, LOCK_EX | LOCK_NB) == 0);
    close(a);
    close(b);
    close(release[1]);
    close(stop[1]);
}

int main(void) {
    assert(getpid() == 1 && getuid() == 0);
    assert(mkdir("renderer", 0700) == 0);
    pid_t wrong = fork();
    assert(wrong >= 0);
    if (!wrong)
        _exit(render(-1, -1, -1));
    reaped(wrong, 36);
    check(NORMAL);
    check(CANCEL);
    check(LOST);
    return 0;
}
