// SPDX-License-Identifier: GPL-2.0-or-later
// The process of the page and the one of the network, in the places of WebKit's own two programs. Those
// only call the same functions of the library, but WebKit names their connection as an argument, so they
// can't start before the view asks for them. This one starts with the visit. The loader has already
// resolved the whole library when main() begins, while the view still does the same for itself.
//
// launch.c starts it inside its finished sandbox, with the listening socket as number 3. relay.c in the
// view's sandbox brings the connection. The user number says which of the two processes this is. That of
// the network has another one for a website, see ipc.h.
#include "ipc.h"

int page_process(int argc, char **argv) __asm__("_ZN6WebKit14WebProcessMainEiPPc");
int network_process(int argc, char **argv) __asm__("_ZN6WebKit18NetworkProcessMainEiPPc");

int main(int argc, char **argv) {
    int role = getuid() == WEBSITE_UID ? NET : (int)getuid() - UI_UID;
    if (argc != 1 || (role != WEB && role != NET) || prctl(PR_GET_SECCOMP) != 2)
        return 31;
    // It stays open until this process ends, which is how the relay notices that.
    int channel = accept4(3, NULL, NULL, SOCK_CLOEXEC);
    CHECK(channel);
    close(3);
    if (peer_uid(channel) != UI_UID)
        return 56;
    uint64_t ident = 0;
    int connection = -1;
    transfer(channel, &connection, &ident, 0);
    char id[24], number[12];
    snprintf(id, sizeof id, "%" PRIu64, ident);
    snprintf(number, sizeof number, "%d", connection);
    char *args[] = {argv[0], id, number, NULL};
    if (send(channel, "Y", 1, MSG_NOSIGNAL) != 1)
        return 57;
    return role == WEB ? page_process(3, args) : network_process(3, args);
}
