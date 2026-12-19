# Build and run the M60-D1 guest

This is a development lab for a **virtual TV**. It has no installer for
a television. Do not put these components on eMMC, a USB update drive
or recovery media. Keep a working physical TV out of the experiment.

## Host

The tested environment is x86-64 Linux in the Arch family, with unprivileged
user namespaces enabled. Use a regular desktop account. The scripts expect
system libraries in /usr/lib, Python in /usr/bin and writable SSD space in
/var/tmp. Allow about 4 GiB of temporary disk space per build, plus the
separate emulator build and source caches. Use the system Python with
PySide6 and Pillow. Set JOBS to reduce parallel compilation on smaller
machines. The default is the CPU count capped at 20 jobs.

| Purpose | Host tools |
| --- | --- |
| Build orchestration | Bash, GNU Make and coreutils, Python 3.11 or later, curl, Git, uv, bubblewrap |
| Kernel and host utilities | GCC and binutils, flex, bison, Perl, patch, pkgconf, LLVM and Clang with ARM support, LLD, OpenSSL development headers |
| Images and artwork | bsdtar, gzip, lz4, librsvg with rsvg-convert, Pillow |
| Rust | rustc and Cargo 1.99.1 for x86_64-unknown-linux-gnu |
| Visible lab | PySide6, a graphical desktop, glib2, a locally built Lumo TV Emulator |

The ARMv7 musl standard library is fetched into the private build inputs.
There is no need to install a Rust cross target or a system-wide ARM SDK.
The SDCC assembler, GCC cross compiler, device tree tools, fonts, bc and
libslirp come from the [locked inputs](../tools/sources.lock).

## From a clean checkout

Put the [Lumo TV Emulator](https://github.com/Dragonswithin/lumo-tv-emulator)
beside this checkout. Follow its
[build requirements](https://github.com/Dragonswithin/lumo-tv-emulator/blob/main/docs/BUILD.md).
Its CPU engines are needed only for visible guest tests and interactive
use. No stock firmware, TV backup or phone is needed.

~~~sh
git clone https://github.com/Dragonswithin/lumo-tv-emulator.git
git clone https://github.com/Dragonswithin/lumo-tv.git
make -C lumo-tv-emulator fetch
make -C lumo-tv-emulator engines
cd lumo-tv
make fetch
make build
make run
~~~

Set LUMO_EMULATOR to an absolute path if the emulator lives elsewhere.
Use LUMO_SOURCES to relocate this project's ignored sources directory.
Keep it separate from any private TV files. The default cache is sources/
inside this checkout. It contains the ten archives, vendored Cargo
dependencies and host-only virtual phone libraries.

**make fetch** is the network step for this project. It checks archive
lengths and SHA-256 values, uses Cargo.lock for Rust sources and installs
hashed Python wheels into the cache. No system Python packages change.

**make build** checks the inputs again and compiles inside a fresh
bubblewrap namespace with no network and a private /dev. The kernel,
U-Boot, controller and static init are assembled from source. A failed
build leaves the previous outputs alone. Only build/m60/ is retained,
with seven components and a SHA-256 manifest. The directory contains
neither a complete card nor a bootable update package. Rebuild after
editing guest code. Repeated runs reuse the verified build.

**make run** opens a visible window. Wait for the sunrise screen.
Use the three controls under the TV. Volume + or Volume − moves the
highlight, Input confirms, and a second Input backs out. On the virtual
phone choose the same connection, tap **Add a TV**, enter the four
displayed digits and tap **Pair**. No infrared is needed. Press Right
and OK to select HDMI-2. The current input is a UI state. Menu opens
the story behind Light and Charm.

Hold Input for about two seconds to replace a paired phone, or hold it
again to keep the first one. The virtual phone changes roles for that
test. Closing the window discards the entire guest, including keys,
pairing, volume and input selection.

## Targeted checks

Keep each guest run visible. Use the check for the change under test.
These are first-pass software checks only. None opens an actual radio,
attaches a USB device or writes to a television.

| Command | Scope |
| --- | --- |
| `make test` | Host Rust checks for controls, pairing and protocol handling |
| `make check-panel` | Both rear Volume contacts, Input, back and focus restoration |
| `make check-switch` | Cancel on TV and phone, switch transports and reconnect LE with fresh display PINs |
| `make check-wifi` | Pair and select HDMI-2 through the isolated LAN |
| `make check-bluetooth` | Discover the LE advertisement, pair and control with no LAN helper |
| `make check-hold` | Reopen and cancel replacement using only Input, then use the original phone |
| `make check-unmarked` | Omit the disposable RAM marker and check for a stop before U-Boot proper |
| `make check-fallback` | Corrupt the virtual primary FIT and check the reserve boot |
| `make check-corrupt` | Corrupt both virtual FITs and check that Linux does not start |

Pairing completion and hold checks compile a disposable copy of the
firmware using [a test-only PIN source](../lab/test_pin.rs). The test
supplies digits including a leading zero. It uses normal TLS, challenge
and authorization code paths. No test build is exported. Interactive
builds use [fresh random digits](../m60/init/pin.rs) and have no code
override. The panel, switching and boot checks use the interactive
build, so run make build first.

Builds, virtual cards and traces use private directories under /var/tmp.
Successful, failed and interrupted runs clean their temporary files.
The source cache and the most recent interactive build can be reused.
Never repoint either location at backups.
