// SPDX-License-Identifier: GPL-2.0-or-later
#include "ipc.h"

/* One IPC pair for one preconfined WebKit process. No file, command or environment inputs. */
int main(int argc, char **argv) {
    if (getuid() != UI_UID || argc != 3 || prctl(PR_GET_SECCOMP) != 2 ||
        prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) != 1)
        return 31;
    int role = !strcmp(argv[0], HELPER "/WPEWebProcess")       ? WEB
               : !strcmp(argv[0], HELPER "/WPENetworkProcess") ? NET
                                                               : 0;
    if (!role)
        return 32;
    char *end = NULL;
    errno = 0;
    uint64_t id = strtoull(argv[1], &end, 10);
    if (errno || !id || *end)
        return 33;
    long num = strtol(argv[2], &end, 10);
    if (errno || num < 3 || num >= 512 || *end)
        return 34;
    int fd = num;
    check_ipc(fd);
    struct sockaddr_un a = where(paths[role]);
    int ch = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0);
    CHECK(ch);
    if (connect(ch, (struct sockaddr *)&a, sizeof a) < 0) {
        perror("No dedicated child available");
        return 35;
    }
    if (peer_uid(ch) != 0)
        return 36;
    transfer(ch, &fd, &id, 1);
    close(fd);
    char ok = 0;
    ssize_t res = recv(ch, &ok, 1, 0);
    if (res != 1 || ok != 'Y')
        return 37;
    // Remain as the WebKit child until the worker closes its lifetime socket.
    // The supervisor reaps all roles on the first exit.
    while (recv(ch, &ok, 1, 0) < 0 && errno == EINTR) {
    }
    close(ch);
    return 0;
}
