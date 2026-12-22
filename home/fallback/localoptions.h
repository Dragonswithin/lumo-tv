/* SPDX-License-Identifier: GPL-2.0-or-later */
/* Dropbear build choices for Lumo's backup root login (README.md).
 *
 * Only a public key can log in. Passwords, forwarding and file transfer
 * servers are compiled out, so no argument can turn them on. */
#define DROPBEAR_SVR_PASSWORD_AUTH 0
#define DROPBEAR_SVR_PAM_AUTH 0
#define DROPBEAR_SVR_PUBKEY_AUTH 1
#define DROPBEAR_SVR_LOCALTCPFWD 0
#define DROPBEAR_SVR_REMOTETCPFWD 0
#define DROPBEAR_SVR_LOCALSTREAMFWD 0
#define DROPBEAR_SVR_AGENTFWD 0
#define DROPBEAR_X11FWD 0
#define DROPBEAR_SFTPSERVER 0
#define DO_MOTD 0

/* No PID file. The owner's server may also be Dropbear and use the usual name.
 * Dropbear creates this file when it starts and deletes it when it is stopped,
 * so it must not name a real file such as /dev/null. Nobody can create or
 * delete a name below a file. */
#define DROPBEAR_PIDFILE "/dev/null/pid"

/* Where the stock system keeps its programs. */
#define DEFAULT_PATH "/system/bin:/system/usr/bin:/bin:/sbin"
#define DEFAULT_ROOT_PATH DEFAULT_PATH

/* Unauthenticated connections: per address, in total, and seconds each. */
#define MAX_UNAUTH_PER_IP 3
#define MAX_UNAUTH_CLIENTS 6
#define AUTH_TIMEOUT 60
