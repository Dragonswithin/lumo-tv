/* SPDX-License-Identifier: GPL-2.0-or-later
 * lumo-window: puts the pictures of Lumo Home on the TV's screen.
 *
 * Only the TV's own graphics library can draw above an input or an app. This
 * program opens one window with it, as large as the screen, above the TV's
 * apps and below nothing. The window takes no keys. It is not visible until
 * the first picture, and again after each order to hide it.
 *
 * It can also do what every app of the TV does when it opens: connect the
 * screen to the TV's apps instead of an input. src/launcher.rs says when.
 *
 * Standard input is a stream socket to Lumo's manager, which holds the other
 * end (home/service/src/window.rs). An order has one letter and a number:
 *   'S' number (4) and then a picture of 1920 x 1080 pixels, each with a byte
 *       for blue, green, red and 255
 *   'H' number (4) hides the window
 *   'T' number (4) takes the TV's connection for picture and sound
 * The same five bytes come back once the order is carried out. The manager
 * sends the next order only after that.
 *
 * Each picture arrives completely before the window's memory is locked, because
 * other programs may have to wait for it. The end of the stream, or any error,
 * ends this program, and the window goes with it.
 */
#include "tv.h"
#include <errno.h>
#include <signal.h>
#include <stdint.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <unistd.h>

enum { WIDTH = 1920, HEIGHT = 1080, ROW = WIDTH * 4, PICTURE = ROW * HEIGHT };
enum { ORDERS = STDIN_FILENO, ORDER = 5 };

/* The TV's C library has a shorter offset in its plain mmap than the headers
 * here. This one is the same in both. */
extern void *mmap64(void *, size_t, int, int, int, int64_t);

static struct tv_window *window;
static struct tv_picture *picture;

/* Returns 0 at the end of the stream or after an error. */
static int take(unsigned char *to, size_t size) {
    while (size) {
        ssize_t got = recv(ORDERS, to, size, 0);
        if (!got || (got < 0 && errno != EINTR)) return 0;
        if (got > 0) to += got, size -= (size_t)got;
    }
    return 1;
}

static int start(void) {
    struct tv_window_form form = {
        .given = TV_GIVEN,
        .width = WIDTH,
        .height = HEIGHT,
        .format = TV_ARGB,
        .options = TV_NO_INPUT,
        .level = TV_UPPER,
    };
    struct tv_screen *screen;
    struct tv_layer *layer;
    int width = 0, height = 0;
    unsigned format = 0;
    if (DirectFBInit(NULL, NULL) || DirectFBCreate(&screen) || screen->layer(screen, 0, &layer) ||
        layer->window(layer, &form, &window) || window->picture(window, &picture) ||
        picture->size(picture, &width, &height) || picture->format(picture, &format)) return 0;
    return width == WIDTH && height == HEIGHT && format == TV_ARGB;
}

static int copy(const unsigned char *from) {
    void *to = NULL;
    int pitch = 0;
    if (picture->lock(picture, TV_WRITE, &to, &pitch)) return 0;
    int valid = to && pitch >= ROW;
    for (int y = 0; valid && y < HEIGHT; ++y)
        memcpy((unsigned char *)to + (size_t)pitch * (size_t)y, from + (size_t)ROW * (size_t)y, ROW);
    return !picture->unlock(picture) && valid;
}

/* The pages of the copy go back to the TV after each picture. */
static int show(void) {
    unsigned char *all =
        mmap64(NULL, PICTURE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (all == MAP_FAILED) return 0;
    int done = take(all, PICTURE) && copy(all) && !picture->flip(picture, NULL, 0) &&
               !window->opacity(window, 255) && !window->raise(window);
    return !munmap(all, PICTURE) && done;
}

/* If this fails, everything else goes on as before. The library only starts when
 * it is needed for the first time. */
static void take_over(void) {
    static int ready;
    if (!ready) ready = !Tplf_CONMGR_Init(NULL, NULL);
    if (ready) Tplf_CONMGR_SwitchSource(TV_AN_APP, TV_LARGE, TV_APPS);
}

static int carry_out(char order) {
    switch (order) {
    case 'S': return show();
    case 'H': return !window->opacity(window, 0);
    case 'T': take_over(); return 1;
    default: return 0;
    }
}

int main(void) {
    pid_t manager = getppid();
    if (prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0) || getppid() != manager) return 1;
    if (!start()) return 2;
    unsigned char order[ORDER];
    while (take(order, ORDER)) {
        if (!carry_out((char)order[0]) || send(ORDERS, order, ORDER, MSG_NOSIGNAL) != ORDER)
            return 3;
    }
    window->opacity(window, 0);
    picture->release(picture);
    window->release(window);
    return 0;
}
