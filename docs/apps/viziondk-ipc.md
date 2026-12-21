# viziondk IPC libraries

The `viziondk.sx7` image (APP_VER `SX7A-4.1.420.5`) is a bundle of
Vizio's shared middleware libraries rather than a program: nothing in it
executes on its own. It ships the IPC transport that other Vizio
processes link against, in a dual-toolchain layout — a
`system/{clang,gcc}` pair of directories holding the same library source
built twice: once with the Chromium OS clang 9 toolchain against libc++,
once with GCC 4.9.2 against libstdc++. Consumers must match their
toolchain's ABI; a gcc-ABI process cannot link the clang-ABI build.

## What each library does

| Library | Role |
| --- | --- |
| `libipc.so` | The transport itself: System V IPC (message queues + shared memory) |
| `libvizioipc.so` | gcc-side alias: exports the identical symbol set to the gcc `libipc.so` (soname-only rename) |
| `libstorage-client.so` | Key-value store layered on top of the Broker |
| `libmedia_state_client/server.so` | Media-state request/response pair |
| `libsentry.so` | Error reporting (sentry-native); the clang build embeds a Breakpad/Minidump backend, the gcc build is API-only |
| `libshim_lib.so` | Vizio's "VS" app-framework NDK surface, with an embedded WebSocket client |
| `libfmt.so.7.0.1` | fmt formatting library, pinned at 7.0.1 |

## Transport model

`libipc` provides two abstractions over System V IPC:

- **MessageQueue** — a named SysV message queue. `initialize(name)`
  derives a key from the queue name via an internal string hash, then
  calls `msgget(key, IPC_CREAT|IPC_EXCL|0666)`. `push` sends with
  `IPC_NOWAIT` when non-blocking; `pop` receives with a payload cap of
  1020 bytes.
- **Broker** — topic publish/subscribe on top of message queues. Topic
  names are mapped to numeric type IDs through a lazy bidirectional map.
  A waiting client blocks across a set of queue IDs with a deadline.

The name-to-key hash is simple and identical in both toolchain builds
(so it is source-level, not a toolchain artifact): start with the string
length, then per byte `h = h*37 + c` followed by `h += h >> 5`. Queue
keys land in the low 2 GiB of the IPC key space.

`Broker::generateQueueName(name, id)` — exported but called by no
extracted binary — appends `":" + std::to_string(id)` to the given name.
Its semantics were settled from the function bodies of both builds, which
agree.

## Who uses it (live observation, 2026-12-20)

The deployed `/system/bin/viziondk/` matches the pulled image. The IPC
libraries are not in `/system/lib`; each consumer finds them through its
own RUNPATH:

- The **gcc** build is mapped by `install_manager`, `viziosdkd` and the
  `manage` control-plane process.
- The **clang** build is mapped by the entire conjure browser tree
  (browser, zygote, renderers, GPU process) — the browser-side half of
  the VizioConnection bridge described in
  [browser-stacks.md](browser-stacks.md).
- No live process was observed mapping `libshim_lib`,
  `libstorage-client`, `libmedia_state_*` or `libsentry` at sample time;
  those consumers are either absent at that moment, loaded on demand, or
  not present in this firmware's user space.