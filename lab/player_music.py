# SPDX-License-Identifier: GPL-2.0-or-later
"""Music in the forms that a household has, and whether Player gets all of it without a gap.

Called from player.py for `make check-player-music`, inside the network namespace of tools/jellyfin.sh.
`make` writes the songs before the server starts, and `add` turns them into a library and a playlist.
player/examples/delivery/music.rs then goes through the lists and plays an album. Each song is one tone,
so `compare` can hear in the delivered sound which song it is and where the next one begins. Nothing
here reaches a loudspeaker.
"""
from array import array
from copy import copy
from pathlib import Path
import subprocess
import time

from check_helpers import require

RATE = 48000
# The file, its tags, how long it is and its tone. An album on two discs, in three forms: what
# a CD has, a lossy file, and six channels in 96 kHz.
SONGS = {
    "The Lanterns/The Tides/1-01 Low.flac": ("1", "1", 8, 440, ["-ar", "44100"]),
    "The Lanterns/The Tides/1-02 Broken.mp3": ("2", "1", 3, 990, []),
    "The Lanterns/The Tides/1-03 Middle.mp3": ("3", "1", 7, 660, ["-ar", "44100"]),
    "The Lanterns/The Tides/2-01 High.flac": ("1", "2", 9, 880, ["-ar", "96000", "-ac", "6"]),
    "Nora Vale/Paper Maps/01 Unfolded.m4a": ("1", "1", 6, 550, []),
    "Nora Vale/Paper Maps/02 Folded.opus": ("2", "1", 6, 550, []),
    "Street.mp3": (None, None, 6, 330, []),
}


def make():
    for name, (track, disc, seconds, tone, options) in SONGS.items():
        path = Path("music", name)
        path.parent.mkdir(parents=True, exist_ok=True)
        tags = {"title": path.stem.split(" ")[-1]}
        if track:
            owner, album = path.parts[1:3]
            guest = owner == "Nora Vale" and track == "1"
            tags |= {"artist": owner + ("; The Lanterns" if guest else ""), "album_artist": owner, "album": album,
                     "track": track, "disc": disc, "date": "2023"}
        tags = [option for tag in tags.items() for option in ("-metadata", "=".join(tag))]
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"sine={tone}:r=48000:d={seconds}",
                        "-ac", "2", *options, *tags, str(path)], check=True)


def shelve(viewer, name, kind, types):
    """A library of this kind with everything in the folder of its name."""
    options = {"EnableInternetProviders": False, "EnableRealtimeMonitor": False,
               # Two names in one tag are two artists.
               "UseCustomTagDelimiters": True, "CustomTagDelimiters": [";"], "DelimiterWhitelist": [],
               "PathInfos": [{"Path": f"/work/{name.lower()}"}],
               "TypeOptions": [{"Type": item, "ImageFetchers": [], "MetadataFetchers": []} for item in types]}
    viewer.request(f"/Library/VirtualFolders?name={name}&paths=%2Fwork%2F{name.lower()}&refreshLibrary=false"
                   f"&collectionType={kind}", {"LibraryOptions": options})


def add(viewer):
    shelve(viewer, "Music", "music", ("MusicArtist", "MusicAlbum", "Audio"))
    viewer.request("/Library/Refresh", {})
    end = time.monotonic() + 45
    path = f"/Items?userId={viewer.user}&recursive=true&includeItemTypes=Audio"
    # The length of a song comes a moment later than its name. One has none.
    while True:
        songs = viewer.request(path)["Items"]
        if sum(1 for song in songs if song.get("RunTimeTicks")) >= len(SONGS):
            break
        require(time.monotonic() < end, f"The server did not read the songs: {[song['Name'] for song in songs]}")
        time.sleep(0.2)
    while viewer.request(f"/Items?userId={viewer.user}&recursive=true&includeItemTypes=MusicAlbum&limit=0"
                         )["TotalRecordCount"] != 2:
        require(time.monotonic() < end, "The server did not find the albums")
        time.sleep(0.2)
    # The server knows this one, and later nothing in it can be played.
    Path("music/The Lanterns/The Tides/1-02 Broken.mp3").write_bytes(b"no music " * 2000)
    ids = {song["Name"]: song["Id"] for song in songs}
    guest = copy(viewer)
    guest.open_phone()
    guest.request("/Playlists", {"Name": "Evening", "Ids": [ids["High"], ids["Unfolded"]], "UserId": guest.user,
                                 "MediaType": "Audio"})


