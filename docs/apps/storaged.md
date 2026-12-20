# storaged — application storage service

`/system/bin/vizios/storaged` manages storage sessions for apps.
It runs as `storaged 127.0.0.1` (verified from `/proc`)
under `/system/bin/vizios/storaged-launcher.sh`, started by
`StartStoraged.sh`. 3,451 functions in the decompiled sweep; it is a
C++ build with glibc exception/typeinfo strings and spdlog-style
`{}` format logging.

## Evidence

- Structured log strings map its supervision model:
  "Start storage server for {}", "Terminate storaged service",
  "Storage server instance count: {}", "mount: /dev {}",
  "unmount: /dev {}", "Monitor App Alive state: app={} not exist!
  Stopping storage server for {}", "[IPC] Received command:
  CMD_DEINITIALIZE", "[IPC] Notify Storage Server for app:{}",
  "Apply GID/UID change to storaged".
- The diagnostic about writing too often refers to the daemon's
  write-rate control. Neither the installed child cleanup fix nor the
  [launcher change](../changes/storage.md) alters that policy.
- Crypto: libgcry ("bad context type", "ciphertext doesn't match
  reference data", "decrypt returned no plaintext") — encrypted media
  or credential handling; LDAP strings ("Critical LDAP extension is
  unavailable") come from the bundled crypto/lib combo.
- Paths: `/data/storage`, `/data/`, `/dev/socket/logdw` (log daemon),
  plus the usual `/dev/*` node names from glibc noise.

## Daemon and launcher changes

The [December 16 service fix](../apps.md#existing-service-changes)
pauses the daemon's cleanup thread for 100 ms when there is no child
to collect. The ordinary wait for a running child is intact. The saved
TV binary already includes that edit.

The [launcher installed on December 20](../changes/storage.md#physical-installation)
keeps the initial five-second delay and then waits for the daemon.
The earlier shell started a new sleep process every five seconds.
A 15-second HDMI-5 sample after restart saw one launcher supervising one
daemon and no recurring sleep process. The independent [daemon fix](../apps.md#existing-service-changes)
remained in place. Either rollback must preserve the other file.

## What the client check covered

In [two offline guests](../changes/storage.md#storage-sessions-and-standby),
one process wrote and read back a synthetic value. Another process
read it again after disconnect. Each had its own worker. Both guests
entered standby after the last worker exited. The test uses the
stock SDK with a substitute UI callback and an explicit disconnect.
USB playback, network storage and retail app behavior remain open.
