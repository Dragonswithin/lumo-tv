/* SPDX-License-Identifier: GPL-2.0-or-later
 * What Lumo uses of the TV's own libraries.
 *
 * None of them came with headers for others. These declarations are written
 * from scratch. They hold only names, positions and numbers, which a program
 * needs in order to call the library at all. bridge.c uses the first part,
 * window.c the next two and color.c the last one. stand_in.S has the same names
 * for building, lab.c for tests.
 */
#ifndef LUMO_TV_H
#define LUMO_TV_H
#include <stddef.h>

/* libDslRestClient.so, the way to the settings service in the TV's main
 * program. Each function returns 0 if the call itself worked. `status` is then
 * the service's own answer, or not 0 after 30 seconds without one. The library
 * returns TV_PASSED_ON for a change. It can also return a number of its own
 * along with a refusal of the service.
 *
 * `text` of a notice ends with a zero and has at most `size` letters. The two
 * kinds of notices come on two threads of the library.
 *
 * Dsl_REST_Reset is left out on purpose. It frees memory that all programs of
 * the TV share, although it belongs to the calling thread. */
enum { TV_PASSED_ON = -9999, TV_ALIVE = 8 };
typedef void (*tv_notice)(unsigned type, const char *text, unsigned size);
extern int Dsl_REST_Init(int, int);
extern int Dsl_REST_SetNotifyFunc(tv_notice, int kind);
extern int Dsl_REST_Get(const char *path, size_t, const char *options, size_t,
                        int *status, char **value, size_t *size);
extern int Dsl_REST_Set(const char *path, int, const char *value, int,
                        int *status, char **detail, int *size);

/* libdirectfb-1.4.so.0. An object is a table of functions, and each takes the
 * object first. The library is free software (LGPL-2.1-or-later), and its
 * version 1.4.2 has these positions. Unused ones have no name here. */

struct tv_picture {
    void *before[3];
    int (*release)(struct tv_picture *);
    void *unused4[2];
    int (*size)(struct tv_picture *, int *width, int *height);
    void *unused7;
    int (*format)(struct tv_picture *, unsigned *);
    void *unused9[4];
    int (*lock)(struct tv_picture *, unsigned access, void **pixels, int *pitch);
    void *unused14;
    int (*unlock)(struct tv_picture *);
    int (*flip)(struct tv_picture *, const void *region, unsigned);
};

struct tv_window {
    void *before[3];
    int (*release)(struct tv_window *);
    void *unused4[5];
    int (*picture)(struct tv_window *, struct tv_picture **);
    void *unused10[11];
    int (*opacity)(struct tv_window *, unsigned char);
    void *unused22[10];
    int (*raise)(struct tv_window *);
};

struct tv_window_form {
    unsigned given, kind;
    int width, height;
    unsigned format;
    int x, y;
    unsigned picture_kind, parent, options, level;
    unsigned long unused11[2];
};

struct tv_layer {
    void *before[3];
    int (*release)(struct tv_layer *);
    void *unused4[26];
    int (*window)(struct tv_layer *, const struct tv_window_form *, struct tv_window **);
};

struct tv_screen {
    void *before[3];
    int (*release)(struct tv_screen *);
    void *unused4[9];
    int (*layer)(struct tv_screen *, unsigned, struct tv_layer **);
};

enum {
    /* tv_window_form.given: size, format, place, options and level. */
    TV_GIVEN = 2 | 4 | 8 | 16 | 32 | 256 | 512,
    TV_ARGB = 4295684,
    /* The window takes no key of the TV's own remote. */
    TV_NO_INPUT = 4096,
    /* Above the windows of the TV's apps. */
    TV_UPPER = 1,
    TV_WRITE = 2,
};

extern int DirectFBInit(int *, char ***);
extern int DirectFBCreate(struct tv_screen **);

#define TV_AT(type, name, word) \
    _Static_assert(offsetof(struct type, name) == (word) * sizeof(void *), #type "." #name)
TV_AT(tv_screen, layer, 13);
TV_AT(tv_layer, window, 30);
TV_AT(tv_window, picture, 9);
TV_AT(tv_window, opacity, 21);
TV_AT(tv_window, raise, 32);
TV_AT(tv_picture, size, 6);
TV_AT(tv_picture, format, 8);
TV_AT(tv_picture, lock, 13);
TV_AT(tv_picture, unlock, 15);
TV_AT(tv_picture, flip, 16);
#undef TV_AT

/* libtplfconmgrClient.so, the way to the program that connects a source of
 * picture and sound to the screen. It calls libUtility.so without naming it.
 * Both functions return 0 if they worked. The second one returns before the
 * connection has changed. `who` only appears in the TV's log. */
enum {
    /* What the TV's browser says it is. */
    TV_AN_APP = 0xdeadbeaa,
    /* The large picture, not a small one inside it. */
    TV_LARGE = 0,
    /* All apps together are one source. Each input is another. */
    TV_APPS = 802,
};
extern int Tplf_CONMGR_Init(int *, char ***);
extern int Tplf_CONMGR_SwitchSource(unsigned who, int picture, int source);

/* libtplfavctrlClient.so, the way to the program that shapes the picture. It
 * also calls libUtility.so without naming it. All functions return 0 if they
 * worked. Otherwise the number that they have written means nothing. The first
 * one waits until that program is there. `who` is what the library calls
 * itself, because that is allowed to ask everything. */
enum { TV_ITSELF = 0xfffffffe };
enum {
    /* Encodings come in groups of three, for 8, 10 and 12 bits: RGB, 4:4:4,
     * 4:2:2 and 4:2:0. From this number on the TV knows none. */
    TV_NO_ENCODING = 12,
    /* The first picture mode that belongs to the owner. The six before it are
     * the TV's own, and the last of those is Computer. */
    TV_OWN_MODES = 6,
};
/* The library counts its calls in this file, by the number of the process. */
#define TV_NOTES "/tmp/VCtrlClient.%d"
extern int Tplf_VCTRL_Init(int *, char ***);
extern int Tplf_VCTRL_GetSignalFormat(unsigned who, int *encoding);
extern int Tplf_VCTRL_GetPictureMode(unsigned who, int picture, int *mode);
extern int Tplf_VCTRL_GetOriginalPictureMode(unsigned who, int picture, int mode, int *original);
#endif