def parts(name, rates=None):
    """Separate the TV's two sound routes and check every border against the same clock."""
    aac = Path(name + ".aac").read_bytes()
    pcm = Path(name + ".pcm").read_bytes()
    sizes = [int(n) for n in Path(name + ".sizes").read_text().split()]
    times = [int(at) / 1e6 for at in Path(name + ".times").read_text().split()]
    found, raw, coded = [], 0, 0
    require(len(times) in (len(sizes), len(sizes) + 1), "Missing timestamps")
    for i, size in enumerate(sizes):
        if size:
            require(size % 4 == 0, "Incomplete stereo pair")
            form = "s16le", RATE, 2
            data = pcm[raw:raw+size]
            raw += size
            seconds = size / (4 * RATE)
        else:
            head = aac[coded:coded+7]
            # Jellyfin's generated tracks and stereo copies are 48 kHz.
            rate = RATE if rates is None else rates[head[2] >> 2 & 15]
            length = (head[3] & 3) << 11 | head[4] << 3 | head[5] >> 5
            form = "aac", rate, (head[2] & 1) << 2 | head[3] >> 6
            data = aac[coded:coded+length]
            coded += length
            seconds = 1024 / rate
        if i + 1 < len(times):
            require(abs(times[i+1] - times[i] - seconds) < 3e-6, f"{name}: a gap at {times[i]} s")
        if not found or found[-1][0] != form:
            found.append((form, bytearray(), times[i]))
        found[-1][1].extend(data)
    require(raw == len(pcm) and coded == len(aac), f"{name}: the times and sound differ")
    result = []
    for (kind, rate, channels), sound, start in found:
        source = ["-ar", str(rate), "-ac", str(channels)] if kind == "s16le" else []
        pairs = array("h", subprocess.run([
            "ffmpeg", "-nostdin", "-v", "error", "-xerror", "-f", kind, *source, "-i", "pipe:0",
            "-ac", "1", "-f", "s16le", "pipe:1"], input=sound, stdout=subprocess.PIPE, check=True).stdout)
        step = rate // 10
        tones = [sum((a < 0) != (b < 0) for a, b in zip(pairs[i:i+step], pairs[i+1:i+step])) * 5
                 for i in range(0, len(pairs) - step, step)]
        result.append((rate, channels, start, len(pairs) / rate, tones))
    return times[0], times[-1], result


def tones(name):
    start, end, groups = parts(name)
    require(abs(sum(group[3] for group in groups) - (end - start)) < .04, f"{name}: the times and sound differ")
    return start, end, [pitch for group in groups for pitch in group[4]]


def originals():
    for name, duration, freq in [("flac", 8, 440), ("mp3", 7, 660), ("m4a", 6, 550)]:
        start, end, heard = tones(name)
        require(1.46 < start <= 1.5 and abs(end - duration) < .05, f"{name}: played from {start} to {end}")
        require(heard and all(abs(tone - freq) <= 15 for tone in heard[1:-1]), f"Wrong sound in {name}")
        if name == "m4a":
            original = subprocess.check_output(["ffmpeg", "-nostdin", "-v", "error", "-i",
                "music/Nora Vale/Paper Maps/01 Unfolded.m4a", "-c:a", "copy", "-f", "adts", "pipe:1"])
            got = Path(name + ".aac").read_bytes()
            require(got and original.endswith(got), "AAC was converted")
        else:
            require(Path(name + ".pcm").stat().st_size == (duration - 1.5) * RATE * 4, f"{name}: wrong sample count")
    print("Original FLAC, MP3 and AAC played from 1.5 s, correct tones and lengths, AAC packets unchanged.")


def compare():
    originals()
    start, end, heard = tones("album")
    expected = [(tone, seconds) for name, (_, _, seconds, tone, _) in SONGS.items() if "Tides" in name and "Broken" not in name]
    require(start == 0 and abs(end - 24) < .2, f"The album lasts from {start} to {end} s")
    at = 0
    for tone, seconds in expected:
        # The codec and the border can take a tenth of a second each.
        part = heard[round(at * 10) + 2:round((at + seconds) * 10) - 2]
        require(all(abs(pitch - tone) <= 15 for pitch in part), f"{tone} Hz from {at} s: {part}")
        at += seconds
    quiet = sum(pitch < 100 for pitch in heard)
    require(quiet <= 2, f"{quiet} silent tenths")
    start, end, heard = tones("jump")
    require(6.45 < start <= 6.5 and abs(end - 9) < .1, f"The jump plays from {start} to {end} s")
    require(all(abs(pitch - 880) <= 15 for pitch in heard[1:-1]), f"The jump plays {heard}")
    print("Player found artists, albums, loose songs and a playlist. An album in three forms came as one "
          f"stream of 24 s without a gap and without its broken file. A jump to 6.5 s began at {start:.2f} s.")
