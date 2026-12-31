# SPDX-License-Identifier: GPL-2.0-or-later
"""4K films with a counter and a click, for a short check of Lumo Player on a TV.

    python3 lab/uhd_films.py FOLDER

FOLDER must be empty or missing. It gets one file per format that `line/src/cast/video.rs` allows in
4K, and one in H.264, which the TV cannot decode in this size. Between them they have each kind of sound
that Player takes, and two that it has to pass over, DTS and TrueHD. Everything in them is made here with
FFmpeg, and nothing is played. The files need about 1.4 GB. They belong in a scratch folder such as
/var/tmp and are never published.

Each picture has its own number, and the number of all pictures is known. So the count of Base after
a film says whether one was left out. One of the twelve cells at the bottom is lit in each picture. In
a photo with an exposure of half a second or more all cells are equally bright, unless pictures are
missing. The bar shows whether movement is even. The fine noise makes the files as large as real films.

Beside the number two plates flash with the first picture of each second, and a click comes with them.
Below it each speaker has a soft note of its own, so a gap or a missing speaker can be heard. The click
reaches about a quarter of full scale (-12 dB) and a note 3 % (-30 dB). That is as loud as speech in a film.

A grey of an HDR film is computed from the brightness that it should have, and none is brighter than
1000 cd/m². An ordinary test picture that only says HDR10 would ask for 10,000.
"""
from dataclasses import dataclass
from pathlib import Path
import subprocess
import sys

W, H = 3840, 2160
CELLS = 12
HERTZ = 48000
# In the order of the channels: left, right, center, bass, left and right at the side.
NOTES = {"stereo": [220, 330], "5.1(side)": [220, 277, 330, 55, 440, 554]}
SOUNDS = {
    "aac": ("stereo", ["-b:a", "192k"]),
    "ac3": ("5.1(side)", ["-b:a", "640k"]),
    "eac3": ("5.1(side)", ["-b:a", "768k"]),
    # The TV has no decoder for these two. FFmpeg calls its encoders for them experimental.
    "dts": ("5.1(side)", ["-b:a", "1536k", "-strict", "-2"]),
    "truehd": ("5.1(side)", ["-strict", "-2"]),
}
X265 = "log-level=error:repeat-headers=1:keyint=48"
MASTER = (":hdr10=1:master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)"
          "L(10000000,1):max-cll=1000,200")


def pq(nits):
    """SMPTE ST 2084, from cd/m² to a part of the signal."""
    y = (nits / 10000) ** 0.1593017578125
    return ((0.8359375 + 18.8515625 * y) / (1 + 18.6875 * y)) ** 78.84375


def hlg(nits):
    """ITU-R BT.2100 on a display with 1000 cd/m², where grey has a system gamma of 1.2."""
    from math import log, sqrt
    scene = (nits / 1000) ** (1 / 1.2)
    return sqrt(3 * scene) if scene <= 1 / 12 else 0.17883277 * log(12 * scene - 0.28466892) + 0.55991073


def sdr(nits):
    """White is 100 cd/m² here. The TV decides how bright it really is."""
    return (min(nits, 100) / 100) ** (1 / 2.4)


@dataclass
class Film:
    name: str
    label: str
    rate: str
    # Whole pictures per second, for the speed of the bar and for the length.
    whole: int
    seconds: int
    curve: object
    codec: list
    # The kinds of its sound tracks. The first one is what a player would take by itself.
    sounds: list

    @property
    def pictures(self):
        return self.whole * self.seconds

    @property
    def samples(self):
        """The samples of sound in `whole` pictures. That is a second, or 1.001 of the odd rates."""
        above, _, below = self.rate.partition("/")
        samples, rest = divmod(self.whole * int(below or 1) * HERTZ, int(above))
        assert rest == 0
        return samples


def hevc(mbit, more="", deep=True, most=1.5):
    """`most` is how far the bitrate may go above the average for a second."""
    pixels = "yuv420p10le" if deep else "yuv420p"
    peak = round(1000 * mbit * most)
    more = f"bitrate={1000 * mbit}:vbv-maxrate={peak}:vbv-bufsize={peak}" + more
    return ["-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", pixels, "-tag:v", "hvc1",
            "-x265-params", X265 + ":" + more]


