# SPDX-License-Identifier: GPL-2.0-or-later
"""Audiobooks in the forms that a household has, and whether Player finds the place in them again.

Called from player.py for `make check-player-books`, inside the network namespace of tools/jellyfin.sh.
`make` writes the books before the server starts, and `add` turns them into a library. The other
library has a book to read. player/examples/delivery/books.rs then opens the books and plays over the
borders of their chapters. Each chapter is one tone, so `compare` can hear in the delivered sound where
it begins. The server keeps a place only after five minutes of a file and until five minutes before its
end, so each file has more than ten. Nothing here reaches a loudspeaker.
"""
from pathlib import Path
import subprocess
import time

from check_helpers import require
from player_music import shelve, tones

# When each chapter begins in the file, and the tone of it.
MARKS = [("Arrival", 0, 440), ("The Keeper", 310, 660), ("Departure", 510, 880)]
END = 900
# Track, title, tone.
FILES = [(1, "Dawn", 330), (2, "Noon", 550), (3, "Dusk", 770)]
LENGTH = 650


def write(path, sounds, *options):
    """One tone after the other, in a small file."""
    path.parent.mkdir(parents=True, exist_ok=True)
    inputs = [option for tone, seconds in sounds
              for option in ("-f", "lavfi", "-i", f"sine={tone}:r=24000:d={seconds}")]
    subprocess.run(["ffmpeg", "-v", "error", *inputs, *options, "-filter_complex",
                    f"concat=n={len(sounds)}:v=0:a=1", "-b:a", "48k", str(path)], check=True)


def make():
    marks = [*MARKS, (None, END, None)]
    text = ";FFMETADATA1\ntitle=Harbor Lights\nalbum=Harbor Lights\nartist=Ada Reed\n"
    for (name, start, _), (_, end, _) in zip(marks, marks[1:]):
        text += f"[CHAPTER]\nTIMEBASE=1/1\nSTART={start}\nEND={end}\ntitle={name}\n"
    Path("marks.txt").write_text(text)
    sounds = [(tone, end - start) for (_, start, tone), (_, end, _) in zip(marks, marks[1:])]
    write(Path("books/Ada Reed/Harbor Lights/Harbor Lights.m4b"), sounds, "-i", "marks.txt",
          "-map_metadata", str(len(sounds)))
    for track, title, tone in FILES:
        tags = {"title": title, "artist": "Ada Reed", "album": "Long Road", "track": track}
        write(Path(f"books/Ada Reed/Long Road/{track:02}.mp3"), [(tone, LENGTH)],
              *(option for tag in tags.items() for option in ("-metadata", f"{tag[0]}={tag[1]}")))
    for name in ("Loose One", "Loose Two"):
        write(Path(f"books/{name}.mp3"), [(440, 30)])
    paper = Path("reading/Tom Hale/Paper/Paper.epub")
    paper.parent.mkdir(parents=True)
    paper.write_bytes(b"PK")


def add(viewer):
    for name in ("Books", "Reading"):
        shelve(viewer, name, "books", ("Book", "AudioBook"))
    viewer.request("/Library/Refresh", {})
    end = time.monotonic() + 45
    path = f"/Items?userId={viewer.user}&recursive=true&includeItemTypes=AudioBook,Book"
    while True:
        books = viewer.request(path)["Items"]
        # Every file with sound has a length, and the one to read has none.
        if sum(1 for book in books if book["Type"] == "AudioBook" and book.get("RunTimeTicks")) == 6 and len(books) == 7:
            return
        require(time.monotonic() < end, f"The server did not read the books: {[book['Name'] for book in books]}")
        time.sleep(0.2)


def compare():
    # From 490 s in the file on, over the mark at 510 s. The first tenth of a second fades in, because
    # the decoder has no frame before it.
    start, _, heard = tones("marks")
    require(489.9 < start <= 490, f"The book begins at {start} s")
    before, after = heard[1:195], heard[205:345]
    require(all(abs(pitch - 660) <= 15 for pitch in before), f"Before the mark: {before}")
    require(all(abs(pitch - 880) <= 15 for pitch in after), f"After the mark: {after}")
    # From 640 s on, 10 s of the first file and 20 s of the next one.
    start, _, heard = tones("files")
    require(639.9 < start <= 640, f"The files begin at {start} s")
    require(all(abs(pitch - 330) <= 15 for pitch in heard[1:97]), f"The first file: {heard[1:97]}")
    require(all(abs(pitch - 550) <= 15 for pitch in heard[104:295]), f"The next file: {heard[104:295]}")
    size, times = Path("later.aac").stat().st_size, Path("later.times").read_text().split()
    rate = size * 8 / ((int(times[-1]) - int(times[0])) / 1e6) / 1000
    require(rate < 150, f"A voice takes {rate:.0f} kbit/s")
    print("Player found a book in one file and one in three, hid a library with books to read, and played over "
          f"both kinds of borders without a gap, at {rate:.0f} kbit/s. The place was there again after a new look.")
