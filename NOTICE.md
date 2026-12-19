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

## Build components

| Component | Role and license |
| --- | --- |
| [Linux](https://www.kernel.org/) | The kernel, SX7 base tree and Linux platform code use GPL-2.0-only. The MAC patch follows the kernel source license. |
| [U-Boot](https://www.denx.de/wiki/U-Boot) | Boot stages and host image tools. Respect each file's SPDX terms, including the original terms for context in the host compatibility patch. |
| [SDCC](https://sdcc.sourceforge.net/) | The assembler and linker build the original C52 code. They run only on the host. |
| [Rust](https://www.rust-lang.org/) and [musl](https://musl.libc.org/) | The static init uses the target standard library and the dependencies in m60/Cargo.lock. The fetched crate sources retain their notices and licenses. |
| [DejaVu](https://dejavu-fonts.github.io/) | The build turns a small subset of DejaVu Sans into glyph masks. It places the accompanying license at /DejaVu-LICENSE in the initramfs. |
| [Lumo TV Emulator](https://github.com/Dragonswithin/lumo-tv-emulator) | The virtual Ethernet interface layout in lab/native/lumo-net.h follows the GPL-2.0-or-later emulator interface. |
| [libslirp](https://gitlab.freedesktop.org/slirp/libslirp), [Bumble](https://google.github.io/bumble/) and [PySide6](https://doc.qt.io/qtforpython-6/) | Host-side virtual networking, Bluetooth and display. Their packages keep their original terms. |

The repository distributes source, original artwork and a guest preview.
It does not redistribute a vendor OS, a radio firmware file, TV recovery
data, prebuilt emulators or an installable firmware package. A local
build is a collection of separate programs with their own licenses.
