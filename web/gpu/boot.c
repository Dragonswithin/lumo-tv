// SPDX-License-Identifier: GPL-2.0-or-later
// Enter a private root before the dynamic loader, the window adapter or
// the GPU driver can run. The parent has checked the three program files
// and driver against its Web Engine receipt.
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <grp.h>
#include <limits.h>
#include <sched.h>
#include <signal.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/file.h>
#include <sys/mount.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

int constrain(int online);
#define TRY(statement) do { if ((statement) < 0) _exit(31); } while (0)

// The locked root filesystem refuses bind mounts of individual libraries.
// Copy only these loader inputs to the private, size-limited tmpfs.
static void library(const char *path) {
    int from = open(path, O_RDONLY | O_CLOEXEC);
    TRY(from);
    int to = open(path + 1, O_CREAT | O_EXCL | O_WRONLY | O_CLOEXEC, 0555);
    TRY(to);
    char buf[32768];
    ssize_t n;
    while ((n = read(from, buf, sizeof buf)) > 0) {
        if (write(to, buf, n) != n)
            _exit(38);
    }
    TRY(n);
    TRY(close(from));
    TRY(close(to));
}

static void attach(const char *source, const char *target, bool device) {
    int file = open(target, O_CREAT | O_WRONLY | O_EXCL | O_CLOEXEC, 0600);
    TRY(file);
    TRY(close(file));
    TRY(mount(source, target, NULL, MS_BIND, NULL));
    unsigned long flags = MS_BIND | MS_REMOUNT | MS_NOSUID;
    TRY(mount(NULL, target, NULL, flags | (device ? MS_NOEXEC : MS_RDONLY | MS_NODEV), NULL));
}

// Block before fork so a termination request cannot race the child's
// creation. A synchronous wait avoids signalling a PID after reaping it.
static void watch(sigset_t *events, sigset_t *previous) {
    TRY(sigemptyset(events));
    TRY(sigaddset(events, SIGTERM));
    TRY(sigaddset(events, SIGCHLD));
    TRY(sigprocmask(SIG_BLOCK, events, previous));
    struct sigaction normal = {.sa_handler = SIG_DFL};
    TRY(sigemptyset(&normal.sa_mask));
    TRY(sigaction(SIGTERM, &normal, NULL));
    TRY(sigaction(SIGCHLD, &normal, NULL));
    TRY(prctl(PR_SET_PDEATHSIG, SIGTERM));
}

// The supervisor owns the only producer lock. When a visit is cancelled,
// keep both locks until even a stuck kernel draw has left the renderer.
static int supervise(pid_t child, const sigset_t *events) {
    int status;
    for (;;) {
        pid_t done = waitpid(child, &status, WNOHANG);
        if (done == child)
            return WIFEXITED(status) ? WEXITSTATUS(status) : 35;
        if (done < 0) {
            if (errno == EINTR)
                continue;
            return 35;
        }
        int event = sigwaitinfo(events, NULL);
        if (event == SIGCHLD || (event < 0 && errno == EINTR))
            continue;
        // A failed signal wait also closes this visit. The only process
        // we ever signal is our own still-unreaped direct child.
        kill(child, SIGKILL);
        while (waitpid(child, NULL, 0) < 0 && errno == EINTR) {
        }
        return 35;
    }
}

// A fast Back and reopen can reach this separate process while the
// previous EGL process is still in its 250 ms teardown grace. Wait only
// here, with no device open, and stay below the initial reply deadline.
static int acquire(int fd) {
    for (int i = 0; i <= 30; i++) {
        if (flock(fd, LOCK_EX | LOCK_NB) == 0)
            return 0;
        if (errno != EWOULDBLOCK || i == 30)
            return -1;
        usleep(10000);
    }
    return -1;
}

// The renderer already uses 26186. Reserve a separate identity for
// the holder after the Web and graphics test IDs through 26187.
enum { DRAW = 26186, HOLDER = 26188 };

static int render(pid_t owner, int lock, int lease) {
    // Hold the producer lock for the renderer's lifetime instead of
    // exposing a directory above the new root. The launcher stays outside
    // the dynamic image and never examines rendering commands.
    const pid_t supervisor = getpid();
    sigset_t events, previous;
    TRY(setrlimit(RLIMIT_CORE, &(struct rlimit){0, 0}));
    TRY(setrlimit(RLIMIT_NOFILE, &(struct rlimit){96, 96}));
    TRY(setgroups(0, NULL));
    // Preserve the GPU group only until each side chooses its final ID.
    // Linux checks the sender's real or effective UID against the target's
    // real or saved UID. The holder can cancel the renderer even during
    // startup. After hand-off the renderer cannot signal the holder.
    TRY(setresgid(HOLDER, HOLDER, 0));
    TRY(setresuid(HOLDER, DRAW, HOLDER));
    TRY(prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0));
    // Changes of identity can clear the original parent-death signal.
    watch(&events, &previous);
    if (getppid() != owner)
        return 36;
    pid_t child = fork();
    TRY(child);
    if (child) {
        TRY(setresgid(HOLDER, HOLDER, HOLDER));
        TRY(prctl(PR_SET_PDEATHSIG, SIGTERM));
        if (getppid() != owner)
            TRY(raise(SIGTERM));
        close(0);
        close(1);
        return supervise(child, &events);
    }
    TRY(sigprocmask(SIG_SETMASK, &previous, NULL));
    TRY(close(lock));
    if (lease >= 0)
        TRY(close(lease));
    // Only the renderer needs group 0 to write /dev/mali. Give up
    // the holder's IDs before loading anything in the private root.
    TRY(setresgid(0, 0, 0));
    TRY(setresuid(DRAW, DRAW, DRAW));
    TRY(prctl(PR_SET_PDEATHSIG, SIGKILL));
    if (getppid() != supervisor)
        return 36;
    TRY(constrain(0));
    char *args[] = {"/lib/ld-linux-armhf.so.3", "--library-path", "/:/lib", "/renderer", NULL};
    char *env[] = {"LD_PRELOAD=/liblumo_window.so", "LC_ALL=C", "HOME=/tmp", NULL};
    execve(args[0], args, env);
    return 37;
}

