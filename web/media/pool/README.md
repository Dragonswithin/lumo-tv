# Sharing decoded Web pictures with the renderer

This is an optional comparison in the **disposable M60 guest**. The
installed Web Engine, Cast and the two staged upgrades do not use it.
Test the last copy between Base and the renderer before changing how
the browser supplies decoded frames.

## What crosses each boundary

1. The Web process sends I420 to its usual private sink. The foreground
   reader and Base still validate the stream, tickets, dimensions,
   sequence, colour and timing. The Web process gets no new descriptor.
2. For a 16:9 picture up to 1280 × 720, Base reads the planes directly
   into one of four [slots](buffers.rs). Each holds at most 1,382,400
   bytes. The entire 5,529,600-byte backing store is allocated on tmpfs
   before use. It has no surviving filename or writable descriptor.
   Base retains its original writable mapping.
3. After the existing window checks, the first shared picture needs
   one extra command, 63. Base [sends](send.rs) one read-only file
   descriptor with the marker `P`. The [renderer](receive.h) checks
   the descriptor, maps it once for reading, closes it and acknowledges
   with `K`. Commands 64–79 select a slot and one of the existing four
   SDR colour formats. Width and height bound the amount read.
4. The same conversion and scaling code uploads each of the three
   planes to the GPU. Repeated draws reuse the staged textures. Only
   after the renderer and the display exchange both answer can Base
   release the picture. A pending reference through pause or seek
   keeps the slot occupied. If the receipt gets lost the slot is
   retired for that reader's lifetime. A fifth picture with all four
   slots held can still take the old socket route. Any setup, format
   or acknowledgement error ends that transfer.

The descriptor goes from the trusted producer to an isolated consumer.
There is no decoder buffer import into EGL. This saves the final socket
copy. It leaves decoder work, the upstream handoffs and GPU texture
uploads in place.

## Repeat the comparison

Run `bash web/media/pool/check.sh` from the project root inside
`project_step.py`. The host tests cover held pictures, lost receipts,
the fifth-slot path, truncated transfers, descriptor types and count,
wrong lengths, duplicate offers and changed source rejection. No
graphics device, network or display is required.

Use a fresh copy of the [two-layer guest](../../gpu/tests/gst/planes/README.md)
for each build. Inside the same private step, after the source copy
and before the Base and GPU builds, run these two steps.

```sh
python3 -BI web/gpu/tests/gst/planes/patch.py --movie-height 720 "$TMPDIR/audioguest"
python3 -BI web/media/pool/prepare.py --transport socket "$TMPDIR/audioguest"
```

In the second guest select `--transport mapped`. Keep the same renderer
in both. Only Base selects whether a pool is created. Use the clocked
`size` fixture with `LUMO_PATTERN_WIDTH=1280`, 24 ms presentation lead,
the private internal guest input and the 720p movie window. For the
resume check add `--litefin-seek` to the first command and use the
`platform-clock-litefin-direct` fixture. For fragmented input keep the
plain two-layer build and choose `platform-clock-mse`.

Compare the count of fresh pictures, I420 payload bytes, socket body
bytes, total time to send commands and bodies, GPU passes, output
bytes, exact panel pictures and both audio taps. Run the full-frame
capture separately from timing. See the [paired observations](../../../docs/changes/web-graphics.md#sharing-the-final-picture-buffer).

Exit to the retained input, verify both layers and workers and discard
the private guest. No files are installed on the television.
