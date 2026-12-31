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
    int profile = 0, downloads = 0, cookies = 0, resolver = 0, certs = 0, offline = 0, kept = 0;
    for (int i = 0; args[i]; i++) {
        if (!strcmp(args[i], "--bind")) {
            const char *source = args[++i];
            if (!strcmp(source, "/kept")) {
                assert(!strcmp(args[++i], "/tmp/kept"));
                kept++;
                continue;
            }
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
    int last = 0;
    while (args[last + 1])
        last++;
    if (child_role == NET)
        assert(!strcmp(args[last], !online ? "n" : *service ? "website" : "http"));
    assert(offline == !online && resolver == online && certs == online);
    // The view, the page and every other website never get what a service keeps.
    assert(kept == (online && tv_page != NULL));
#ifdef LUMO_DESKTOP
    assert(profile == (child_role == UI) && downloads == (child_role == UI));
    assert(cookies == (child_role == NET));
#else
    assert(!profile && !downloads && !cookies);
#endif
    _exit(0);
}

#ifdef LUMO_DESKTOP
static void check_folder(const char *path, int role, gid_t group, mode_t expected) {
    const struct folder *dir = NULL;
    for (size_t i = 0; i < FOLDERS; i++)
        if (!strcmp(path, folders[i].path))
            dir = &folders[i];
    assert(dir && dir->role == role);
    struct stat st = {.st_uid = UI_UID + role, .st_gid = group};
    for (mode_t mode = 0; mode <= 07777; mode++) {
        st.st_mode = S_IFDIR | mode;
        assert(matches_folder(dir, &st) == (mode == expected));
    }
    st.st_mode = S_IFREG | expected;
    assert(!matches_folder(dir, &st));
    st.st_mode = S_IFDIR | expected;
    st.st_uid++;
    assert(!matches_folder(dir, &st));
    st.st_uid--;
    st.st_gid = group == 7349 ? UI_UID : 7349;
    assert(!matches_folder(dir, &st));
}

static void check_owners(void) {
    assert(FOLDERS == 3);
    check_folder("/profile", UI, UI_UID, 0700);
    check_folder("/Downloads", UI, 7349, 02770);
    check_folder("/cookies", NET, UI_UID + NET, 0700);
    for (int role = UI; role < ROLES; role++) {
        mode_t saved = umask(0077);
        desktop_creation_mask(role);
        assert(umask(saved) == (role == UI ? 0007 : 0077));
    }
    // Reject a link before checking its target's ownership.
    assert(mkdir("user", 0700) == 0 && symlink("user", "Downloads") == 0);
    pid_t child = fork();
    assert(child >= 0);
    if (!child) {
        assert(freopen("/dev/null", "w", stderr));
        close(private_folder(AT_FDCWD, &folders[1]));
        _exit(0);
    }
    int status;
    assert(waitpid(child, &status, 0) == child && WIFEXITED(status) && WEXITSTATUS(status) == 20);
    assert(unlink("Downloads") == 0 && rmdir("user") == 0);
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
            for (int site = 0; site <= 2 * networking; site++) {
                pid_t child = fork();
                assert(child >= 0);
                if (!child) {
                    assert(!site || service_learn("https://tv.example.test/"));
                    if (site == 2)
                        tv_page = "LUMO_TV=1280";
                    _exit(sandbox(child_role, STDIN_FILENO, STDOUT_FILENO, parent));
                }
                int status;
                assert(waitpid(child, &status, 0) == child && WIFEXITED(status) &&
                       WEXITSTATUS(status) == 0);
            }
        }
    return 0;
}
