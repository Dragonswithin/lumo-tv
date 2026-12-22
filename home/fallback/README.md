# Backup root login

A small SSH server that gives the owner a second way into a TV that
already has root. It exists so that a Lumo change cannot lock the owner
out. It never obtains root and never changes the owner's own access. See
[keeping root access](../../docs/install.md#keeping-root-access).

**This is a lab build. Nothing installs or starts it on a TV yet.**

## What it is

[build.sh](build.sh) compiles [Dropbear](https://matt.ucc.asn.au/dropbear/dropbear.html)
2026.95 from its published source, without patches, as one static ARMv7
program of about 270 KB. Two files make it Lumo's:

- [localoptions.h](localoptions.h) compiles out passwords, port and agent
  forwarding, X11 and file transfer servers. Only a public key can log in,
  and no argument can change that.
- [account.c](account.c) supplies the one account, root. Stock firmware
  gives root the shell `/bin/false`, which Dropbear refuses. Lumo must not
  edit the TV's account file, so this program does not read it.

It keeps everything in `/data/lumo/access`: the owner's `authorized_keys`,
a host key made on that TV and its public half. The directory needs mode
0700 and the key file must not be writable by others, or every login is
refused. It writes no PID file, since the owner's server may be Dropbear
too and use the same path.

```sh
lumo-hostkey -t ed25519 -f /data/lumo/access/host_key
lumo-fallback -F -p 2222 -r /data/lumo/access/host_key -D /data/lumo/access
```

The lab uses port 2222. The port, the way to start at boot and the
installer are still open.

## Check it

```sh
make fetch-home-fallback
make check-home-fallback
```

The check needs the [rollback tools](../README.md#rollback-checks), bsdtar, iproute2
and subordinate user IDs for your account (`/etc/subuid`). It builds the
program twice and compares the bytes. [lab.py](lab.py) then runs it under an
emulated Cortex-A9 in private namespaces with loopback only. An OpenSSH
server stands for the owner's own access.

| Area | Checked |
| --- | --- |
| Logins | Ed25519, ECDSA and RSA keys run commands, a shell and a terminal as root, with the stock `/bin/false` account line and a `/data` that everyone can write. |
| Refusals | Another key, passwords, other accounts, forwarding in both directions and SFTP. |
| Key file | Wrong modes, an empty file and a missing file refuse every login. Repairing it needs no restart. |
| Owner's access | Their server answers beside it. Its files, the account file and the other PID file stay unchanged. The backup works with that server stopped. |
| Approval | A new login to either server can [approve a change](../package/README.md#approval-from-a-new-login). A connection from before the change cannot. |

An open session continues if the listener stops. Without its host key the
server does not start.

One difference from OpenSSH: Dropbear hangs up a terminal when the
client's input ends, so `ssh -tt tv command < /dev/null` stops early.
Commands without `-tt` and ordinary terminals are unaffected.

QEMU user mode cannot run the step in which Dropbear re-executes itself for
each connection. The server logs that and continues without it. The
[running guest](../../docs/changes/home.md#rollback-in-the-running-guest)
used the same program on the stock kernel and logged no such failure. There
it listened on loopback and let the owner in while their own login was
blocked. Wi-Fi and a physical TV have not carried a login to it.
