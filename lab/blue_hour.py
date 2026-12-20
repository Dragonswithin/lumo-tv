# SPDX-License-Identifier: GPL-2.0-or-later
"""A synthetic PQ scene for the virtual video plane. No external media."""
import json
from math import cos, pi, sin
from pathlib import Path
import subprocess

import numpy as np
from PIL import Image, ImageDraw

from delivery import HDR10, HDR_TAGS

WIDTH, HEIGHT = 3840, 2160
LEVELS = (0, 0.005, 0.1, 1, 10, 100, 203, 400, 1000)


def pq(nits):
    """ITU-R BT.2100-3 inverse PQ EOTF. Input in cd/m², output in [0, 1]."""
    x = (nits / 10000) ** (2610 / 16384)
    return ((3424 / 4096 + (2413 / 128) * x) / (1 + (2392 / 128) * x)) ** (2523 / 32)


def landscape():
    # Work in PQ Y'CbCr 4:2:0 code values, with a neutral measurement strip.
    rng = np.random.default_rng(386)
    yy, xx = np.ogrid[:HEIGHT, :WIDTH]
    distance = np.hypot(xx - 2704, yy - 652).astype(np.float32)
    glow = np.exp(-distance / 298)
    nits = (0.4 + 46 * (yy / 1280) ** 2 + 145 * glow).astype(np.float32)
    sky = np.rint(64 + 876 * pq(nits)).astype(np.uint16)
    mask = distance < 204
    sky[mask] = round(64 + 876 * pq(1000))
    cb = np.rint(565 - 108 * glow[::2, ::2]).astype(np.uint16)
    cr = np.rint(494 + 83 * glow[::2, ::2]).astype(np.uint16)
    cb[mask[::2, ::2]] = cr[mask[::2, ::2]] = 512

    for x, y in rng.integers((0, 0), (WIDTH - 4, 805), (1100, 2)):
        if distance[y, x] > 330:
            sky[y:y + 2, x:x + 2] += 83
    mountain = Image.new("L", (WIDTH, HEIGHT))
    brush = ImageDraw.Draw(mountain)
    for layer in range(1, 4):
        line = []
        for x in range(-42, WIDTH + 60, 42):
            h = 823 + 139 * layer + 82 * sin(x / 355 + layer) + 52 * cos(x / 101 + 0.3 * layer)
            line.append((x, int(h + rng.uniform(-35, 35))))
        brush.polygon([(0, HEIGHT), *line, (WIDTH, HEIGHT)], layer)
    shapes = np.asarray(mountain)
    for layer, color in enumerate([(291, 550, 514), (222, 546, 497), (142, 538, 488)], 1):
        sky[shapes == layer] = color[0]
        cb[shapes[::2, ::2] == layer] = color[1]
        cr[shapes[::2, ::2] == layer] = color[2]
    # The lower section reflects the sky. Ripples move independently.
    water = 1352
    for image, step in ((sky, 1), (cb, 2), (cr, 2)):
        y = water // step
        image[y:] = image[y - 1:2 * y - image.shape[0] - 1:-1]
    sky[water:] = np.rint(sky[water:] * 0.68 + 31).astype(np.uint16)
    return sky, cb, cr