int main(int argc, char **argv) {
    if (geteuid() != 0)
        return 30;
    TRY(prctl(PR_SET_PDEATHSIG, SIGKILL));
    const pid_t owner = getppid();
    if (owner == 1)
        return 30;
    TRY(unshare(CLONE_NEWNS | CLONE_NEWNET));
    TRY(mount(NULL, "/", NULL, MS_PRIVATE | MS_REC, NULL));
    int lease = -1;
#ifdef LUMO_OFFSCREEN
    (void)argv;
    if (argc != 1)
        return 39;
#else
    // The controller locked the stable extras directory before verifying
    // the tree. Keep this lease until the last render exits, including
    // when the WebKit visit closes first.
    if (argc != 2)
        return 39;
    char *end;
    long fd = strtol(argv[1], &end, 10);
    if (*end || fd < 3 || fd > INT_MAX)
        return 39;
    struct stat parent, held;
    lease = (int)fd;
    TRY(stat("../..", &parent));
    TRY(fstat(lease, &held));
    if (!S_ISDIR(held.st_mode) || held.st_ino != parent.st_ino || held.st_dev != parent.st_dev)
        return 39;
    TRY(flock(lease, LOCK_SH | LOCK_NB));
#endif
    // LOCK_EX on a separate directory excludes a second producer even
    // while an earlier visit is being torn down by its supervisor.
    int lock = open(".", O_DIRECTORY | O_RDONLY | O_NOFOLLOW);
    TRY(lock);
    TRY(acquire(lock));
    char directory[PATH_MAX];
    if (!getcwd(directory, sizeof directory))
        return 32;
    TRY(mount("tmpfs", "/tmp", "tmpfs", MS_NODEV | MS_NOSUID, "size=6m,mode=0755"));
    TRY(chdir("/tmp"));
    umask(0022);
    TRY(mkdir("dev", 0755));
    TRY(mkdir("lib", 0755));
    TRY(mkdir("tmp", 0700));
    const char *libraries[] = {
        "/lib/ld-linux-armhf.so.3", "/lib/libc.so.6", "/lib/libgcc_s.so.1",
        "/lib/libpthread.so.0", "/lib/libdl.so.2", "/lib/librt.so.1", "/lib/libm.so.6", NULL
    };
    for (unsigned i = 0; libraries[i]; i++)
        library(libraries[i]);
    const char *files[] = {"renderer", "libMali.so", "liblumo_window.so", NULL};
    for (unsigned i = 0; files[i]; i++) {
        char from[PATH_MAX];
        int n = snprintf(from, sizeof from, "%s/%s", directory, files[i]);
        if (n <= 0 || n >= (int)sizeof from)
            return 33;
        attach(from, files[i], false);
    }
    const char *links[] = {"libEGL.so.1", "libGLESv2.so.2", "libGLESv2.so",
                           "libGLESv1_CM.so", "libdirectfb-1.4.so.0", "libdirect-1.4.so.0",
                           "libfusion-1.4.so.0", NULL};
    for (unsigned i = 0; links[i]; i++)
        TRY(symlink(i < 4 ? "libMali.so" : "liblumo_window.so", links[i]));
    const char *devices[] = {"/dev/mali", "/dev/null", "/dev/zero", "/dev/urandom",
                             "/dev/random", NULL};
    for (unsigned i = 0; devices[i]; i++)
        attach(devices[i], devices[i] + 1, true);
    // Keep only two sockets, standard error and the two locks.
    // An open directory outside the new root cannot remain accessible.
    DIR *list = opendir("/proc/self/fd");
    if (!list)
        return 34;
    struct dirent *item;
    while ((item = readdir(list))) {
        int fd = atoi(item->d_name);
        if (fd > 2 && fd != dirfd(list) && fd != lock && fd != lease)
            TRY(close(fd));
    }
    closedir(list);
    TRY(chroot("."));
    TRY(chdir("/"));
    return render(owner, lock, lease);
}
