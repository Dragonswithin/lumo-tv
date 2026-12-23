/* SPDX-License-Identifier: GPL-2.0-or-later
 * lumo-color: asks the TV how the colors of its picture arrive, and which
 * picture mode shapes them.
 *
 * The TV's settings service says neither. Only a library of the TV does, which
 * asks the program that shapes the picture. The library may wait for that
 * program without an end, so it has a process of its own here, and Lumo's
 * manager can go on without an answer. This program changes nothing.
 *
 * Standard input is a stream socket to the manager, which holds the other end
 * (home/service/src/color.rs). Each byte is a question about this moment. The
 * answer has two bytes, with the TV's own numbers (tv.h):
 *   the encoding of the signal from the input in use
 *   the picture mode, or for one of the owner's the mode that it was made from
 * UNKNOWN stands for what the TV does not say.
 *
 * The end of the stream ends this program, and so does IDLE without a question.
 * The manager then starts it again when it needs it.
 */
#include "tv.h"
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <unistd.h>

enum { QUESTIONS = STDIN_FILENO, UNKNOWN = 255, IDLE = 60000 };

static int start(void) {
    char notes[sizeof(TV_NOTES) + 12];
    if (Tplf_VCTRL_Init(NULL, NULL)) return 0;
    /* The library keeps its file open and never looks for the name again. The
     * file would stay in the TV's memory after each start of this program. */
    snprintf(notes, sizeof(notes), TV_NOTES, (int)getpid());
    unlink(notes);
    return 1;
}

static unsigned char encoding(void) {
    int number = -1;
    int known = !Tplf_VCTRL_GetSignalFormat(TV_ITSELF, &number) && number >= 0 && number < TV_NO_ENCODING;
    return known ? (unsigned char)number : UNKNOWN;
}

static unsigned char mode(void) {
    int number = -1;
    int known = !Tplf_VCTRL_GetPictureMode(TV_ITSELF, TV_LARGE, &number);
    if (known && number >= TV_OWN_MODES)
        known = !Tplf_VCTRL_GetOriginalPictureMode(TV_ITSELF, TV_LARGE, number, &number);
    known = known && number >= 0 && number < TV_OWN_MODES;
    return known ? (unsigned char)number : UNKNOWN;
}

int main(void) {
    struct pollfd source = {.fd = QUESTIONS, .events = POLLIN};
    /* From here on this program ends with its manager. If the manager was faster, its
     * end of the socket is closed by now. The library may never look at that. */
    if (prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0)) return 1;
    if (poll(&source, 1, 0) < 0 || source.revents & POLLHUP) return 1;
    if (!start()) return 2;
    while (poll(&source, 1, IDLE) > 0) {
        unsigned char question;
        if (recv(QUESTIONS, &question, 1, 0) != 1) break;
        unsigned char answer[2] = {encoding(), mode()};
        if (send(QUESTIONS, answer, sizeof(answer), MSG_NOSIGNAL) != sizeof(answer)) return 3;
    }
    return 0;
}
