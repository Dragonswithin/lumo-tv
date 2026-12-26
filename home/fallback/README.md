# Backup root login

A small SSH server that gives the owner a second way into a TV that
already has root. It exists so that a Lumo change cannot lock the owner
out. It never obtains root and never changes the owner's own access. See
[keeping root access](../../docs/install.md#keeping-root-access).

[Lumo's base](../../base/README.md#two-logins) brings this server along, with a place for the keys and a shell
of its own. The one of the base runs on a TV. This page is about the server and about the line that
starts it beside the stock programs. **No TV has had that line yet.**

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

It keeps everything in `/system/lumo/access`: the owner's `authorized_keys`,
a host key made on that TV and its public half. The directory needs mode
0700 and the key file must not be writable by others, or every login is
refused. It has no PID file, since the owner's server may be Dropbear too
and use the same path.

```sh
lumo-hostkey -t ed25519 -f /system/lumo/access/host_key
lumo-fallback -p 2222 -r /system/lumo/access/host_key -D /system/lumo/access
```

**Keep the program and its keys out of `/data`.** The TV makes that
directory writable by every program at each boot. Any of them could then
replace the folder, and root would run the replacement at the next start.

A login gets a short, fixed environment. A few of the TV's own tools, such
as `curl`, first need `export LD_LIBRARY_PATH=/system/lib:/lib`.

The lab uses port 2222. The port and the installer are still open.

## Start with the TV

The stock system has no place for an owner's own startup programs. The
[startup line](../package/src/start.rs) goes into a stock startup script,
directly after `#!/bin/sh`. It is one background command:

- The script does not wait for it. A missing, damaged or hanging server
  does not stop the rest of the script.
- Its place does not depend on what the owner added to the script. Their
  lines stay as they are.
- Removing it restores the previous script byte for byte. If the exact
  line is not there, the script is left alone.

If the server stops later, nothing restarts it before the next boot.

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
| Stopping it | Everything in `/dev` stays. Dropbear deletes its PID file when it stops, so that setting must not name a real file. |
| Approval | A new login to either server can [approve a change](../package/README.md#approval-from-a-new-login). A connection from before the change cannot. |
| Startup line | A changed script starts the server and still does its own work. It does so too with a missing, empty, cut-off, hanging or failing server. |

An open session continues if the listener stops. Without its host key the
server does not start.

One difference from OpenSSH: Dropbear hangs up a terminal when the
client's input ends, so `ssh -tt tv command < /dev/null` stops early.
Commands without `-tt` and ordinary terminals are unaffected.

QEMU user mode cannot run the step in which Dropbear re-executes itself for
each connection. The server logs that and continues without it. In the
[running guest](../../docs/changes/home.md#rollback-in-the-running-guest),
on the stock kernel, it logged no such failure. There it listened on loopback
and let the owner in while their own login was blocked.

In four more boots of the guest the startup line started the server 1.69
seconds after the kernel. The TV's screens and service states matched an
unchanged boot, also with the server missing or cut in half. One further boot
with the cut server is excluded, because the TV's storage service stopped and
was replaced after 20 seconds. This emulator has
[done that with a stock startup](../../docs/changes/storage.md#following-the-first-retry),
and three other boots with the cut server did not show it. The cause is open.

[One command](../package/README.md#starting-the-backup-login-with-the-tv) has
also added this login to the running guest and removed it. The first removal
found a fault: an earlier build named `/dev/null` as its PID file and deleted
the device when it was stopped. The lab above now checks that.

Wi-Fi and a physical TV have not carried a login to this server.
