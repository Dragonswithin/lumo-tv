# Private ARM WebKit builds

Cross-build WPE WebKit 2.54.6 for the [Web Engine on the TV](#the-library-on-the-tv)
or for the local [media test](../gst/README.md). A Web Engine build
without `LUMO_WPE_PLATFORM` uses Debian's package instead. These
cross-build scripts have no installer, device or guest entry point.

## The library on the TV

[platform.sha256](platform.sha256) names the four files of the next Web
Engine. The TV still has the ones before.

| | On the TV in engine `1f6ad788b166` | Next |
| --- | --- | --- |
| Library, WPE WebKit 2.54.6 | `39709566…` | `dbe4fb28…` |
| Debian's `find-gstreamer.patch` | yes | yes |
| [webkit.patch](../../../movie/webkit.patch), films | yes | yes |
| [webkit-vision.patch](../../../movie/webkit-vision.patch), limit of Dolby Vision profile 5 | yes | yes |
| [webkit-network.patch](webkit-network.patch), start of the network process | yes | yes |
| [webkit-loopback.patch](webkit-loopback.patch), a page with https may load its helper script from the TV itself | no | yes |
| [webkit-timers.patch](webkit-timers.patch), the timers of a page run while it draws without a pause, tried with [test_timers.html](test_timers.html) | no | yes |
| [webkit-layers.patch](webkit-layers.patch), a page with elements behind each other and a video goes on, tried with [test_layers.html](test_layers.html) | no | yes |
| [webkit-supply.patch](webkit-supply.patch), a film goes on while a script of its page takes up to 2 s, tried with [test_supply.html](test_supply.html) | no | yes |
| [webkit-filters.patch](webkit-filters.patch), an SVG filter that changes only alpha paints without converting colors, and only what can be seen, tried with [test_filters.html](test_filters.html) | no | yes |
| [webkit-gradients.patch](webkit-gradients.patch), a large gradient that is painted again and again is calculated once, tried with [test_gradients.html](test_gradients.html) | no | yes |
| WebGL with [webkit-webgl.patch](webkit-webgl.patch), which the viewer turns on [for some apps](../../../README.md#webgl) only | no | yes |
| Drawing with the NEON instructions of the processor | yes | yes |

[prepare.py](prepare.py) lists our patches in their order and pins each
one. A patch says at its top what it does and why.

**Built from an empty folder.** On December 31, 2026 the recipe gave the four
files of the next engine byte for byte, with Clang and LLD 23.1.7. The two
programs and the injected bundle are the same bytes as on the TV. WebGL makes
the library 4.3 MB larger, 63.2 MB. A whole build takes about 13 minutes with
eight jobs beside other work.

**Long scripts beside a film.** In one guest each, with a page like
[test_supply.html](test_supply.html), the film lost 22 pictures and stopped four times
without webkit-supply.patch, and lost none and never stopped with it. The page had
all of the film from the start. Not tried yet: a live channel on the TV.

**Another quality for what waits.** A page can put other pictures in the place of
those in the queue. WebKit then hands over everything again from the last key frame,
and [door.c](../../../movie/door.c) leaves out what the base has. The longer queue makes this
more frequent. `another_quality_for_what_waits` in [test.py](../../../movie/test.py) shows that no
picture is lost if the base has none of the replaced ones.

**SVG filters.** With [test_filters.html](test_filters.html) under an emulated Cortex-A9, a picture of the
moving matte took 12.3 s without webkit-filters.patch and 3.9 s with it. The seven filters that
change colors gave the same picture to the last bit. In the opening animation of Plex, the filters in the
masks have 3840 × 2160 pixels and the masks about 130 × 130. A picture of it took 12.5 s before the patch
left out what nobody sees, and 0.11 s with that.

**Gradients.** With [test_gradients.html](test_gradients.html) under the same processor, four gradients
as large as the page gave 5 pictures in 10 s without webkit-gradients.patch and 155 with it, and at half its
speed 2 and 35. In the still page, 23 pixels differed, each by 1 of 255.

**No JIT.** WebKit's configuration has the JIT on by default for ARMv7, and [configure.sh](configure.sh)
leaves it so. But `Source/WTF/wtf/PlatformEnable.h` of 2.54.6 turns `ENABLE_JIT` and `ENABLE_DFG_JIT` off
again on every processor of 32 bits. The finished library has no function of either, nor of the
JIT for regular expressions, and no WebAssembly. Scripts run in the interpreter in
assembly. `JSC_useJIT=true` changes nothing.

**What WebGL needed.** Mesa on a computer ran WebGL with the first library of
this kind. The TV's own driver, in the emulator, didn't. It has no `highp` in
pixel programs and no contexts without a surface, and WebKit gave up on both.
webkit-webgl.patch deals with them. Try a change to WebGL with the driver in
the emulator too.

**One build for two browsers.** Lumo's desktop browser uses the same
library build. Each has its own copy, and neither needs the other. The
desktop is why webkit-network.patch is in. Its session is on disk, and the
disk cache looks for the system bus while the first session is set up. The
network process once locked up there. On the TV, [the
viewer](../../../runtime/view.c) uses private sessions without a disk cache.
The finished library exports all functions that this viewer, the desktop's
page view and its network process call.

The default build includes the source hook in [external.py](../gst/external.py).
Each process must opt in. With `LUMO_WPE_EXTERNAL=1` and the private
`lumoframes` plugin, WebKit receives a sample with the negotiated caps
and segment for its own timing, orientation and dimensions. The plugin
presents the frame separately, so WebKit can skip waiting for a CPU repaint. The headless
view can keep accelerated compositing disabled. The hook alone grants
no fullscreen permission or device access.

## Build and consume in one step

Run from the checkout on an amd64 Linux build host. This command builds
and verifies the four files, then discards them. Put any private fixture
consumer inside the same step.

Define [`lumo_web_check`](../../../README.md#private-scratch-for-host-checks) in this shell first.

```sh
lumo_web_check bash -eu -c '
    bash web/gpu/tests/wpe-build/build.sh --fetch
    cd "$TMPDIR/wpe-external"
    sha256sum --check --strict SHA256SUMS
'
```

For the Web Engine library, run
`bash web/gpu/tests/wpe-build/build.sh --platform --fetch` inside the
step and use `$TMPDIR/wpe-platform`. This build skips `external.py` and
applies the patches that are pinned in [prepare.py](prepare.py). Staging
requires WebKit's `WEBKIT_GST_HOLE_PUNCH_QUIRK` marker and a mark of each
of our patches, and rejects the strings of the media test.
The two directories are independent.

`--fetch` permits downloads from the Debian HTTPS mirror. For offline
builds omit it and set `LUMO_WPE_ARCHIVES` to a directory containing the
original pinned archives. The helper never executes an ARM binary, runs
a package manager or installs anything into the host.

* [sources.lock](sources.lock) identifies the Debian WebKit source,
  packaging and signed indexes. Both builds apply the Debian GStreamer
  dependency detection fix before compiling.
* [arm.lock](arm.lock) adds build inputs to the checked ARM packages
  and Linux headers in [the Web SDK](../../../dependencies.lock). This
  source build omits the prebuilt WebKit and its development package.
  `prepare.py` pins the whole SDK list. The list gained the package
  `fonts-dejavu-mono` on December 30. Its digest is the one in Debian's
  package index. This build takes no font package, so its inputs stayed
  the same.
* [native.lock](native.lock) supplies private Ruby, gperf and unifdef
  tools. The host supplies Clang and lld, LLVM tools, CMake, Ninja,
  pkg-config, glib-compile-resources, GNU Make, Bison, Flex, Perl,
  Python, bsdtar, patch, curl and standard Linux utilities. The initial
  build used Clang 23.1.7 and CMake 4.5.2. Input hashes do not guarantee
  identical output across host toolchain versions.

The build uses Cortex-A9 Thumb-2, NEON and the armhf ABI. Ninja runs
at nice 12 with a 4 GiB address-space limit per process. The default
build uses up to ten jobs with a load limit of 27. The platform
comparison uses up to eight jobs. CMake selects the 2.0 API, WPEPlatform
headless display, GStreamer and the existing bubblewrap paths. The test
viewer retains its runtime limits on JIT and graphics. The build omits
Wayland and DRM display backends, speech synthesis, the sample browser,
WebDriver, documentation and introspection.

The first host build retained all 70 WPE, WebKit and JavaScriptCore
functions called directly by the viewer. It omitted 23 Wayland and DRM
exports from Debian's library. Its direct library dependencies were a
subset of the packaged version's. Only the headless experiment has been
checked at this level.

The initial clip test used the compiler's default 32-bit time and
file offsets. The current build explicitly sets both to 64 bits to
match Debian armhf, including all precompiled headers. Staging checks
the resulting glibc imports. A short clip cannot establish large-file
or post-2038 behavior.

## Handoff

Use the four files together from `$TMPDIR/wpe-external` or
`$TMPDIR/wpe-platform` after checking `SHA256SUMS` inside that folder.
The build verifies ARM hard-float headers, the WebKit SONAME and child
linkage, the selected media markers and the existing 96 MiB per-file
ceiling. The consumer still needs to check the combined test image
against its actual runtime libraries.

| File | Role |
| --- | --- |
| `libWPEWebKit-2.0.so.1` | Shared WebKit implementation |
| `libWPEInjectedBundle.so` | Matching process extension entry point |
| `WPEWebProcess` | Sandboxed web child |
| `WPENetworkProcess` | Sandboxed network child |

No GPU process, extra graphics driver, registry or browser tool enters
the handoff. A successful cross-build establishes neither playback nor
display performance.

## Ordinary viewer 3

Only the four files in [platform.sha256](platform.sha256) qualify for
the [owner-only graphics kit](../../BUILD.md). A different compiler,
source change or instruction set can produce different hashes. Stop on
a mismatch and review the inputs before considering new pins.

With the private graphics environment from that guide already set, run
the following from the checkout inside one foreground scratch step.
Set `HUB_BASE` to the verified current archive and `OUT` to a new private
host folder outside the checkout. For a controller that can upgrade and
undo one approved CPU engine, also set
`LUMO_WEB_PREVIOUS_RECEIPT="$PREVIOUS_ENGINE_FOLDER/engine.json"` and
export it before the build. Keep the complete old package in that absolute
host folder. Omit the variable for a comparison or a fresh installation.

```sh
bash web/gpu/tests/wpe-build/build.sh --platform --fetch
export LUMO_WPE_PLATFORM="$TMPDIR/wpe-platform"
export LUMO_WEB_GPU=window WEB_SCOPE=runtime
python3 -BI web/wpe.py
bash web/build.sh
```

Keep the WPE directory directly under the private scratch root. To check
the two browser trees without producing a kit, set the same variables
and run `python3 -BI "$repo/web/gpu/tests/wpe-build/check.py"` from the
ordinary compiled Web SDK directory. Use the absolute checkout path for
`repo`. The comparison reads the existing browser inputs, builds both
dependency trees in scratch and checks that the viewer, launcher,
relays and retained libraries match. It never reads the owner's driver.

The selected library and child programs determine the linked libraries
in the payload. The foreground helper names still point to Lumo relays.
The browser keeps the ordinary sandbox, fonts and sign-in interface.
The package has only the media plugins for [films](../../../movie/README.md).
An ordinary refresh cannot discard obsolete files. The optional
[restricted engine upgrade](../../BUILD.md#restricted-engine-upgrade)
can retire the 18 libraries absent from this build and restore them
from the previous package. The support controller embeds both file
lists after verifying the packages. It stores no backup payload on the TV.

The host kit records the source archives, SDK and build package pins,
recipe and four output hashes alongside the notices. The notices use
Debian's common license texts or the equivalent SPDX texts installed on
the build host. No build inputs, notices or development tools enter the
TV payload.
