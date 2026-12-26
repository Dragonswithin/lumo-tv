/* SPDX-License-Identifier: GPL-2.0-or-later */
/* The one account of Lumo's backup root login.
 *
 * Linked into the static Dropbear program ahead of the C library, so these
 * definitions replace its account lookups. The TV's account file is neither
 * read nor changed. Stock firmware gives root the shell /bin/false, which
 * Dropbear refuses, and Lumo must not edit that file.
 *
 * LUMO_SHELL is the shell of a login. The base has one of its own, see
 * start/src/login.rs.
 *
 * LUMO_ACCESS is the absolute directory of authorized_keys. As the home
 * directory it is also where Dropbear's owner and mode checks stop. It is
 * under /system because the TV makes /data writable by everyone at each
 * boot, so any program there could replace the whole directory. */
#include <pwd.h>
#include <shadow.h>
#include <string.h>

#ifndef LUMO_SHELL
#define LUMO_SHELL "/bin/sh"
#endif

static struct passwd root = {
    .pw_name = "root",
    .pw_passwd = "*", /* No password matches, and it is not blank. */
    .pw_gecos = "",
    .pw_dir = LUMO_ACCESS,
    .pw_shell = LUMO_SHELL,
};
static int listed;

struct passwd *getpwnam(const char *name)
{
    return strcmp(name, root.pw_name) == 0 ? &root : NULL;
}

struct passwd *getpwuid(uid_t id)
{
    return id == root.pw_uid ? &root : NULL;
}

struct spwd *getspnam(const char *name)
{
    (void)name;
    return NULL;
}

/* Dropbear accepts an account only if its shell is in this list. */
void setusershell(void)
{
    listed = 0;
}

char *getusershell(void)
{
    return listed++ ? NULL : root.pw_shell;
}

void endusershell(void)
{
}
