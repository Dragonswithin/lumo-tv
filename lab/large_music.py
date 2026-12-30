# SPDX-License-Identifier: GPL-2.0-or-later
"""Measure the actual Player lists against a large disposable Navidrome library.

Run python3 -B lab/large_music.py from the repository root after make fetch-player-navidrome.
LUMO_SOURCES supplies the locked crates and NAVIDROME_SOURCES can name a separate archive
directory. A network namespace contains only this fixture, the server and the Player example.
The server indexes real tags. No prepared database, playback, persistent login or LAN connection.
"""
import os
from pathlib import Path
import subprocess
import tempfile
import time


ALBUMS = 12000
TRACKS = 5
# Include signs, digits, accents and articles. The server orders these by its own rules.
SAMPLES = ("#Zero", "!Start", "2 Nights", "10 Nights", "A Record", "An Orange", "The Blue",
           "Äther", "Übung", "Été", "Echo", "Zulu", "Away", "Orange")


def tag(key, value):
    """One UTF-16 text frame in an ID3v2.3 tag."""
    data = b"\x01" + value.encode("utf-16")
    return key + len(data).to_bytes(4, "big") + b"\0\0" + data


def make(count):
    """Give each artist two albums. One letter alone has more than Player's flat list limit."""
    sound = subprocess.run(
        ["ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i", "anullsrc=r=22050:cl=mono",
         "-t", "2", "-codec:a", "libmp3lame", "-b:a", "8k", "-id3v2_version", "0", "-write_xing", "0",
         "-f", "mp3", "pipe:1"], stdout=subprocess.PIPE, check=True).stdout
    for i in range(count):
        artist = f"{chr(65 + i // 2 % 26)}rtist {i // 2:04}"
        initial = "M" if i < 2500 else chr(65 + i % 26)
        album = SAMPLES[i] if i < len(SAMPLES) else f"{initial}usic {i:05}"
        common = tag(b"TPE1", artist) + tag(b"TPE2", artist) + tag(b"TALB", album)
        folder = Path("music", f"{i // 2:04}", f"{i:05}")
        folder.mkdir(parents=True)
        for n in range(1, TRACKS + 1):
            frames = common + tag(b"TRCK", str(n)) + tag(b"TIT2", f"Song {i:05}.{n}")
            size = bytes((len(frames) >> shift) & 127 for shift in (21, 14, 7, 0))
            (folder / f"{n}.mp3").write_bytes(b"ID3\3\0\0" + size + frames + sound)


def indexed(count):
    from navidrome import ask, wait
    wait("Navidrome", lambda: ask("ping"))
    total = count * TRACKS
    wait("the complete scan", lambda: (
        (status := ask("getScanStatus")["scanStatus"]).get("count") == total and not status["scanning"]), 360)


def measure():
    from navidrome import PASSWORD, running, settings
    start = time.monotonic()
    make(ALBUMS)
    with running("navidrome", ["/navidrome"], settings()):
        indexed(ALBUMS)
        print(f"Indexed {ALBUMS * TRACKS} songs in {time.monotonic() - start:.1f}s", flush=True)
        subprocess.run(["/player", str(ALBUMS)], input=PASSWORD + "\n", text=True, check=True, timeout=240)


def isolate(work, archive, client):
    subprocess.run(["python3", "-BI", "tools/sources.py", archive, work, "--navidrome"], check=True)
    name = Path(Path("tools/navidrome.lock").read_text().split()[-1]).name
    subprocess.run(["bsdtar", "-xf", archive / name, "-C", work, "--no-same-owner", "--no-same-permissions",
                    "navidrome"], check=True)
    (work / "run").mkdir()
    (work / "passwd").write_text(f"lumo:x:{os.getuid()}:{os.getgid()}:Lumo:/work:/bin/false\n")
    subprocess.run([
        "bwrap", "--unshare-all", "--die-with-parent", "--new-session", "--clearenv",
        "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib", "/lib64",
        "--symlink", "usr/bin", "/bin", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp",
        "--setenv", "HOME", "/work", "--setenv", "TMPDIR", "/work", "--setenv", "PATH", "/usr/bin",
        "--setenv", "LC_ALL", "C.UTF-8", "--setenv", "TZ", "UTC", "--setenv", "PYTHONPATH", "/lab",
        "--setenv", "LUMO_TEST_LIBRARY", "isolated", "--ro-bind", work / "passwd", "/etc/passwd",
        "--ro-bind", work / "navidrome", "/navidrome", "--ro-bind", client, "/player",
        "--ro-bind", Path("lab").resolve(), "/lab", "--bind", work / "run", "/work", "--chdir", "/work",
        "--", "python3", "-sB", "-c", "import large_music; large_music.measure()",
    ], check=True, timeout=660)


def main():
    sources = Path(os.environ.get("LUMO_SOURCES", "sources")).resolve()
    archive = Path(os.environ.get("NAVIDROME_SOURCES", sources)).resolve()
    with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR", "/var/tmp")) as tmp:
        work = Path(tmp)
        command = ["cargo", "build", "--quiet", "--locked", "--offline", "--manifest-path", "player/Cargo.toml",
                   "--example", "large_music"]
        if (sources / "vendor").is_dir():
            command += ["--config", 'source.crates-io.replace-with="vendor"', "--config",
                        f'source.vendor.directory="{sources / "vendor"}"']
        subprocess.run(command, env={**os.environ, "TMPDIR": tmp, "CARGO_TARGET_DIR": str(work / "target")}, check=True)
        isolate(work, archive, work / "target/debug/examples/large_music")


if __name__ == "__main__":
    main()
