/* SPDX-License-Identifier: GPL-2.0-or-later
 * Names in place of the TV's libraries, for building only.
 *
 * Lumo's small programs use libraries that belong to the TV and are not
 * part of Lumo. The linker only has to know which library has which name.
 * build.sh makes one empty library for each of these lists. They run nothing
 * and never reach a TV. A name that is missing here stops the build, so the
 * lists also say exactly what Lumo expects from the TV.
 */
    .macro names first, rest:vararg
    .globl \first
    .type \first, %function
\first:
    .ifnb \rest
    names \rest
    .endif
    .endm

    .text
#if defined(SERVICE)
    names Dsl_REST_Init, Dsl_REST_SetNotifyFunc, Dsl_REST_Get, Dsl_REST_Set
#elif defined(GRAPHICS)
    names DirectFBInit, DirectFBCreate
#elif defined(CONNECTION)
    names Tplf_CONMGR_Init, Tplf_CONMGR_SwitchSource
#elif defined(PICTURE)
    names Tplf_VCTRL_Init, Tplf_VCTRL_GetSignalFormat
    names Tplf_VCTRL_GetPictureMode, Tplf_VCTRL_GetOriginalPictureMode
#elif defined(TOOLS)
    /* Lumo calls nothing here. The libraries CONNECTION and PICTURE need it. */
    names trid_debug_log
#elif defined(LIBC)
    names __libc_start_main, __errno_location, getpid, getppid, prctl
    names open, close, dup, dup2, ioctl, poll, unlink
    names socketpair, send, sendmsg, recv, mmap64, munmap
    names snprintf, strlen, strnlen, strspn, strstr, memcpy, memset
#endif
    udf #0
    .section .note.GNU-stack, "", %progbits