FILMS = [
    Film("1-hevc-sdr-24.mkv", "HEVC  SDR  8 bit", "24000/1001", 24, 30, sdr, hevc(25, deep=False), ["aac"]),
    Film("2-hevc-hdr10-24.mp4", "HEVC  HDR10", "24000/1001", 24, 30, pq, hevc(40, MASTER), ["eac3"]),
    Film("3-hevc-hdr10-60.mkv", "HEVC  HDR10", "60000/1001", 60, 24, pq, hevc(60, MASTER), ["ac3"]),
    Film("4-hevc-hlg-50.mkv", "HEVC  HLG", "50", 50, 24, hlg, hevc(40), ["dts", "eac3"]),
    # As much as a disc has on average, and still a little less than the network socket of the TV carries.
    Film("5-hevc-hdr10-24-80mbit.mkv", "HEVC  HDR10  80 Mbit/s", "24000/1001", 24, 40, pq,
         hevc(80, MASTER, most=1.2), ["truehd", "ac3"]),
    Film("6-vp9-sdr-30.mkv", "VP9  SDR  8 bit", "30", 30, 24, sdr,
         ["-c:v", "libvpx-vp9", "-pix_fmt", "yuv420p", "-deadline", "realtime", "-cpu-used", "8",
          "-row-mt", "1", "-g", "90", "-b:v", "25M"], ["aac"]),
    Film("7-h264-sdr-24.mkv", "H.264  SDR  8 bit", "24000/1001", 24, 30, sdr,
         ["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-g", "48", "-b:v", "40M"], ["aac"]),
]
# The pictures of the first film once more. No track has sound for the TV.
ONLY_DTS = "8-hevc-sdr-24-only-dts.mkv"

TAGS = {
    sdr: ("bt709", "bt709", "bt709"),
    pq: ("bt2020", "smpte2084", "bt2020nc"),
    hlg: ("bt2020", "arib-std-b67", "bt2020nc"),
}


def font():
    path = subprocess.check_output(["fc-match", "-f", "%{file}", "monospace:bold"], text=True)
    if not Path(path).is_file() or any(c in path for c in ":',\\"):
        sys.exit("No usable monospace font")
    return path


