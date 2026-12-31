// SPDX-License-Identifier: GPL-2.0-or-later
// Prepare three disjoint Bubblewrap roots. Privileged code never handles page data.
#include "ipc.h"
#include <time.h>
#include "films.h"
#include "graphics.h"
#include "service.h"
#include "zone.h"
#ifdef LUMO_MEDIA_TEST
#include "../gpu/tests/gst/fixture.h"
#endif

int constrain(int online);
static int networking;
// How a network process is online: for the app's own pages, or for the website that it opens.
enum { OWN_PAGES = 1, WEBSITE };
static int partial;
static char *drawing_mode(void) {
    return partial == 2 ? "motion" : (partial ? "regions" : "full");
}
static char application[33] = "screen";
// Where the page's process finds the base's socket for films. The other two never get it.
#define MOVIE "/movie"
static int films;
// What the view hears about a page for this TV, as the argument that service.h reads.
static char *tv_page;
// What the pages of a streaming service keep from one visit to the next. Only the network process gets
// it, in its /tmp, and only the folder of its own app. web/src/kept.rs has made it.
#define KEPT "kept"
// Only the top-level UI receives the bounded login channel. The two
// helpers always get their own launcher rendezvous on these numbers.
static int profile = -1;
static volatile sig_atomic_t stopping;
static void stop(int sig) { stopping = 1; }
static const char *bins[ROLES] = {NULL, "/data/child-bin/WPEWebProcess",
                                  "/data/child-bin/WPENetworkProcess"};

static const char *const labels[ROLES] = {"u", "w", "n"};
#ifdef LUMO_DESKTOP
static void desktop_creation_mask(int role) {
    // Downloads supplies its own group by inheritance. No child joins that group.
    if (role == UI)
        umask(0007);
}
#endif

static int start(int role, int online, int login) {
    unsigned uid = online == WEBSITE ? WEBSITE_UID : UI_UID + role;
    CHECK(setgroups(0, NULL));
    CHECK(setgid(uid));
    CHECK(setuid(uid));
    CHECK(prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0));
    CHECK(setrlimit(RLIMIT_CORE, &(struct rlimit){0, 0}));
    CHECK(setrlimit(RLIMIT_NOFILE, &(struct rlimit){512, 512}));
    CHECK(setrlimit(RLIMIT_NPROC, &(struct rlimit){80, 80}));
    CHECK(setrlimit(RLIMIT_FSIZE, &(struct rlimit){12582912, 12582912}));
    // A page that stores a larger file hears that it does not fit. The signal would end the process.
    if (role == NET && signal(SIGXFSZ, SIG_IGN) == SIG_ERR)
        return 51;
    CHECK(prctl(PR_SET_PDEATHSIG, SIGKILL));
    struct __user_cap_header_struct header = {_LINUX_CAPABILITY_VERSION_3, 0};
    struct __user_cap_data_struct caps[2] = {{0}};
    CHECK(syscall(SYS_capset, &header, caps));
    CHECK(syscall(SYS_capget, &header, caps));
    for (int i = 0; i < 2; i++)
        if (caps[i].effective || caps[i].permitted || caps[i].inheritable) {
            fprintf(stderr, "Unsafe capability");
            return 51;
        }
    int parent_signal = 0;
#ifdef LUMO_DESKTOP
    desktop_creation_mask(role);
