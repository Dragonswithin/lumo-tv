# SPDX-License-Identifier: GPL-2.0-or-later
"""Original 1080p motion and sync reference for the optional Jellyfin library."""
from math import cos, pi, sin, sqrt
from pathlib import Path
import random
import subprocess

from PIL import Image, ImageDraw
from film import CUES, FRAMES, music, pine

W, H = 1920, 1080
BEACON = (1602, 558)


def sky():
    image = Image.new("RGB", (W, H))
    p = ImageDraw.Draw(image)
    rng = random.Random(494)
    stops = [(0, (12, 24, 58)), (335, (38, 72, 119)), (626, (180, 113, 143)),
             (759, (254, 165, 115)), (H, (69, 73, 115))]
    for (top, a), (bottom, b) in zip(stops[:-1], stops[1:], strict=True):
        for y in range(top, bottom):
            color = tuple(round(x + (z - x) * (y - top) / (bottom - top)) for x, z in zip(a, b, strict=True))
            p.line((0, y, W, y), color)
    for _ in range(660):
        x, y = rng.randrange(W), rng.randrange(567)
        r = rng.choice((1, 1, 1, 2))
        p.ellipse((x - r, y - r, x + r, y + r), rng.choice(("#9cb3cf", "#ffefd6", "#b7d8ee")))
    for r, color in [(181, "#385781"), (145, "#47638b"), (114, "#fff1cd")]:
        p.ellipse((1475 - r, 252 - r, 1475 + r, 252 + r), color)
    for y, color in [(850, "#6a5479"), (912, "#393e68")]:
        for x in range(-390, W + 430, 392):
            summit = y - rng.randint(204, 322)
            p.polygon([(x - 491, y), (x, summit), (x + 391, y)], color)
            p.polygon([(x, summit), (x + 391, y), (x + 154, y)], "#44466d" if y == 850 else "#30365a")
            p.polygon([(x, summit), (x - 105, summit + (y - summit) * 105 // 491),
                       (x - 50, summit + 18), (x - 22, summit + 26), (x, summit + 14),
                       (x + 90, summit + (y - summit) * 90 // 391)], "#f6c7bb")
    p.rectangle((0, 805, W, H), "#273256")
    for x in range(0, W, 10):
        pine(p, x, 855, rng.randint(67, 167), "#252d50")
    x, y = BEACON
    for direction in (-1, 1):
        p.line((x, y, x + direction * 73, 853), "#16233e", 9)
    for n in range(6):
        k = 11 * n
        p.line((x - k, y + 43 * n, x + k, y + 43 * n, x - k - 11, y + 43 * (n + 1)), "#16233e", 6)
    p.ellipse((x - 19, y - 19, x + 19, y + 19), "#351c37")
    for x in range(-12, W + 30, 17):
        pine(p, x, 955, rng.randint(85, 215), "#121e38")
    p.rectangle((0, 909, W, H), "#121e38")
    return image


def picture(background, n):
    image = background.copy()
    t = n / (FRAMES - 1)
    x, y = round(346 + 872 * t), round(437 - 118 * t + 29 * sin(t * 3 * pi))
    p = ImageDraw.Draw(image)
    for dx in (-63, -30, 30, 63):
        p.line((x + dx, y + 140, x + dx // 2, y + 260), "#33243a", 4)
    p.rounded_rectangle((x - 39, y + 245, x + 39, y + 293), radius=13, fill="#6d3832")
    p.rectangle((x - 41, y + 245, x + 41, y + 256), "#f1a650")
    p.polygon([(x - 15, y + 227), (x, y + 166 + round(9 * cos(35 * t))), (x + 15, y + 227)], "#ffbe43")
    # Tapered fabric panels, drawn at the native resolution.
    edge = []
    for dy in range(-173, 189):
        width = 164 * sqrt(1 - (dy / 173) ** 2) if dy < 65 else 152 - (dy - 65) * 0.91
        edge.append((round(width), dy))
    for scale, color in [(1.0, "#9f3545"), (0.90, "#e35632"), (0.72, "#ffb445"),
                         (0.53, "#fff0c7"), (0.33, "#fa6737"), (0.13, "#fa933f")]:
        side = [(x - round(w * scale), y + dy) for w, dy in edge]
        p.polygon(side + [(2 * x - u, v) for u, v in reversed(side)], color)
    p.rounded_rectangle((x - 44, y + 181, x + 44, y + 196), radius=6, fill="#552537")
    bx, by = BEACON
    if n in CUES:
        p.ellipse((bx - 24, by - 24, bx + 24, by + 24), "#fffdf1")
    else:
        p.ellipse((bx - 9, by - 9, bx + 9, by + 9), "#e33136")
    return image


def generate(folder, *, reference=False, dual=True):
    folder.mkdir(parents=True)
    Path("song.pcm").write_bytes(music())
    cmd = ["ffmpeg", "-nostdin", "-v", "error", "-filter_threads", "4",
           "-f", "rawvideo", "-pixel_format", "rgb24", "-video_size", "1920x1080",
           "-framerate", "24", "-i", "pipe:0", "-f", "s16le", "-ar", "48000", "-ac", "2", "-i", "song.pcm"]
    options = []
    if dual:
        Path("evening.pcm").write_bytes(music(evening=True))
        cmd += ["-f", "s16le", "-ar", "48000", "-ac", "2", "-i", "evening.pcm"]
        options = ["-map", "2:a:0", "-metadata:s:a:0", "handler_name=Original",
                   "-metadata:s:a:1", "handler_name=Evening mix", "-disposition:a:0", "default",
                   "-disposition:a:1", "0"]
    for w, h, quality in [(1920, 1080, 17), (1280, 720, 25)]:
        path = folder / f"{folder.name} - {h}p.mp4"
        path.with_suffix(".en.srt").write_bytes(Path("/first-light.srt").read_bytes())
        cmd += ["-map", "0:v:0", "-map", "1:a:0", *options, "-vf", f"scale={w}:{h}:out_color_matrix=bt709",
                "-pix_fmt", "yuv420p", "-c:v", "libx264", "-preset", "ultrafast", "-crf", str(quality),
                "-threads", "4", "-x264-params", "colorprim=bt709:transfer=bt709:colormatrix=bt709:"
                "keyint=24:min-keyint=24:scenecut=0", "-c:a", "aac", "-b:a", "160k",
                "-movflags", "+faststart", path]
    background = sky()
    with subprocess.Popen(cmd, stdin=subprocess.PIPE) as process:
        with process.stdin:
            for n in range(FRAMES):
                process.stdin.write(picture(background, n).tobytes())
        if process.wait(timeout=30):
            raise RuntimeError("Could not encode Night Flight")
    Path("song.pcm").unlink()
    if dual:
        Path("evening.pcm").unlink()
    if reference:
        for height in (720, 1080):
            movie = folder / f"{folder.name} - {height}p.mp4"
            # Host decoding is used as evidence only. The guest fetches the MP4.
            choose = "+".join(f"eq(n,{i})" for i in CUES)
            subprocess.run([
                "ffmpeg", "-nostdin", "-v", "error", "-threads", "3", "-i", movie,
                "-map", "0:v:0", "-vf", f"select='{choose}'", "-fps_mode", "passthrough",
                "-pix_fmt", "yuv420p", "-f", "rawvideo", f"{height}.yuv",
                "-map", "0:a:0", "-c:a", "pcm_s16le", "-f", "s16le", f"{height}.pcm",
                "-map", "0:a:1", "-c:a", "pcm_s16le", "-f", "s16le", f"{height}-evening.pcm",
            ], check=True, timeout=30)


def long_movie(folder, *, seconds):
    """Repeat generated GOPs into an indexed MP4 for long-file and phone controls."""
    # The original H.264 file has 512 video ticks per picture, no B-frames
    # and exactly 375 AAC packets plus one priming packet per 8-second loop.
    # Rebuild the timestamps so the priming delay occurs only once.
    original = folder / f"{folder.name} - 1080p.mp4"
    copies = seconds // 8
    out = Path("long.mp4")
    subprocess.run([
        "ffmpeg", "-nostdin", "-v", "error", "-stream_loop", str(copies - 1),
        "-i", original, "-c", "copy", "-bsf:v", "setts=ts=N*512:duration=512",
        "-bsf:a", "setts=ts=(N-1)*1024:duration=1024", out,
    ], timeout=180, check=True)
    if seconds == 3 * 3600 and out.stat().st_size <= 2**32:
        raise RuntimeError("Expected a movie larger than the 32-bit offset range")
    out.replace(original)
    smaller = folder / f"{folder.name} - 720p.mp4"
    smaller.unlink()
    smaller.with_suffix(".en.srt").unlink()

    def stamp(t):
        return f"{t // 3600:02d}:{t // 60 % 60:02d}:{t % 60:02d},000"

    # Absolute timestamps let the check distinguish identical loops.
    with original.with_suffix(".en.srt").open("w") as track:
        for index, start in enumerate(range(0, copies * 8, 4)):
            track.write(f"{index + 1}\n{stamp(start)} --> {stamp(start + 3)}\n"
                        f"Night Flight    {stamp(start)[:8]}\n\n")
