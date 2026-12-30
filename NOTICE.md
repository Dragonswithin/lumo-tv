# Licensing and attribution

SPDX-License-Identifier: GPL-2.0-or-later

The original Lumo TV code, documentation and artwork are free software.
You may redistribute or modify them under the GNU General Public License
version 2 or, at your option, any later version. See [LICENSE](LICENSE).
There is no warranty, including the implied warranties of merchantability
or fitness for a particular purpose.

Upstream sources, context in patches and files with their own notices
retain their licenses. Changes to upstream files are also available under
the applicable upstream terms. Separate programs built by the project
retain their respective licenses. Review the corresponding source and
notice requirements before redistributing any build.

Lumo TV is an independent project. VIZIO and other product names belong
to their respective owners.

## Input and app manager

The [Rust application](manager/) uses libc, Serde and serde_json.
[Cargo.lock](manager/Cargo.lock) identifies the exact dependencies.
The example statuses are synthetic. The application includes no
stock executable, firmware image or recovered program text.

The [Home package lab](home/package/README.md) uses ring for Ed25519
signatures and SHA-256. Its [lockfile](home/package/Cargo.lock)
records the dependencies. The lab generates temporary test identities
and distributes no signing keys or installation packages.

## Lumo Player

The optional [Player](player/) uses [Symphonia](https://github.com/pdeljanov/Symphonia)
under the Mozilla Public License 2.0 to read music. The
[Player lockfile](player/Cargo.lock) identifies each upstream crate,
version and source checksum. `make fetch-player-roots` retrieves the
unaltered Rust sources and their notices under `sources/vendor`.

For Opus music, the ARM build links Xiph’s [libopus](https://opus-codec.org/)
statically under the [three-clause BSD license](https://opus-codec.org/license/).
The [build script](tools/player-opus.sh) uses the fixed-point decoder
with NEON and the musl headers. `make fetch-player-roots` also retrieves
the [pinned archives](tools/sources.lock) under `sources`. Each private
build includes the upstream `COPYING` with the CA bundle notice.
On the TV, both ship in `etc/licenses/Player-CA-COPYRIGHT`. Host tests
use the system libopus development package.

## Stock userspace tools

The [offline review tool](tools/stock_review.py) uses the Python standard
library. The [Settings](examples/settings.csv), [HDMI-5](examples/hdmi5-repeat.csv),
[rapid input](examples/quick-audio.csv) and [rollback](examples/rollback.csv)
records contain redacted emulator measurements. The
[TV observations](examples/m60-tv.json) contain redacted counts and
camera measurements. The [local builder](tools/m60_files.py) needs
the user's own original files. Its outputs retain vendor content and
must stay private. The [earlier source guides](docs/reproduce.md#earlier-work-in-order)
include no device backup or firmware image. The
[process sample](examples/processes.csv) uses synthetic data.
The project supplies no SmartCast system files,
credentials or proprietary update packages. Existing vendor software
and services remain subject to their own terms.

## Additional source components

The following notices cover source files, optional dependencies and
test material present in this checkout. The offline review command
does not build or run these components.

| Component | Role and license |
| --- | --- |
| [Linux](https://www.kernel.org/) | The kernel, SX7 base tree and Linux platform code use GPL-2.0-only. The MAC patch follows the kernel source license. |
| [U-Boot](https://www.denx.de/wiki/U-Boot) | Boot stages and host image tools. Respect each file's SPDX terms, including the original terms for context in the host compatibility patch. |
| [SDCC](https://sdcc.sourceforge.net/) | The assembler and linker build the original C52 code. They run only on the host. |
| [Rust](https://www.rust-lang.org/) and [musl](https://musl.libc.org/) | The static init uses the target standard library and the dependencies in m60/Cargo.lock. The fetched crate sources retain their notices and licenses. |
| [FFmpeg](https://ffmpeg.org/download.html) and [musl](https://musl.libc.org/releases.html) | The guest's separate ARM decoder links static FFmpeg libraries built with MP4, H.264 and AAC support under LGPL-2.1-or-later. The [MOV channel layout fix](m60/media/ffmpeg-chnl.patch) uses the same terms. The decoder uses the musl headers and target runtime. The image includes /FFmpeg-LICENSE and /musl-COPYRIGHT. See [the build script](tools/decoder.sh) and [pinned sources](tools/sources.lock). |
| [QuickJS](https://bellard.org/quickjs/) | The isolated ARM document helper links the MIT-licensed JavaScript engine and musl. The build keeps QuickJS-LICENSE beside the executable. The [runtime](m60/web/runtime.c) and [document profile](m60/web/document.js) are Lumo code. |
| [Dropbear](https://matt.ucc.asn.au/dropbear/dropbear.html) and [musl](https://musl.libc.org/) | The [backup root login](home/fallback/README.md) is an unpatched static ARM build under Dropbear's MIT-style license, with its bundled LibTomCrypt and LibTomMath. The build keeps Dropbear-LICENSE, which includes both libraries' terms, and musl-COPYRIGHT beside the program. |
| [OpenSSL](https://openssl-library.org/) | The host command-line tool signs disposable development catalogs. The Rust guest verifies signatures with ring. |
| [DejaVu](https://dejavu-fonts.github.io/) | The build turns a small subset of DejaVu Sans into glyph masks. It places the accompanying license at /DejaVu-LICENSE in the initramfs. |
| [Time zone database](https://www.iana.org/time-zones) | The [clocks of the world](base/src/clock/zones.rs) follow the rules of this public domain database. A test on the host compares them with a pinned release. |
| [Lumo TV Emulator](https://github.com/Dragonswithin/lumo-tv-emulator) | The virtual Ethernet, HDMI test sources, receiver, converter and amplifier interfaces follow the GPL-2.0-or-later emulator. |
| [libslirp](https://gitlab.freedesktop.org/slirp/libslirp), [Bumble](https://google.github.io/bumble/) and [PySide6](https://doc.qt.io/qtforpython-6/) | Host-side virtual networking, Bluetooth and display. Their packages keep their original terms. |
| [FFmpeg host libraries](https://ffmpeg.org/) | The emulator's optional HEVC model links the host's libavcodec and libavutil for virtual 4K playback. These libraries stay on the host and are separate from the guest's ARM build. |
| [Jellyfin Android](https://github.com/jellyfin/jellyfin-android/releases/tag/v2.7.3) | The optional sender uses the separately downloaded, unmodified libre APK in a disposable phone emulator. The phone screenshot shows the release app with generated library entries. The TV image includes no APK or Android SDK. |
| [Jellyfin](https://github.com/jellyfin/jellyfin) and [Jellyfin FFmpeg](https://github.com/jellyfin/jellyfin-ffmpeg) | Optional host-only media tests use separately fetched upstream distributions with their own notices and licenses. The guest contains neither distribution. |
| [Navidrome](https://github.com/navidrome/navidrome) | An optional host-only music test runs the separately fetched, unmodified release under GPL-3.0. The TV contains none of it. |

The repository contains source, original artwork and test previews.
It does not redistribute a vendor OS, a radio firmware file, TV recovery
data, prebuilt emulators or an installable firmware package. A local
build is a collection of separate programs with their own licenses.