#endif
    CHECK(constrain(online));
    if (prctl(PR_GET_PDEATHSIG, &parent_signal) < 0 || parent_signal != SIGKILL)
        return 51;
    int v4 = socket(AF_INET, SOCK_STREAM, 0);
    int v6 = socket(AF_INET6, SOCK_STREAM, 0);
    int wrong_net = online ? (role != NET || v4 < 0) : (v4 >= 0 || v6 >= 0);
    if (v4 >= 0)
        close(v4);
    if (v6 >= 0)
        close(v6);
    // Leave PID 1 to Bubblewrap's dedicated reaper on the 3.10 kernel.
    if (getpid() != 2 || getppid() != 1 || getuid() != uid || geteuid() != uid || getgid() != uid ||
        getegid() != uid || getgroups(0, NULL) != 0 || prctl(PR_GET_SECCOMP) != 2 ||
        prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) != 1 || wrong_net || !access("/system", F_OK) ||
        !access("/data", F_OK) || !access("/dev/mem", F_OK) || (access(CHIP, F_OK) == 0) != graphics ||
        !access("/dev/binder", F_OK) || !access("/proc/3", F_OK) || !access("/out", F_OK) ||
        open("/usr/lib/write-test", O_RDWR | O_CREAT, 0600) >= 0) {
        fprintf(stderr, "Refuse unsafe root");
        return 52;
    }
    if (role &&
        (!access("/run", F_OK) || !access("/view", F_OK) || !access("/app/index.html", F_OK))) {
        fprintf(stderr, "Child saw UI files");
        return 53;
    }
    if (online) {
        CHECK(access("/etc/resolv.conf", R_OK));
        CHECK(access("/etc/ssl/certs/ca-certificates.crt", R_OK));
    }
    if (!role && (access("/app/index.html", R_OK) || !access("/worker", F_OK))) {
        fprintf(stderr, "UI missing page or has helper");
        return 54;
    }
    CHECK(mkdir("/tmp/session", 0700));
    char *env[] = {"HOME=/tmp/session",
                   "XDG_RUNTIME_DIR=/tmp/session",
                   "XDG_CACHE_HOME=/tmp/cache",
                   "XDG_DATA_HOME=/tmp/cache",
                   "FONTCONFIG_FILE=/fonts.conf",
                   "PATH=/usr/bin:/bin",
                   "LC_ALL=C",
                   zone,
                   "GIO_USE_TLS=gnutls",
                   // The usual ciphers without AES-256-GCM, and ChaCha20 first. This processor has no
                   // instructions for AES, and most servers insist on AES-256-GCM if they see it.
                   "G_TLS_GNUTLS_PRIORITY=NORMAL:-CIPHER-ALL:+CHACHA20-POLY1305:+AES-128-GCM:"
                   "+AES-256-CCM:+AES-128-CCM:+AES-256-CBC:+AES-128-CBC:%COMPAT",
                   "MALLOC_ARENA_MAX=2",
                   // Only for the record: WebKit 2.54 has no JIT for a processor of 32 bits, see
                   // web/gpu/tests/wpe-build/README.md.
                   "JSC_useJIT=false",
                   "WPE_PLATFORM=headless",
                   "EGL_PLATFORM=surfaceless",
                   // Mesa draws with the processor, or our library stands in for it, see graphics.h.
                   graphics ? CHIP_LIBRARIES : "LIBGL_ALWAYS_SOFTWARE=1",
                   graphics ? CHIP_DRIVER : "GALLIUM_DRIVER=softpipe",
                   "LP_NUM_THREADS=1",
                   "WEBKIT_SKIA_ENABLE_CPU_RENDERING=1",
                   "GST_REGISTRY=/tmp/reg.bin",
#ifdef LUMO_MEDIA_TEST
                   // Private ARM guest only. No scanner process or JIT.
                   "GST_REGISTRY_FORK=no",
                   "GST_REGISTRY_UPDATE=yes",
                   "GST_PLUGIN_SYSTEM_PATH_1_0=" MULTI "/gstreamer-1.0",
                   "GST_PLUGIN_PATH_1_0=",
                   "ORC_CODE=backup",
#ifdef LUMO_MEDIA_RANGE
                   // Direct playback can switch preload to auto. WPE
                   // would then spool the movie to /var/tmp, which is
                   // absent from this visit. Let the range source refill.
                   "WPE_SHELL_DISABLE_MEDIA_DISK_CACHE=1",
#endif
#ifdef LUMO_MEDIA_LOG
                   "GST_DEBUG_NO_COLOR=1",
                   "GST_DEBUG=2",
#endif
#ifdef LUMO_MEDIA_AUTOPLUG
                   // WPE's built-in GStreamer hole-punch adapter leaves
                   // sink selection to playbin. Only the local test sink
                   // has video rank in this isolated plugin directory.
                   "WEBKIT_GST_HOLE_PUNCH_QUIRK=bcmnexus",
                   "GST_PLUGIN_FEATURE_RANK=lumoframes:512",
#elif defined(LUMO_MEDIA_EXTERNAL)
                   "LUMO_WPE_EXTERNAL=1",
#elif !defined(LUMO_MEDIA_CONTROL)
                   "WEBKIT_GST_CUSTOM_VIDEO_SINK=lumoframes",
#endif
#endif
                   // Films, always last. WebKit leaves a hole in the page and gives the compressed
                   // film to our sinks, see web/movie/sinks.c. It looks for them under these
                   // names. A film never goes into a file, and no scanner or code generator
                   // runs in the sandbox.
                   films ? "LUMO_MOVIE=" MOVIE : NULL,
                   // The TV's decoder and its display know the curves of HDR10 and HLG.
                   "LUMO_MOVIE_HDR=1",
                   films_also,
                   "WEBKIT_GST_QUIRKS=rialto",
                   "WEBKIT_GST_HOLE_PUNCH_QUIRK=rialto",
                   "WEBKIT_GST_USE_PLAYBIN3=1",
                   "WPE_SHELL_DISABLE_MEDIA_DISK_CACHE=1",
                   // What a page may load of a film through Media Source, at most. That is 10 s
                   // with 100 Mbit/s. WebKit's own limit is more than half of the free memory.
                   "MSE_MAX_BUFFER_SIZE=V:128M,A:8M,T:1M",
#ifndef LUMO_MEDIA_TEST
                   "GST_PLUGIN_SYSTEM_PATH_1_0=" MULTI "/gstreamer-1.0",
                   "GST_PLUGIN_PATH_1_0=",
                   "GST_REGISTRY_FORK=no",
                   "ORC_CODE=backup",
#endif
                   NULL};
    if (!role) {
        // Never both: lumo-web keeps nothing of a service's website.
        char *more = login ? "--login" : *service ? service : NULL;
        char *args[] = {"/view", application, drawing_mode(), more, tv_width ? tv_page : NULL, NULL};
        CHECK(execve(args[0], args, env));
        return 90;
    }
    if (write(4, "R", 1) != 1)
        return 55;
    close(4);