def scene(*, sync=False):
    y, u, v = landscape()
    for i, nits in enumerate(LEVELS):
        x = 552 + 304 * i
        y[1520:1664, x:x + 256] = round(64 + 876 * pq(nits))
        u[760:832, x // 2:x // 2 + 128] = v[760:832, x // 2:x // 2 + 128] = 512

    rng = np.random.default_rng(624)
    # The moving water and grain exercise variable bitrate. Keep the known
    # patches flat and on large block boundaries for sampling after decode.
    waves = rng.uniform(0, 2 * pi, (4, 2))
    sky = y.copy()
    row = np.arange(2160)
    if sync:
        u[134:166, 1720:1752] = v[134:166, 1720:1752] = 512
    chroma = (u.tobytes(), v.tobytes())
    for n in range(192):
        t = n * 2 * pi / 192
        shift = np.zeros(HEIGHT)
        for i, (a, b) in enumerate(waves):
            shift += (6 + i * 3) * np.cos(row * (0.15 + a) + t * (i + 1) + b)
        for start, end in ((1352, 1516), (1668, 2160)):
            for r in range(start, end, 2):
                sky[r:r + 2] = np.roll(y[r:r + 2], int(shift[r]), axis=1)
        out = sky.copy()
        # Bounded grain in the sky. Every code remains in the legal range.
        out[:1272] += rng.integers(0, 17, (1272, WIDTH), dtype=np.uint16)
        out[:1272] -= 8
        np.minimum(out[:1272], round(64 + 876 * pq(1000)), out=out[:1272])
        # A small 1000-nit beacon follows a smooth path over the mountains.
        x, h = round(1890 - 1230 * cos(t)), round(585 - 228 * sin(t))
        out[h:h + 32, x:x + 32] = round(64 + 876 * pq(1000))
        if sync:
            out[268:332, 3440:3504] = 723 if n in (12, 96, 180) else 64
        yield out, chroma


def editions(folder, audio, *, sync=False, rates=None):
    """Encode renditions from the same raw input. Each second starts with an IDR.

    `rates` lists (edition name, Mbps) pairs. By default the sync scene has
    only the 25 Mbps Stream and the normal scene adds the 62 Mbps Original.
    """
    cmd = ["ffmpeg", "-nostdin", "-v", "error", "-filter_threads", "2",
           "-f", "rawvideo", "-pixel_format", "yuv420p10le", "-video_size", "3840x2160",
           "-framerate", "24", "-i", "pipe:0", "-i", audio]
    movies = []
    if rates is None:
        rates = [("Stream", 25)] if sync else [("Original", 62), ("Stream", 25)]
    for name, rate in rates:
        movie = folder / f"{folder.name} - {name}.mp4"
        movies.append(movie)
        params = ("pools=6:frame-threads=3:log-level=error:keyint=24:min-keyint=24:scenecut=0:"
                  "bframes=0:open-gop=0:repeat-headers=1:strict-cbr=1:hrd=1:" + HDR10)
        cmd += ["-map", "0:v", "-map", "1:a", "-c:v", "libx265", "-preset", "ultrafast",
                "-tag:v", "hev1", "-pix_fmt", "yuv420p10le", "-b:v", f"{rate}M",
                "-maxrate", f"{rate}M", "-bufsize", f"{rate}M", "-x265-params", params, *HDR_TAGS,
                "-c:a", "aac", "-ac", "2", "-ar", "48000", "-b:a", "160k", "-movflags", "+faststart", movie]
    with subprocess.Popen(cmd, stdin=subprocess.PIPE) as encoder:
        with encoder.stdin:
            for y, chroma in scene(sync=sync):
                encoder.stdin.write(y)
                for plane in chroma:
                    encoder.stdin.write(plane)
        if encoder.wait(timeout=60):
            raise RuntimeError("The generated PQ films could not be encoded")
    for movie, (_, rate) in zip(movies, rates, strict=True):
        if not 0.65 * rate < movie.stat().st_size / 1e6 < 1.5 * rate:
            raise RuntimeError("Unexpected HDR10 rendition bitrate")
        if not sync:
            movie.with_suffix(".en.srt").write_bytes(Path("/blue-hour.srt").read_bytes())
    return movies


def sustained(folder, audio, *, seconds=1800, rate=("Stream", 25)):
    """One continuous file of whole 8-second loops, with continuous AAC.

    Each loop carries three flash and chime markers. The default is the
    1800-second, 25 Mbps film for the long check. The seek check uses a
    shorter loop of the 62 Mbps Original.
    """
    from film import music
    loops, extra = divmod(seconds, 8)
    if extra or loops < 2:
        raise ValueError("Use a whole number of 8-second loops")
    short, = editions(folder, audio, sync=True, rates=[rate])
    movie = folder / f"{folder.name} - 2160p.mp4"
    pcm = Path("sound.pcm")
    pcm.write_bytes(music(evening=True))
    # Copy complete closed GOPs, exactly 512 video ticks per picture.
    # Encode the repeated raw PCM as one track so priming happens once.
    subprocess.run([
        "ffmpeg", "-nostdin", "-v", "error", "-stream_loop", str(loops - 1), "-i", short,
        "-f", "s16le", "-ar", "48000", "-ac", "2", "-stream_loop", str(loops - 1), "-i", pcm,
        "-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy", "-tag:v", "hev1",
        "-bsf:v", "setts=ts=N*512:duration=512", "-c:a", "aac", "-b:a", "160k",
        "-movflags", "+faststart", movie,
    ], check=True, timeout=270)
    short.unlink()
    pcm.unlink()
    video, sound = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-of", "json", "-show_entries",
        "stream=avg_frame_rate,nb_frames,duration", movie,
    ], timeout=15))["streams"]
    mbps = movie.stat().st_size * 8 / seconds / 1e6
    if (video["avg_frame_rate"] != "24/1" or int(video["nb_frames"]) != seconds * 24 or
            float(video["duration"]) != seconds or float(sound["duration"]) != seconds or
            not 0.65 * rate[1] < mbps < 1.5 * rate[1]):
        raise RuntimeError(f"Unexpected HDR10 timeline {video} {sound}")

    def stamp(t):
        return f"00:{t // 60:02d}:{t % 60:02d},000"

    with movie.with_suffix(".en.srt").open("w") as track:
        for i, t in enumerate(range(0, seconds, 4)):
            track.write(f"{i + 1}\n{stamp(t)} --> {stamp(t + 3)}\nBlue Hour    {stamp(t)[:8]}\n\n")
    return movie
