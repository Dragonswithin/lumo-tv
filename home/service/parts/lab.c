/* SPDX-License-Identifier: GPL-2.0-or-later
 * The TV's libraries as home/service/lab.py needs them, for a PC only.
 *
 * SERVICE is the way to the settings service. The service itself is in lab.py,
 * at the other end of /lab/tv. One connection carries calls and one notices,
 * a packet for each. Like the original, it prints to standard output, calls
 * back on threads of its own, and hands out memory that it uses again. The
 * status -1 comes with a number of the library, as on the TV. Two statuses that
 * no TV has make a question fail in the library itself: BROKEN, and UNASKED,
 * which leaves everything untouched.
 *
 * GRAPHICS has one window. Its memory is the file /lab/screen, with rows that
 * are longer than a picture. Each step becomes a line in /lab/glass. A word in
 * /lab/fault makes the step of that name fail, and its line says so. The
 * connection for picture and sound is here as well, although the TV has a
 * library of its own for it.
 *
 * PICTURE has the numbers of /lab/color: the encoding, the picture mode and the
 * one that it was made from. A question whose number is below 0 fails and writes
 * nonsense, like the original. Without the file the start fails. With `stuck` in it,
 * the start or the next question never ends. Each start becomes a line in
 * /lab/colors, and like the original it leaves a file in /tmp.
 *
 * CHECKS belongs into Lumo's small programs themselves, which are built with the
 * compiler's checks here. A memory error ends them and leaves a report in /lab.
 */
#include "tv.h"
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

#if defined(CHECKS)
const char *__asan_default_options(void) { return "log_path=/lab/memory:detect_leaks=0"; }
const char *__ubsan_default_options(void) { return "log_path=/lab/memory:print_stacktrace=1"; }

#elif defined(SERVICE)
#include <pthread.h>

enum { BROKEN = 77, UNASKED = 78 };
static int calls = -1, notices = -1;
static tv_notice heard[2];
static pthread_mutex_t one = PTHREAD_MUTEX_INITIALIZER;
static char answer[80000];

static int reach(const char *role) {
    struct sockaddr_un tv = {.sun_family = AF_UNIX, .sun_path = "/lab/tv"};
    int fd = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0);
    if (fd < 0 || connect(fd, (struct sockaddr *)&tv, sizeof(tv)) ||
        send(fd, role, strlen(role), MSG_NOSIGNAL) < 0) return -1;
    return fd;
}

/* A packet has the kind of the notice as a letter, and then its text. */
static void *listen_to(void *unused) {
    char packet[20000];
    ssize_t size;
    (void)unused;
    while ((size = recv(notices, packet, sizeof(packet) - 1, 0)) > 0) {
        packet[size] = 0;
        unsigned type = (unsigned)(packet[0] - '0');
        char *text = strdup(packet + 1);
        heard[type == TV_ALIVE](type, text, (unsigned)size - 1);
        memset(text, '#', (size_t)size - 1);
        free(text);
    }
    return NULL;
}

int Dsl_REST_Init(int a, int b) {
    if (a || b) return 1;
    calls = reach("calls");
    return calls < 0;
}

int Dsl_REST_SetNotifyFunc(tv_notice notice, int kind) {
    heard[kind] = notice;
    if (!heard[0] || !heard[1]) return 0;
    pthread_t thread;
    notices = reach("notices");
    return notices < 0 || pthread_create(&thread, NULL, listen_to, NULL);
}

/* The answer starts with the status and a blank. */
static size_t ask(char kind, const char *path, size_t length, const char *value, size_t size,
                  int *status) {
    char packet[10000];
    int used = snprintf(packet, sizeof(packet), "%c%.*s\n%.*s", kind, (int)length, path, (int)size, value);
    printf("a message of the library with %s in it\n", packet);
    fflush(stdout);
    if (send(calls, packet, (size_t)used, MSG_NOSIGNAL) != used) abort();
    ssize_t got = recv(calls, answer, sizeof(answer) - 1, 0);
    if (got < 1) pause();
    answer[got] = 0;
    char *text;
    *status = (int)strtol(answer, &text, 10);
    size_t left = (size_t)(answer + got - ++text);
    memmove(answer, text, left + 1);
    return left;
}

int Dsl_REST_Get(const char *path, size_t length, const char *options, size_t none, int *status,
                 char **value, size_t *size) {
    if (*options || none || path[length]) abort();
    int said;
    pthread_mutex_lock(&one);
    size_t left = ask('G', path, length, "", 0, &said);
    pthread_mutex_unlock(&one);
    if (said == UNASKED) return 1;
    *value = left ? answer : NULL;
    *size = left;
    *status = said == BROKEN ? 0 : said;
    return said == BROKEN ? 5 : said == -1 ? -2 : 0;
}

int Dsl_REST_Set(const char *path, int length, const char *value, int size, int *status,
                 char **detail, int *count) {
    if (*detail || *count > 0 || path[length] || value[size]) abort();
    pthread_mutex_lock(&one);
    ask('S', path, (size_t)length, value, (size_t)size, status);
    pthread_mutex_unlock(&one);
    return TV_PASSED_ON;
}

#elif defined(GRAPHICS)
enum { WIDTH = 1920, HEIGHT = 1080, PITCH = 8192 };
static unsigned char *screen;
static int locked;

static int step(const char *name, int value) {
    char fault[32] = "", line[64];
    int fd = open("/lab/fault", O_RDONLY | O_CLOEXEC);
    if (fd >= 0) {
        if (read(fd, fault, sizeof(fault) - 1) < 0) abort();
        close(fd);
    }
    int fails = !strcmp(fault, name);
    if (!strncmp(fault, "stuck", 5) && !strcmp(fault + 6, name)) pause();
    fd = open("/lab/glass", O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0600);
    int size = fails ? snprintf(line, sizeof(line), "%s fails\n", name)
                     : snprintf(line, sizeof(line), "%s %d\n", name, value);
    if (fd < 0 || write(fd, line, (size_t)size) != size) abort();
    return close(fd) || fails;
}