#ifndef LUMO_DESKTOP
    // The library loads from now on, beside the view. worker.c then waits for the view itself.
    char *early[] = {role == WEB ? HELPER "/WPEWebProcess" : HELPER "/WPENetworkProcess", NULL};
    CHECK(execve("/worker", early, env));
    return 58;
#else
    // The desktop's image still has WebKit's own programs, which need the connection first.
    int ch = accept4(3, NULL, NULL, SOCK_CLOEXEC);
    CHECK(ch);
    close(3);
    if (peer_uid(ch) != UI_UID)
        return 56;
    uint64_t ident = 0;
    int childfd = -1;
    transfer(ch, &childfd, &ident, 0);
    char n[40], fd[20];
    snprintf(n, sizeof n, "%" PRIu64, ident);
    snprintf(fd, sizeof fd, "%d", childfd);
    char *args[] = {role == WEB ? HELPER "/WPEWebProcess" : HELPER "/WPENetworkProcess", n, fd,
                    NULL};
    if (send(ch, "Y", 1, MSG_NOSIGNAL) != 1)
        return 57;
    CHECK(fcntl(ch, F_SETFD, 0));
    CHECK(execve("/worker", args, env));
    return 58;
#endif
}

#ifdef LUMO_DESKTOP
// Fixed paths in the desktop's own root. Only the launcher sees the parent.
struct folder {
    int role;
    char *path;
    gid_t group;
    mode_t mode;
};
static const struct folder folders[] = {
    {UI, "/profile", UI_UID, 0700},
    {UI, "/Downloads", DESKTOP_HOME_GID, 02770},
    {NET, "/cookies", UI_UID + NET, 0700},
};
#define FOLDERS (sizeof folders / sizeof folders[0])

static int matches_folder(const struct folder *dir, const struct stat *st) {
    return S_ISDIR(st->st_mode) && st->st_uid == UI_UID + (uid_t)dir->role &&
           st->st_gid == dir->group && (st->st_mode & 07777) == dir->mode;
}

