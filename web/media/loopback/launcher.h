// SPDX-License-Identifier: GPL-2.0-or-later
// Included only by a generated, one-visit test launcher. The app still
// has to pass the offline, no-profile and exact fixture name checks.
#if !defined(LUMO_MEDIA_TEST) || !defined(LUMO_MEDIA_TRACKS) || !defined(LUMO_MEDIA_CLOCK) || \
    !defined(LUMO_MEDIA_RANGE) || !defined(LUMO_ONE_WEB_NAMESPACE) || \
    !defined(LUMO_LITEFIN_TEST) || !defined(LUMO_PLAYER_CONTROLS)
#error "Disposable Litefin playback fixture only"
#endif
#include <net/if.h>
#include <sys/ioctl.h>

#define LAB_SERVER "/system/lab/loop/root"
#define LAB_UID (UI_UID + ROLES)

// Only the HTTPS helper and WebKit's usual network worker will share
// this namespace. The UI and Web process still get their own empty nets.
static void lab_network(void) {
    CHECK(unshare(CLONE_NEWNET));
    int fd = socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0);
    CHECK(fd);
    struct ifreq dev = {.ifr_name = "lo"};
    CHECK(ioctl(fd, SIOCGIFFLAGS, &dev));
    if (!(dev.ifr_flags & IFF_LOOPBACK))
        _exit(62);
    dev.ifr_flags |= IFF_UP;
    CHECK(ioctl(fd, SIOCSIFFLAGS, &dev));
    CHECK(close(fd));
    fd = open("lab-root.crt", O_RDONLY | O_CREAT | O_EXCL, 0444);
    CHECK(fd);
    CHECK(close(fd));
    CHECK(mount("/system/lab/loop/ca.crt", "lab-root.crt", NULL, MS_BIND, NULL));
    networking = 1;
}

static void lab_child(int ready, pid_t parent) {
    int null = open("/dev/null", O_RDWR | O_CLOEXEC);
    CHECK(null);
    CHECK(dup2(null, STDIN_FILENO));
    CHECK(dup2(null, STDOUT_FILENO));
    if (ready != 3)
        CHECK(dup2(ready, 3));
    CHECK(fcntl(3, F_SETFD, 0));
    // The helper is static. On this kernel the TLS provider may need
    // /dev/urandom. Give it only the two random devices in its own root.
    CHECK(mount("/dev/random", LAB_SERVER "/dev/random", NULL, MS_BIND, NULL));
    CHECK(mount("/dev/urandom", LAB_SERVER "/dev/urandom", NULL, MS_BIND, NULL));
    unsigned long ro = MS_BIND | MS_REMOUNT | MS_RDONLY | MS_NOSUID | MS_NOEXEC;
    CHECK(mount(NULL, LAB_SERVER "/dev/random", NULL, ro, NULL));
    CHECK(mount(NULL, LAB_SERVER "/dev/urandom", NULL, ro, NULL));
    CHECK(chroot(LAB_SERVER));
    CHECK(chdir("/"));
    struct rlimit limit;
    CHECK(getrlimit(RLIMIT_NOFILE, &limit));
    if (limit.rlim_cur > 65536)
        _exit(63);
    for (int fd = 4; (rlim_t)fd < limit.rlim_cur; fd++)
        close(fd);
    CHECK(setrlimit(RLIMIT_CORE, &(struct rlimit){0, 0}));
    CHECK(setrlimit(RLIMIT_NOFILE, &(struct rlimit){32, 32}));
    CHECK(setgroups(0, NULL));
    CHECK(setgid(LAB_UID));
    CHECK(setuid(LAB_UID));
    CHECK(prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0));
    CHECK(prctl(PR_SET_PDEATHSIG, SIGKILL));
    if (getppid() != parent)
        _exit(64);
    char *args[] = {"/fixture", NULL};
    char *env[] = {NULL};
    CHECK(execve(args[0], args, env));
    _exit(65);
}

static pid_t lab_start(void) {
    int fds[2];
    CHECK(pipe2(fds, O_CLOEXEC));
    pid_t parent = getpid();
    pid_t child = fork();
    CHECK(child);
    if (!child)
        lab_child(fds[1], parent);
    close(fds[1]);
    struct pollfd p = {fds[0], POLLIN, 0};
    char ready;
    int seen = poll(&p, 1, 6000);
    if (seen != 1 || read(fds[0], &ready, 1) != 1 || ready != 'R') {
        fprintf(stderr, "lab startup pipe %d %d\n", seen, (int)p.revents);
        kill(child, SIGKILL);
        int status;
        if (waitpid(child, &status, 0) == child)
            fprintf(stderr, "lab startup status %d\n", status);
        _exit(66);
    }
    close(fds[0]);
    fputs("lab https ready\n", stderr);
    return child;
}
