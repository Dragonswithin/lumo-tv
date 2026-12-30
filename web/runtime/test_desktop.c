// SPDX-License-Identifier: GPL-2.0-or-later
// Check the final Bubblewrap arguments in a disposable child. No mount,
// privilege change, page, network operation or desktop session.
#include "ipc.h"
#include <assert.h>

static int child_role;
static int inspect(const char *exe, char *const args[], char *const env[]);
#define execve inspect
#define main unused_launcher
#include "launch.c"
#undef main
#undef execve

int constrain(int online) {
    abort();
}

static int inspect(const char *exe, char *const args[], char *const env[]) {
    assert(!env[0] && !strcmp(args[0], exe));
    int profile = 0, downloads = 0, cookies = 0, resolver = 0, certs = 0, offline = 0;
    for (int i = 0; args[i]; i++) {
        if (!strcmp(args[i], "--bind")) {
            const char *source = args[++i];
            assert(!strcmp(source, args[++i]));
            if (!strcmp(source, "/profile"))
                profile++;
            else if (!strcmp(source, "/Downloads"))
                downloads++;
            else if (!strcmp(source, "/cookies"))
                cookies++;
            else
                abort();
        } else if (!strcmp(args[i], "--unshare-net")) {
            offline++;
        } else if (!strcmp(args[i], "/etc/resolv.conf")) {
            assert(!strcmp(args[i - 2], "--ro-bind") && !strcmp(args[i - 1], "/dns"));
            resolver++;
        } else if (!strcmp(args[i], "/etc/ssl/certs/ca-certificates.crt")) {
            assert(!strcmp(args[i - 2], "--ro-bind") &&
                   !strcmp(args[i - 1], ROOT "/ca-bundle.crt"));
            certs++;
        } else {
            assert(strcmp(args[i], "/profile") && strcmp(args[i], "/Downloads") &&
                   strcmp(args[i], "/cookies") && strcmp(args[i], "/data/desktop"));
        }
    }
    int online = networking && child_role == NET;
    assert(offline == !online && resolver == online && certs == online);
#ifdef LUMO_DESKTOP
    assert(profile == (child_role == UI) && downloads == (child_role == UI));
    assert(cookies == (child_role == NET));
#else
    assert(!profile && !downloads && !cookies);
#endif
    _exit(0);
}

#ifdef LUMO_DESKTOP
static void check_folder(const char *name, uid_t owner, int expected) {
    pid_t child = fork();
    assert(child >= 0);
    if (!child) {
        assert(freopen("/dev/null", "w", stderr));
        close(private_folder(AT_FDCWD, name, owner));
        _exit(0);
    }
    int status;
    assert(waitpid(child, &status, 0) == child && WIFEXITED(status) && WEXITSTATUS(status) == expected);
}

static void check_owners(void) {
    // This test runs inside a new temporary directory as the build user.
    assert(mkdir("user", 0700) == 0 && chmod("user", 0700) == 0);
    assert(symlink("user", "link") == 0);
    check_folder("link", getuid(), 20);
    check_folder("user", getuid() + 1, 46);
    if (getuid() == getgid())
        check_folder("user", getuid(), 0);
    assert(chmod("user", 0755) == 0);
    check_folder("user", getuid(), 46);
    assert(unlink("link") == 0 && rmdir("user") == 0);
}
#endif

int main(void) {
#ifdef LUMO_DESKTOP
    check_owners();
#endif
    _Static_assert(UI_UID == EXPECT_UID, "wrong window account");
    pid_t parent = getpid();
    for (networking = 0; networking <= 1; networking++)
        for (child_role = UI; child_role < ROLES; child_role++) {
            pid_t child = fork();
            assert(child >= 0);
            if (!child)
                _exit(sandbox(child_role, STDIN_FILENO, STDOUT_FILENO, parent));
            int status;
            assert(waitpid(child, &status, 0) == child && WIFEXITED(status) &&
                   WEXITSTATUS(status) == 0);
        }
    return 0;
}