def graph(film):
    """The inputs, and the filters that make the pictures from them. All in 10 bits of limited range."""
    def code(nits):
        return round(64 + 876 * film.curve(nits))

    def plate(light, width, height):
        # One picture is enough for all.
        return (f"color=black:s={width}x{height}:r={film.rate},format=yuv420p10le,select='eq(n,0)',"
                f"geq=lum='{light}':cb=512:cr=512,loop=-1:1:0,setpts=N/FRAME_RATE/TB")

    def text(words, size, y, nits=100, middle=W // 2):
        # Only grey, so the matrix does not matter.
        level = round(255 * film.curve(nits))
        return (f"drawtext=fontfile={font()}:text='{words}':fontsize={size}:"
                f"fontcolor=0x{level:02x}{level:02x}{level:02x}:x={middle}-text_w/2:y={y}")

    bright = [10, 50, 100, 200, 400, 1000] if film.curve is not sdr else [2, 5, 10, 25, 50, 100]
    cell = W // CELLS
    # A soft ramp, in which a missing bit depth shows as steps.
    low, high = code(0.05), code(60)
    parts = [plate(f"{low}+{high - low}*X/W", W, H) + "[base0]"]
    layers = [(plate(code(nits), 320, 320), 480 + n * 512, 300) for n, nits in enumerate(bright)]
    # Across the screen in four seconds, by an even number of points.
    layers.append((plate(code(200), 160, 260), f"mod(n*{2 * round(W / film.whole / 8)},{W})", 1500))
    layers.append((plate(code(200), cell - 40, 200), f"mod(n,{CELLS})*{cell}+20", H - 300))
    # 80 ms, so that a camera or an eye does not miss it. Out of the picture for the rest of the second.
    # The `n` of this filter is 1 in the first picture, and the clicks begin with that one.
    flash = f"lt(mod(n-1,{film.whole}),{max(1, round(film.whole * 0.08))})"
    layers += [(plate(code(200), 400, 360), f"if({flash},{x},{W})", 900) for x in (60, W - 460)]
    for n, (source, x, y) in enumerate(layers):
        parts.append(f"{source}[plate{n}]")
        parts.append(f"[base{n}][plate{n}]overlay=x='{x}':y={y}:format=yuv420p10[base{n + 1}]")
    rate = f"{film.whole} pictures per second" + {24: " (23.976)", 60: " (59.94)"}.get(film.whole, "")
    unit = " %" if film.curve is sdr else " cd/m²"
    steps = [
        text(f"{film.label}   {W} x {H}   {rate}", 84, 120),
        text(f"%{{eif\\:n+1\\:d\\:4}} / {film.pictures}", 420, 900, 200),
        *(text(f"{nits}{unit}".replace("%", "\\\\%"), 56, 650, middle=640 + n * 512) for n, nits in enumerate(bright)),
        "noise=alls=12:allf=t",
        # The encoder takes the colors from the pictures and not from its own options.
        "setparams=range=tv:color_primaries={}:color_trc={}:colorspace={}".format(*TAGS[film.curve]),
    ]
    parts.append(f"[base{len(layers)}]" + ",".join(steps) + "[out]")
    return ";".join(parts)


def tone(film, layout):
    """An input with the notes and the clicks, as long as the pictures."""
    since = f"mod(n,{film.samples})"
    click = f"0.25*sin(2*PI*1000*{since}/{HERTZ})*exp(-{since}/480)*lt({since},4800)"
    # The center speaker has the voices of a film, so it gets the click. Two speakers share it.
    clicks = [2] if layout != "stereo" else [0, 1]
    voices = [f"0.03*sin(2*PI*{note}*n/{HERTZ})" + (f"+{click}" if n in clicks else "")
              for n, note in enumerate(NOTES[layout])]
    length = film.seconds * film.samples / HERTZ
    return ["-f", "lavfi", "-i",
            f"aevalsrc=exprs='{'|'.join(voices)}':c={layout}:s={HERTZ}:d={length:.6f}"]


def write(film, name, folder, picture, sounds):
    """`picture` has the options for the pictures, and is given the number of the inputs for sound."""
    path = folder / name
    layouts = [SOUNDS[kind] for kind in sounds]
    options = [part for layout, _ in layouts for part in tone(film, layout)]
    before, after = picture(len(sounds))
    for n, (kind, (_, more)) in enumerate(zip(sounds, layouts)):
        after += ["-map", f"{n}:a", f"-c:a:{n}", {"dts": "dca"}.get(kind, kind)]
        after += [part.replace("-b:a", f"-b:a:{n}") for part in more]
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", *options, *before, *after, str(path)], check=True)
    check(film, path, sounds)


def check(film, path, sounds):
    """The name of the curve and the number of pictures are what the visit relies on."""
    def ask(streams, entries, *more):
        return subprocess.check_output([
            "ffprobe", "-v", "error", "-select_streams", streams, *more,
            "-show_entries", f"stream={entries}", "-of", "csv=p=0", str(path),
        ], text=True).replace(",\n", "\n").split()

    [facts] = ask("v:0", "color_transfer,nb_read_packets", "-count_packets")
    if facts != f"{TAGS[film.curve][1]},{film.pictures}" or ask("a", "codec_name") != sounds:
        sys.exit(f"{path.name} is not what it should be: {facts}")
    size = path.stat().st_size
    print(f"{path.name:28} {film.pictures:5} pictures  {size / 1e6:6.1f} MB  "
          f"{size * 8 / 1e6 / film.seconds:5.1f} Mbit/s  {', '.join(sounds)}", flush=True)


def make(film, folder):
    write(film, film.name, folder, lambda _: (
        ["-filter_complex", graph(film)],
        ["-map", "[out]", "-frames:v", str(film.pictures), *film.codec],
    ), film.sounds)


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = Path(sys.argv[1])
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    if any(folder.iterdir()):
        sys.exit("The folder is not empty")
    for film in FILMS:
        make(film, folder)
    first = FILMS[0]
    write(first, ONLY_DTS, folder, lambda inputs: (
        ["-i", str(folder / first.name)], ["-map", f"{inputs}:v", "-c:v", "copy"],
    ), ["dts"])


if __name__ == "__main__":
    main()