static int measure(struct tv_picture *self, int *width, int *height) {
    (void)self;
    *width = WIDTH;
    *height = HEIGHT;
    return step("size", 0);
}

static int form(struct tv_picture *self, unsigned *format) {
    (void)self;
    *format = TV_ARGB;
    return 0;
}

static int lock(struct tv_picture *self, unsigned access, void **pixels, int *pitch) {
    (void)self;
    if (access != TV_WRITE || locked++) abort();
    *pixels = screen;
    *pitch = PITCH;
    return step("lock", 0);
}

static int unlock(struct tv_picture *self) {
    (void)self;
    if (!locked--) abort();
    return step("unlock", 0);
}

static int flip(struct tv_picture *self, const void *region, unsigned how) {
    (void)self;
    if (locked || region || how) abort();
    return step("flip", 0);
}

static int drop_picture(struct tv_picture *self) { (void)self; return step("picture gone", 0); }
static int drop_window(struct tv_window *self) { (void)self; return step("window gone", 0); }
static int raise_it(struct tv_window *self) { (void)self; return step("raise", 0); }
static int fade(struct tv_window *self, unsigned char to) { (void)self; return step("opacity", to); }

static struct tv_picture picture = {
    .release = drop_picture, .size = measure, .format = form, .lock = lock, .unlock = unlock, .flip = flip,
};
static int get_picture(struct tv_window *self, struct tv_picture **to) {
    (void)self;
    *to = &picture;
    return step("picture", 0);
}

static struct tv_window window = {
    .release = drop_window, .picture = get_picture, .opacity = fade, .raise = raise_it,
};
static int get_window(struct tv_layer *self, const struct tv_window_form *f, struct tv_window **to) {
    (void)self;
    if (f->given != TV_GIVEN || f->kind || f->width != WIDTH || f->height != HEIGHT || f->x || f->y ||
        f->format != TV_ARGB || f->options != TV_NO_INPUT || f->level != TV_UPPER || f->parent) abort();
    int fd = open("/lab/screen", O_RDWR | O_CREAT | O_CLOEXEC, 0600);
    if (fd < 0 || ftruncate(fd, PITCH * HEIGHT)) abort();
    screen = mmap(NULL, PITCH * HEIGHT, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    *to = &window;
    return screen == MAP_FAILED || step("window", 0);
}

static struct tv_layer layer = {.window = get_window};
static int get_layer(struct tv_screen *self, unsigned number, struct tv_layer **to) {
    (void)self;
    if (number) abort();
    *to = &layer;
    return 0;
}

static struct tv_screen all = {.layer = get_layer};
int DirectFBInit(int *count, char ***arguments) { return count || arguments; }
int DirectFBCreate(struct tv_screen **to) {
    /* The TV's own library finds nothing without these. */
    const char *names[] = {"DIRECTFBPATH", "DFBARGS", "FSARGS"};
    for (int i = 0; i < 3; ++i)
        if (!getenv(names[i])) return 2;
    *to = &all;
    return step("create", 0);
}

static int connected;
int Tplf_CONMGR_Init(int *count, char ***arguments) {
    if (count || arguments || connected) abort();
    return step("reach", 0) || !(connected = 1);
}

int Tplf_CONMGR_SwitchSource(unsigned who, int picture, int source) {
    if (!connected || who != TV_AN_APP || picture != TV_LARGE || source != TV_APPS) abort();
    return step("connect", source);
}

#elif defined(PICTURE)
enum { ENCODING, MODE, ORIGINAL, NONSENSE = 0x5a5a5a5a };
static int started;

/* One of the three numbers. Returns -1 if there is no file. */
static int look(int which, int *number) {
    char text[64] = "";
    int all[3], fd = open("/lab/color", O_RDONLY | O_CLOEXEC);
    if (fd < 0) return -1;
    if (read(fd, text, sizeof(text) - 1) < 0) abort();
    close(fd);
    if (!strncmp(text, "stuck", 5)) pause();
    if (sscanf(text, "%d %d %d", &all[ENCODING], &all[MODE], &all[ORIGINAL]) != 3) abort();
    *number = all[which];
    return 0;
}

static int say(int which, unsigned who, int *number) {
    if (!started || who != TV_ITSELF || look(which, number)) abort();
    if (*number >= 0) return 0;
    *number = NONSENSE;
    return 1;
}

int Tplf_VCTRL_Init(int *count, char ***arguments) {
    char notes[64];
    int unused, fd = open("/lab/colors", O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0600);
    if (count || arguments || started || fd < 0 || write(fd, "start\n", 6) != 6 || close(fd)) abort();
    if (look(ENCODING, &unused)) return 1;
    snprintf(notes, sizeof(notes), TV_NOTES, (int)getpid());
    fd = open(notes, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0600);
    if (fd < 0) abort();
    started = 1;
    return 0;
}

int Tplf_VCTRL_GetSignalFormat(unsigned who, int *encoding) { return say(ENCODING, who, encoding); }
int Tplf_VCTRL_GetPictureMode(unsigned who, int picture, int *mode) {
    if (picture != TV_LARGE) abort();
    return say(MODE, who, mode);
}

int Tplf_VCTRL_GetOriginalPictureMode(unsigned who, int picture, int mode, int *original) {
    int now;
    if (picture != TV_LARGE || look(MODE, &now) || mode != now) abort();
    return say(ORIGINAL, who, original);
}
#endif
