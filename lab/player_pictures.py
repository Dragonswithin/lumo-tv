# SPDX-License-Identifier: GPL-2.0-or-later
"""Posters and covers on a temporary Jellyfin.

Called from player.py for `make check-player-pictures`, inside the network namespace of
tools/jellyfin.sh. There the films and the music of player_music.py get pictures of two colors, and
player/examples/delivery/pictures.rs looks at what Player makes of them. `make check-player-hub` hangs
the poster of its film too, so that the TV can ask for it.

A picture goes to the server like the one that somebody chooses in its dashboard, and only after the
last scan. Otherwise the server draws a picture for the whole library, and in this namespace it has no
letters for that and ends.
"""
import base64
import http.client
from pathlib import Path
import subprocess

from check_helpers import require

TYPES = {"jpg": "image/jpeg", "png": "image/png"}


def paint(file, size, above, below):
    """The upper half in one color and the lower half in the other one."""
    width, height = size
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"color=c={above}:size={width}x{height // 2}",
        "-f", "lavfi", "-i", f"color=c={below}:size={width}x{height // 2}", "-filter_complex", "vstack,format=rgb24",
        "-frames:v", "1", "-update", "1", "-q:v", "2", file], check=True)


def hang(viewer, name, kind, file):
    items = viewer.request(f"/Items?userId={viewer.user}&recursive=true&includeItemTypes={kind}")["Items"]
    item, = (item["Id"] for item in items if item["Name"] == name)
    server = http.client.HTTPConnection("127.0.0.1", 8096, timeout=10)
    try:
        server.request("POST", f"/Items/{item}/Images/Primary", base64.b64encode(Path(file).read_bytes()),
                       {"Content-Type": TYPES[file.rpartition(".")[2]], "Authorization": viewer.auth})
        status = server.getresponse().status
    finally:
        server.close()
    require(status == 204, f"The server took no picture for {name}: HTTP {status}")


def add_poster(viewer):
    paint("fog.jpg", (600, 900), "red", "blue")
    hang(viewer, "Fog", "Movie", "fog.jpg")


def add(viewer):
    add_poster(viewer)
    # As wide as a still, and a square.
    paint("rain.png", (1280, 720), "white", "lime")
    hang(viewer, "Rain", "Movie", "rain.png")
    paint("tides.jpg", (1000, 1000), "yellow", "black")
    hang(viewer, "The Tides", "MusicAlbum", "tides.jpg")


def report():
    print("Player showed a poster, a wide picture, a cover, and the cover for a song of the album. The slowest "
          f"took {Path('slowest').read_text()} ms with the server's work.")
