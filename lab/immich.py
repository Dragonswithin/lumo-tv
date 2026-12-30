# SPDX-License-Identifier: GPL-2.0-or-later
"""Photos and videos from a temporary Immich, for `make check-player-immich`.

Usage: immich.py WORK CLIENT. WORK is a private scratch folder of the caller, CLIENT the built example
`delivery`. Immich, its database and its queue run in three containers that share one network with nothing
but its own loopback. They come from images that are on this computer already, and nothing is pulled. No
port is open here, and no other container, volume or library is touched. lab/immich.mjs fills the server.
Then player/examples/delivery/immich.rs runs in the same network with the C library of this computer.

LUMO_IMMICH picks another version of the server, such as v3. All containers have the name of this run and
are removed at its end, also after a failure or a signal.
"""
import os
from pathlib import Path
import secrets
import signal
import subprocess
import sys
import time

from check_helpers import require
import player_pictures

SERVER = f"ghcr.io/immich-app/immich-server:{os.environ.get('LUMO_IMMICH', 'v4')}"
DATABASE = "ghcr.io/immich-app/postgres:19-vectorchord1.5.0"
QUEUE = "valkey/valkey:9.1.2"
ROOM = f"lumo-lab-immich-{os.getpid()}"
PASSWORD = secrets.token_hex(8) + " &ü"


def docker(*command, **options):
    return subprocess.run(["docker", *command], check=True, **options)


def start(name, image, *options, command=()):
    docker("run", "--detach", "--pull", "never", "--name", name, "--label", "lumo-lab=1", "--cpus", "4",
           "--security-opt", "no-new-privileges", *options, image, *command, stdout=subprocess.DEVNULL)


def turned(path):
    """The same file with a note that its first row is at the right (EXIF, orientation 6)."""
    data = path.read_bytes()
    require(data[:2] == b"\xff\xd8", "no JPEG")
    note = b"Exif\0\0MM\0*\0\0\0\x08" + b"\0\x01" + b"\x01\x12\0\x03\0\0\0\x01\0\x06\0\0" + b"\0\0\0\0"
    path.write_bytes(data[:2] + b"\xff\xe1" + (len(note) + 2).to_bytes(2, "big") + note + data[2:])


def paint(folder):
    folder.mkdir()
    for name, size in (("wide.jpg", (3000, 2000)), ("turned.jpg", (3000, 2000)), ("long.jpg", (6000, 1000)),
                       ("small.png", (300, 200)), ("hidden.jpg", (640, 480)), ("gone.jpg", (640, 482))):
        player_pictures.paint(str(folder / name), size, "yellow", "black")
    turned(folder / "turned.jpg")
    film(folder)


def film(folder):
    """Four videos of three seconds, as phones and cameras write them."""
    def make(name, *options):
        subprocess.run(["ffmpeg", "-nostdin", "-v", "error", *options, str(folder / name)], check=True)

    picture = ("-f", "lavfi", "-i", "testsrc2=s=640x360:r=25:d=3")
    tone = ("-f", "lavfi", "-i", "sine=f=440:r=48000:d=3")
    h264 = ("-pix_fmt", "yuv420p", "-c:v", "libx264", "-g", "25")
    # The sound is the first track.
    make("film.mp4", *picture, *tone, "-map", "1:a", "-map", "0:v", *h264, "-c:a", "aac")
    make("other.mkv", *picture, *tone, "-map", "1:a", "-map", "0:v", *h264, "-c:a", "aac")
    # Two phones that somebody has held upright. A browser needs a copy only of the first one.
    make("lying.mp4", *picture, "-pix_fmt", "yuv420p", "-c:v", "libx265", "-x265-params", "log-level=error", "-tag:v", "hvc1")
    make("hevc.mp4", "-display_rotation", "90", "-i", str(folder / "lying.mp4"), "-c", "copy")
    make("h264.mp4", "-display_rotation", "90", "-i", str(folder / "film.mp4"), "-c", "copy")
    (folder / "lying.mp4").unlink()


def run(work, client):
    paint(work / "pictures")
    sealed = ("--network", f"container:{ROOM}-queue")
    start(f"{ROOM}-queue", QUEUE, "--network", "none", "--memory", "128m",
          command=("valkey-server", "--bind", "127.0.0.1", "--save", ""))
    start(f"{ROOM}-database", DATABASE, *sealed, "--memory", "1g", "--shm-size", "128m",
          "--tmpfs", "/data-pg:rw,size=768m,mode=1777", "--env", "PGDATA=/data-pg/db", "--env", "POSTGRES_USER=postgres",
          "--env", "POSTGRES_PASSWORD=lab", "--env", "POSTGRES_DB=immich")
    end = time.monotonic() + 30
    ready = ["docker", "exec", f"{ROOM}-database", "pg_isready", "-q", "-h", "127.0.0.1", "-U", "postgres", "-d", "immich"]
    while subprocess.run(ready).returncode:
        require(time.monotonic() < end, "Waited too long for the database")
        time.sleep(0.2)
    start(ROOM, SERVER, *sealed, "--memory", "2g", "--tmpfs", "/data:rw,size=256m,mode=1777",
          "--volume", f"{work / 'pictures'}:/pictures:ro", "--env", "TZ=UTC", "--env", "IMMICH_MACHINE_LEARNING_ENABLED=false",
          "--env", "DB_HOSTNAME=127.0.0.1", "--env", "DB_USERNAME=postgres", "--env", "DB_PASSWORD=lab",
          "--env", "DB_DATABASE_NAME=immich", "--env", "REDIS_HOSTNAME=127.0.0.1")
    try:
        docker("exec", "--interactive", "--env", "LAB_PASSWORD", ROOM, "node", "--input-type=module", "-", timeout=120,
               input=Path(__file__).with_suffix(".mjs").read_bytes(), env={**os.environ, "LAB_PASSWORD": PASSWORD})
        docker("run", "--rm", "--interactive", "--pull", "never", "--name", f"{ROOM}-player", "--label", "lumo-lab=1", *sealed,
               "--read-only", "--cap-drop", "ALL", "--security-opt", "no-new-privileges", "--tmpfs", "/work:mode=1777", "--workdir", "/work",
               "--user", f"{os.getuid()}:{os.getgid()}",
               "--env", "LUMO_TEST_LIBRARY=isolated", "--env", "LUMO_PLAYER_CHECK=immich",
               "--volume", "/usr/lib:/host:ro", "--volume", f"{client}:/player:ro",
               "--entrypoint", "/host/ld-linux-x86-64.so.2", SERVER, "--library-path", "/host", "/player",
               input=(PASSWORD + "\n").encode(), timeout=60)
    except BaseException:
        subprocess.run(["docker", "logs", "--tail", "25", ROOM])
        raise


def main():
    work, client = (Path(path).resolve() for path in sys.argv[1:])
    for image in (SERVER, DATABASE, QUEUE):
        found = subprocess.run(["docker", "image", "inspect", image], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        require(found.returncode == 0, f"This check needs the image {image}. It does not download it.")
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    try:
        run(work, client)
    finally:
        names = [ROOM + end for end in ("-player", "", "-database", "-queue")]
        subprocess.run(["docker", "rm", "--force", "--volumes", *names], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


main()