static int private_folder(int parent, const struct folder *dir) {
    int fd = openat(parent, dir->path + 1, O_PATH | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    CHECK(fd);
    struct stat st;
    CHECK(fstat(fd, &st));
    if (!matches_folder(dir, &st)) {
        fprintf(stderr, "Unexpected desktop folder owner, group or mode");
        _exit(46);
    }
    return fd;
}

static void desktop_folders(void) {
    int parent = open("/data/desktop", O_PATH | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    CHECK(parent);
    struct stat st;
    CHECK(fstat(parent, &st));
    if (st.st_uid || (st.st_mode & 0022)) {
        fprintf(stderr, "Unsafe desktop folder");
        _exit(46);
    }
    for (size_t i = 0; i < FOLDERS; i++) {
        const char *name = folders[i].path + 1;
        int fd = private_folder(parent, &folders[i]);
        char held[32];
        snprintf(held, sizeof held, "/proc/self/fd/%d", fd);
        CHECK(mkdir(name, 0700));
        CHECK(mount(held, name, NULL, MS_BIND, NULL));
        CHECK(mount(NULL, name, NULL, MS_BIND | MS_REMOUNT | MS_NODEV | MS_NOSUID | MS_NOEXEC,
                    NULL));
        close(fd);
    }
    close(parent);
}
#endif

static void keep(void) {
    char path[96], held[32];
    snprintf(path, sizeof path, "/data/lumo-extras/streaming/home-lumo/%s", application);
    int fd = open(path, O_PATH | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    CHECK(fd);
    struct stat st;
    CHECK(fstat(fd, &st));
    if (st.st_uid != WEBSITE_UID || st.st_gid != WEBSITE_UID || (st.st_mode & 07777) != 0700) {
        fprintf(stderr, "Unexpected owner or mode of what the app keeps");
        _exit(49);
    }
    snprintf(held, sizeof held, "/proc/self/fd/%d", fd);
    CHECK(mkdir(KEPT, 0700));
    CHECK(mount(held, KEPT, NULL, MS_BIND, NULL));
    CHECK(mount(NULL, KEPT, NULL, MS_BIND | MS_REMOUNT | MS_NODEV | MS_NOSUID | MS_NOEXEC, NULL));
    close(fd);
}

// No commands or paths arrive from the UI. Each worker is ready before the page opens.
static int sandbox(int role, int listener, int signal_fd, pid_t parent) {
    CHECK(prctl(PR_SET_PDEATHSIG, SIGKILL));
    if (getppid() != parent)
        return 79;
    if (role) {
        int null = open("/dev/null", O_RDWR | O_CLOEXEC);
        CHECK(null);
        CHECK(dup2(null, STDIN_FILENO));
        CHECK(dup2(null, STDOUT_FILENO));
        int a = fcntl(listener, F_DUPFD_CLOEXEC, 8);
        CHECK(a);
        int b = fcntl(signal_fd, F_DUPFD_CLOEXEC, 8);
        CHECK(b);
        CHECK(dup2(a, 3));
        CHECK(dup2(b, 4));
    }
    if (!role && profile >= 0)
        CHECK(dup2(profile, 3));
    for (int fd = role ? 5 : (profile >= 0 ? 4 : 3); fd < 1024; fd++)
        close(fd);
    char *args[160] = {ROOT "/usr/lib/ld-linux-armhf.so.3",
                       "--library-path",
                       ROOT MULTI,
                       ROOT "/usr/bin/bwrap",
                       "--unshare-pid",
                       "--unshare-ipc",
                       "--unshare-uts",
                       "--die-with-parent",
                       "--new-session",
                       "--clearenv",
                       "--cap-drop",
                       "ALL",
                       "--cap-add",
                       "CAP_SETUID",
                       "--cap-add",
                       "CAP_SETGID",
                       "--proc",
                       "/proc",
                       "--remount-ro",
                       "/proc",
                       "--dir",
                       "/dev",
                       "--dev-bind",
                       "/dev/null",
                       "/dev/null",
                       "--dev-bind",
                       "/dev/zero",
                       "/dev/zero",
                       "--dev-bind",
                       "/dev/random",
                       "/dev/random",
                       "--dev-bind",
                       "/dev/urandom",
                       "/dev/urandom",
                       "--perms",
                       "1777",
                       "--size",
                       "67108864",
                       "--tmpfs",
                       "/dev/shm",
                       "--perms",
                       "1777",
                       "--size",
                       "33554432",
                       "--tmpfs",
                       "/tmp",
                       "--perms",
                       "0755",
                       "--dir",
                       "/usr",
                       "--chmod",
                       "0755",
                       "/usr",
                       "--ro-bind",
                       ROOT "/usr/lib",
                       "/usr/lib",
                       "--symlink",
                       "usr/lib",
                       "/lib",
                       "--ro-bind",
                       ROOT "/usr/share",
                       "/usr/share",
                       "--ro-bind",
                       ROOT "/fonts.conf",
                       "/fonts.conf",
                       "--ro-bind",
                       "/data/launch",
                       "/init",
                       NULL};
    int k = 0;
    while (args[k])
        k++;
    int online = networking && role == NET;
#ifdef LUMO_MEDIA_TEST
    // The UI creates two sockets. Only the web process can connect,
    // through a read-only mount. All network namespaces stay separate.
    if (role == UI || role == WEB) {
        args[k++] = role == UI ? "--bind" : "--ro-bind";
        args[k++] = "/wire";
        args[k++] = "/wire";
    }
#endif
    if (films && role == WEB) {
        args[k++] = "--ro-bind";
        args[k++] = MOVIE;
        args[k++] = MOVIE;
    }
    if (tv_webgl && role == WEB)
        for (int i = 0; i < GRAPHICS_BINDS; i++)
            args[k++] = (char *)graphics_binds[i];
    if (!online)
        args[k++] = "--unshare-net";
    else {
        args[k++] = "--perms";
        args[k++] = "0755";
        args[k++] = "--dir";
        args[k++] = "/etc";
        args[k++] = "--perms";
        args[k++] = "0755";
        args[k++] = "--dir";
        args[k++] = "/etc/ssl";
        args[k++] = "--perms";
        args[k++] = "0755";
        args[k++] = "--dir";
        args[k++] = "/etc/ssl/certs";
        args[k++] = "--ro-bind";
        args[k++] = "/dns";
        args[k++] = "/etc/resolv.conf";
        args[k++] = "--ro-bind";
        args[k++] = ROOT "/ca-bundle.crt";
        args[k++] = "/etc/ssl/certs/ca-certificates.crt";
        if (tv_page) {
            args[k++] = "--bind";
            args[k++] = "/" KEPT;
            args[k++] = "/tmp/" KEPT;
        }
    }
#ifdef LUMO_DESKTOP
    for (size_t i = 0; i < FOLDERS; i++) {
        if (folders[i].role == role) {
            args[k++] = "--bind";
            args[k++] = folders[i].path;
            args[k++] = folders[i].path;
        }
    }
#endif
    if (!role) {
        args[k++] = "--ro-bind";
        args[k++] = ROOT "/app";
        args[k++] = "/app";
        args[k++] = "--ro-bind";
        args[k++] = ROOT "/view";
        args[k++] = "/view";
        args[k++] = "--ro-bind";
        args[k++] = "/run";
        args[k++] = "/run";
    } else {
        args[k++] = "--ro-bind";
        args[k++] = (char *)bins[role];
        args[k++] = "/worker";
    }
    args[k++] = "--remount-ro";
    args[k++] = "/";
    args[k++] = "--";
    args[k++] = "/init";
    if (online)
        args[k++] = *service ? "website" : "http";
    else if (tv_webgl && role == WEB)
        args[k++] = CHIP_ROLE;
    else
        args[k++] = !role && profile >= 0 ? "account" : (char *)labels[role];
    if (!role) {
        args[k++] = application;
        args[k++] = drawing_mode();
        if (*service)
            args[k++] = service;
        if (tv_width)
            args[k++] = tv_page;
    }
    if (films && role != NET)
        args[k++] = films_also;
    if (role != NET && zone_is_known())
        args[k++] = zone;
    args[k++] = NULL;
    char *env[] = {NULL};
    CHECK(execve(args[0], args, env));
    return 87;
}
static pid_t pids[ROLES];
static long long now_ms(void) {
    struct timespec t;
    return clock_gettime(CLOCK_MONOTONIC, &t) ? -1 : (long long)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

// When the view fails, a helper often sees its closed socket and exits with 0 before the view
// has ended. Give the view half a second, because only its own status names the reason. The base
// writes this status into its log if the app was not asked to end, see visit() in base/src/web.rs.
static int view_status(pid_t view, int first) {
    long long start = now_ms();
    while (view > 0 && start >= 0 && !stopping) {
        int st;
        pid_t done = waitpid(view, &st, WNOHANG);
        if (done > 0) {
            pids[UI] = 0;
            return WIFEXITED(st) ? WEXITSTATUS(st) : 86;
        }
        if ((done < 0 && errno != EINTR) || now_ms() - start >= 500)
            break;
        poll(NULL, 0, 5);
    }
    return first;
}

static int run(void) {
    pid_t parent = getpid();
    CHECK(mkdir("/run", 0755));
    CHECK(chmod("/run", 0755));
    int id = open("/run/.containerenv", O_WRONLY | O_CREAT | O_EXCL, 0444);
    CHECK(id);
    if (dprintf(id, "engine=\"bubblewrap\"\nname=\"lumo-web\"\n") < 1)
        return 85;
    close(id);
    for (int role = NET; role >= UI; role--) {
        if (stopping)
            return 0;
        int listener = -1, pipefd[] = {-1, -1};
        if (role) {
            struct sockaddr_un a = where(paths[role]);
            listener = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0);
            CHECK(listener);
            CHECK(bind(listener, (struct sockaddr *)&a, sizeof a));
            CHECK(chown(paths[role], UI_UID, UI_UID));
            CHECK(chmod(paths[role], 0600));
            CHECK(listen(listener, 1));
            CHECK(pipe2(pipefd, O_CLOEXEC));
        }
        pid_t p = fork();
        CHECK(p);
        if (!p)
            return sandbox(role, listener, pipefd[1], parent);
        pids[role] = p;
        if (role) {
            close(listener);
            close(pipefd[1]);
            struct pollfd w = {pipefd[0], POLLIN, 0};
            char ok = 0;
            if (poll(&w, 1, 6000) != 1 || read(pipefd[0], &ok, 1) != 1 || ok != 'R') {
                fprintf(stderr, "Lumo Web Engine needs both workers\n");
                return 60 + role;
            }
            close(pipefd[0]);
        }
    }
    // A single visit owns these workers. No restart or unsandboxed launch.
    int st;
    pid_t done;
    if (stopping)
        return 0;
    do {
        done = waitpid(-1, &st, 0);
    } while (!stopping && done < 0 && errno == EINTR);
    for (int role = 0; role < ROLES; role++)
        if (done == pids[role])
            pids[role] = 0;
    if (done <= 0)
        return 86;
    return view_status(pids[UI], WIFEXITED(st) ? WEXITSTATUS(st) : 86);
}
int main(int argc, char **argv) {
    if (argc == 1) {
        // Only the release manager invokes this entry after checking the pinned tree.
        if (geteuid() || getppid() < 2 || !getenv("LUMO_WEB_SESSION"))
            return 38;
        const char *id = getenv("LUMO_WEB_APP");
        char bundle[96] = {0};
        if (id) {
            if (!*id || strlen(id) > 32 ||
                strspn(id, "abcdefghijklmnopqrstuvwxyz0123456789-") != strlen(id))
                return 39;
            snprintf(bundle, sizeof bundle, "/data/lumo-extras/web-apps/%s/assets", id);
            memcpy(application, id, strlen(id) + 1);
        }
        partial = getenv("LUMO_WEB_REGIONS") && !strcmp(getenv("LUMO_WEB_REGIONS"), "1");
        if (partial && getenv("LUMO_WEB_MOTION") && !strcmp(getenv("LUMO_WEB_MOTION"), "1"))
            partial = 2;
        // lumo-web looks for this name in the launcher too. A page for this TV is in Lumo's list and
        // has no folder of its own, so nothing is there to show without the website.
        tv_page = getenv("LUMO_WEB_TV") ? strdup(getenv("LUMO_WEB_TV")) : NULL;
        if (tv_page && getenv("LUMO_WEB_LOOK"))
            CHECK(asprintf(&tv_page, "%s" TV_LOOK, tv_page));
        if (tv_page && (!id || !getenv("LUMO_WEB_OPENS") || !tv_learn(tv_page)))
            return 48;
        if (tv_page)
            *bundle = 0;
        networking = (*bundle || tv_page) && getenv("LUMO_WEB_ONLINE") &&
                     !strcmp(getenv("LUMO_WEB_ONLINE"), "1");
        const char *channel = getenv("LUMO_WEB_LOGIN");
        char *door = getenv("LUMO_WEB_MOVIE") ? strdup(getenv("LUMO_WEB_MOVIE")) : NULL;
        films_learn(getenv("LUMO_WEB_MOVIE_ALSO"));
        zone_learn(getenv("TZ"));
#ifdef LUMO_MEDIA_TEST
        if (networking || channel || strcmp(application, TEST_APP))
            return 42;
#endif
        if (channel) {
            char *end = NULL;
            long fd = strtol(channel, &end, 10);
            int type = 0;
            socklen_t size = sizeof(type);
            if (!networking || *end || fd < 3 || fd >= 512 ||
                getsockopt(fd, SOL_SOCKET, SO_TYPE, &type, &size) < 0 || type != SOCK_DGRAM)
                return 44;
            profile = (int)fd;
        }
        // lumo-web looks for this name in the launcher before it opens such an app.
        const char *site = getenv("LUMO_WEB_OPENS");
        if (site && (!networking || channel || !service_learn(site)))
            return 47;
        CHECK(clearenv());
        // The browser is optional. Under pressure the TV, login and input
        // loop take priority. Children inherit the score and no capability.
        int score = open("/proc/self/oom_score_adj", O_WRONLY | O_CLOEXEC);
        CHECK(score);
        if (write(score, "700", 3) != 3)
            return 40;
        close(score);
        CHECK(prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0));
        struct sigaction term = {.sa_handler = stop};
        sigemptyset(&term.sa_mask);
        CHECK(sigaction(SIGTERM, &term, NULL));
        int dns = -1;
        if (networking)
            dns = open("/tmp/lumo-net/resolv.conf", O_RDONLY | O_CLOEXEC | O_NOFOLLOW);
        CHECK(unshare(CLONE_NEWNS));
        CHECK(mount(NULL, "/", NULL, MS_REC | MS_PRIVATE, NULL));
        // The base's folder disappears below the next mount. Hold on to the one socket.
        int movie = -1;
        if (door) {
            struct stat st;
            movie = open(door, O_PATH | O_NOFOLLOW | O_CLOEXEC);
            CHECK(movie);
            CHECK(fstat(movie, &st));
            if (!S_ISSOCK(st.st_mode))
                return 45;
        }
        CHECK(mount("tmpfs", "/tmp", "tmpfs", MS_NOSUID | MS_NODEV | MS_NOEXEC,
                    "size=16m,mode=0700"));
        CHECK(chdir("/tmp"));
#ifdef LUMO_MEDIA_TEST
        CHECK(mkdir("wire", 0700));
        CHECK(chown("wire", UI_UID, UI_UID));
        CHECK(chmod("wire", 0711));
#endif
        if (networking) {
            // Copy a bounded resolver snapshot before entering the sandbox.
            // No bind mount of /tmp, the network service or its settings.
            int out = open("dns", O_WRONLY | O_CREAT | O_EXCL, 0644);
            CHECK(out);
            if (dns >= 0) {
                char buf[2048];
                ssize_t n = read(dns, buf, sizeof buf);
                if (n < 0 || n == sizeof buf || write(out, buf, n) != n)
                    return 41;
                close(dns);
            }
            CHECK(fchmod(out, 0644));
            close(out);
        }
        if (movie >= 0) {
            char held[32];
            int place = open("movie", O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0600);
            CHECK(place);
            close(place);
            snprintf(held, sizeof held, "/proc/self/fd/%d", movie);
            CHECK(mount(held, "movie", NULL, MS_BIND, NULL));
            close(movie);
            films = 1;
        }
        CHECK(mkdir("data", 0755));
        CHECK(mkdir("tmp", 0700));
        CHECK(mkdir("dev", 0755));
        CHECK(mkdir("proc", 0755));
        CHECK(mount("/proc", "proc", NULL, MS_BIND, NULL));
        CHECK(mount("/data/lumo-extras/web", "data", NULL, MS_BIND, NULL));
        CHECK(mount(NULL, "data", NULL, MS_BIND | MS_REMOUNT | MS_RDONLY | MS_NODEV | MS_NOSUID,
                    NULL));
#ifdef LUMO_DESKTOP
        desktop_folders();
#endif
        if (tv_page)
            keep();
        // Only the selected directory enters the view. Neither the launch
        // sockets nor any of the other apps live in this subtree.
        if (*bundle) {
            CHECK(mount(bundle, "data/foreground/app", NULL, MS_BIND, NULL));
            CHECK(mount(NULL, "data/foreground/app", NULL,
                        MS_BIND | MS_REMOUNT | MS_RDONLY | MS_NODEV | MS_NOSUID | MS_NOEXEC, NULL));
        }
        if (tv_webgl && !graphics_prepare())
            return 49;
        const char *devices[] = {"/dev/null", "/dev/zero", "/dev/urandom", "/dev/random"};
        for (int n = 0; n < 4; n++) {
            int fd = open(devices[n] + 1, O_CREAT | O_WRONLY | O_EXCL, 0600);
            CHECK(fd);
            close(fd);
            CHECK(mount(devices[n], devices[n] + 1, NULL, MS_BIND, NULL));
        }
        CHECK(chroot("."));
        CHECK(chdir("/"));
        int result = run();
        for (int k = 0; k < ROLES; k++)
            if (pids[k] > 0) {
                kill(pids[k], SIGKILL);
                waitpid(pids[k], NULL, 0);
            }
        // The appliance's init cannot be relied on to collect a grandchild
        // if a process group exits while its namespace is being dismantled.
        while (waitpid(-1, NULL, 0) > 0 || errno == EINTR) {
        }
        return result;
    }
    if (argc > 2 && zone_hear(argv[argc - 1]))
        argc--;
    if (argc > 2 && films_hear(argv[argc - 1])) {
        films = 1;
        argc--;
    }
    if (argc == 6 && !strcmp(argv[1], labels[UI]) && tv_learn(argv[5]))
        tv_page = argv[--argc];
    if (argc == 5 && !strcmp(argv[1], labels[UI]) && service_learn(argv[4]))
        argc--;
    if (argc == 2 && !strcmp(argv[1], "http"))
        return start(NET, OWN_PAGES, 0);
    if (argc == 2 && !strcmp(argv[1], "website"))
        return start(NET, WEBSITE, 0);
    if (argc == 4 && (!strcmp(argv[1], "account") || !strcmp(argv[1], labels[UI]))) {
        if (!argv[2][0] || strlen(argv[2]) >= sizeof application ||
            strspn(argv[2], "abcdefghijklmnopqrstuvwxyz0123456789-") != strlen(argv[2]))
            return 43;
        memcpy(application, argv[2], strlen(argv[2]) + 1);
        partial = !strcmp(argv[3], "motion") ? 2 : !strcmp(argv[3], "regions");
        return start(UI, 0, !strcmp(argv[1], "account"));
    }
    if (argc == 2 && !strcmp(argv[1], CHIP_ROLE)) {
        graphics = 1;
        return start(WEB, 0, 0);
    }
    if (argc == 2)
        for (int role = 1; role < ROLES; role++)
            if (!strcmp(argv[1], labels[role]))
                return start(role, 0, 0);
    return 43;
}
