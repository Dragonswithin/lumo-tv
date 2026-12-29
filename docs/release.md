# Rebuilding the M60-D1 first installation

**Development only. No public release or production key exists.**
This is the reversible userspace build for a previously rooted M60-D1
on 11.0.120.1-1. It leaves the original system in place. It has no
boot image, recovery, radio firmware, private SSH identity, streaming
receiver or optional apps. Source for the owner's separate updater
also appears in the build tree. Never publish an owner update, a TV
backup or a development output folder.

## Trust and scope

Use independently authenticated release tools, the expected positive
release number and the 32-byte Ed25519 release public key in hex.
A key bundled with a download cannot authenticate it. The owner's
restore key has no role here. Keep signing keys off the build computer.
The version, withdrawal and key replacement rules are in the project
installation guide. Do not install a withdrawn version. A reader that
has been offline since before a withdrawal cannot know about it.

The delivery contains one signed TV file for both SSH and a mounted USB
drive. The two methods use the existing SSH login to stage a trial.
Neither is approved for a public installation yet. Keep the original
startup and the owner's existing login intact. Do not try these files
on a TV as part of a build check.

## Source review

Start in a trusted checkout on Linux. Supply the full Git tree ID from
the reviewed revision. No file from the working directory enters the
archive. Run the exporter itself from trusted source.

```sh
tree=$(git rev-parse --verify "$revision^{tree}")
python3 -BI tools/release_assets.py source "$tree" "$work/lumo-source.tar.gz"
```

The exporter selects build scripts, manifests, Rust sources, notices,
menu text and required supporting files. It rejects links. The source
includes a normalized file list with SHA-256 digests. Review that list
and its contents. Selection by name cannot find a secret written into
a source file. A source checksum list alone does not prove authorship.

## Build twice

Use a fresh private working directory on a filesystem with room for
the Rust sources and two ARM builds. Use absolute paths for `work` and
`cache`. Use the version of Rust in `tools/fallback.lock`, Cargo, Clang,
LLVM including LLD, GNU make and tar, Bash, bsdtar, binutils, Python
3.11 or later with Pillow and FreeType, OpenSSL and unprivileged Linux
mount namespaces. The build sets up its own ARM standard library.
For a comparison, record the versions of the host tools too.

After authenticating and inspecting the source, unpack it into a new
folder. The cache and output must be outside the unpacked tree. Fill
the cache on a connected computer using the locked inputs. On an
offline builder with that cache, omit `--fetch`.

```sh
tar -xzf "$work/lumo-source.tar.gz" -C "$work"
cd "$work/lumo-tv"
python3 -BI tools/sources.py "$cache" "$work" --base --fetch
python3 -BI tools/release_assets.py build "$work/stage" --cache "$cache" \
    --key "$public_key" --number "$number"
cmp "$work/lumo-source.tar.gz" "$work/stage/lumo-source.tar.gz"
```

The source checker verifies crate files against a pinned inventory,
and the compiler runs offline. Each build compares two copies of
the ARM programs. Repeat on a second builder and compare **every**
file in the two stage folders, including the installation request.
A difference stops release. The dependency archive includes notices
for the target's Rust dependency graph, build dependencies, fonts,
standard library, C runtime and login. The notices and upstream
source obligations still need a redistribution review.

## Prepare the two signing requests

The first request is exactly `lumo-install.request`. Have the offline
signer check the approved system and return a detached Ed25519 signature
over those bytes. This tool never takes a private key.

```sh
python3 -BI tools/release_assets.py finish "$work/stage" "$work/package.sig" \
    "$work/assets" --key "$public_key" --number "$number"
```

The second request is exactly `SHA256SUMS` in the new folder. Independently
compare that list against the reviewed installer, source, notices, build
record and signed TV package. Have the signer return the detached
signature as `SHA256SUMS.sig` in that folder. Both signatures are raw
64-byte signatures. Keep the two requests distinct.

## Verify a complete download

With a trusted copy of this tool and the known release identity, check
the unopened downloads in their own directory.

```sh
python3 -BI tools/release_assets.py check "$work/assets" --key "$public_key" --number "$number"
```

The only candidate files for a public release are the seven files that
pass this check. The verifier checks both signatures, the installed
contents against the independent release record and the exact set of
files. The TV still verifies its own complete package independently
of the computer. Passing these checks says nothing about the panel,
the speakers, subscription playback or a successful first start.
