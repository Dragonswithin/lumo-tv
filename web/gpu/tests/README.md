# Offline H.264 frame fixture

This test isolates the step between a compressed clip and the graphics
presenter. It uses [the decoder adapter](../../../cast/codec.c) with an
H.264-only FFmpeg build. It has no receiver, hardware decoder, browser,
GPU or audio dependency. Keep both generated files out of releases.

## Host build and checks

Use the existing [ARM Web SDK](../BUILD.md) and the local archives pinned
in `tools/jellyfin.lock` and `tools/sources.lock`. The host also needs
development headers for libavcodec, libavutil and libseccomp. Inside
one private foreground scratch step with the SDK already prepared, run

```sh
LUMO_WEB_SDK="$TMPDIR/sdk" bash "$repo/web/gpu/tests/decoded.sh"
```

`LUMO_WEB_SDK` is the directory containing `sysroot/`. The check verifies
archive sizes and hashes, generates twelve distinct 320 × 180 frames at
24 fps, then compares the native adapter's output byte for byte against a
separate FFmpeg decode. Truncated, oversized and altered input must all
produce no output. The final step links and inspects a static ARM hard-float
executable. It leaves only `$TMPDIR/decoded` and `$TMPDIR/clip.h264` for the
next consumer in that same step. No downloads or ARM execution occur.

## Decoder contract

The isolated ARM test accepts one complete 38,498-byte `clip.h264` on
stdin followed by EOF. Give it private input and output streams. It needs
`/proc/self/fd` at startup. It closes other descriptors, clears groups and
switches to UID and GID 26187 when started as root, then requires
`no_new_privs` and [the offline Web filter](../../runtime/filter.c).
Set `GLIBC_TUNABLES=glibc.pthread.rseq=0` before exec on kernels supporting
rseq so glibc threads work with the Linux 3.10 syscall list.

Each of the twelve stdout records has a six-byte header
`40 01 b4 00 00 00` in hex. Width and height are little-endian 16-bit
values followed by the full-range and SD flags. Both flags are zero for
limited-range BT.709. The next 86,400 bytes are tightly packed I420
planes in Y, U, V order. The presenter must convert this header to its
own `I420_709` command before passing the pixels to the compositor.

Require exit zero and 1,036,872 bytes with SHA-256
`b178cb936c8babd65f106bbd3f7c47769351bdcf7b33aefee19d35ddbeff2bf1`.
Exit 2 means isolation failed, 3 means input mismatch, 4 means the
decoder failed to open and 5 means decode or output failed. Discard
partial output on any failure. A 60-second alarm bounds the run.

This clip has no B-frames. Output is unpaced. Success checks only the
decoded bytes and their order for this fixed SDR sample. It cannot
establish real-time playback, presentation, A/V sync, HDR or 4K support.
