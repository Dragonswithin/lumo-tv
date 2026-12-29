# SPDX-License-Identifier: GPL-2.0-or-later
"""Kinds of libraries, lists and subtitles that a household has besides films.

Called from player.py for `make check-player-library`, inside the network namespace of
tools/jellyfin.sh. `make` writes the generated files before the server starts, and `add`
turns them into libraries, a collection and a playlist. The Player client in player/examples/delivery.rs then compares
what it gets. All videos are one silent clip. The photos are empty files, because a
server lists them by their name.
"""
from copy import copy
from pathlib import Path
import shutil
import subprocess
import time

from check_helpers import require

# More than the 256 entries of one answer before the first video.
PHOTOS = 300
KINDS = {"Films": "movies", "Home": "homevideos", "Clips": "musicvideos", "Mixed": None, "Music": "music"}
TYPES = ("Video", "Photo", "PhotoAlbum", "Folder", "Movie", "MusicVideo", "MusicArtist", "MusicAlbum", "Audio",
         "BoxSet", "Playlist")
# By year they are the other way round than by name.
SERIES = ("Amber (2012)", "Birch (2001)")
# The server makes one film of these two files.
PARTS = ("Birch (2001) - part1", "Birch (2001) - part2")
CUE = "1\n00:00:01,000 --> 00:00:03,000\n{}\n"


def make(film):
    clip = Path("clip.mp4")
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24:duration=3",
        "-an", "-c:v", "libx264", "-preset", "veryfast", str(clip),
    ], check=True)
    for name in ("Home/Trip/Z Boat.mp4", "Home/Garden/Roses.mp4", "Clips/Some Band/Some Band - Tide.mp4",
                 "Mixed/Holiday/Beach.mp4", "Mixed/Holiday/Pool.mp4", "Films/Amber (2012)/Amber (2012).mp4",
                 *(f"Films/Birch (2001)/{part}.mp4" for part in PARTS)):
        path = Path("more", name)
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(clip, path)
    for number in range(PHOTOS):
        Path(f"more/Home/Trip/A{number:03}.jpg").touch()
    song = Path("more/Music/Singer/Album/01 Song.flac")
    song.parent.mkdir(parents=True)
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "anullsrc=r=44100:cl=stereo", "-t", "2",
                    str(song)], check=True)
    # One inside the film, with a letter in another encoding.
    inside = Path("inside.srt")
    inside.write_bytes(CUE.format("Caf\xe9 &amp; Bar").encode("latin-1"))
    subprocess.run(["ffmpeg", "-v", "error", "-i", str(film), "-i", str(inside), "-map", "0:v", "-map", "1",
                    "-c", "copy", "-metadata:s:s:0", "language=fre", "inside.mkv"], check=True)
    Path("inside.mkv").replace(film)
    film.with_suffix(".de.srt").write_text(CUE.format("Salt &amp; <i>Smoke</i>"))
    film.with_suffix(".es.vtt").write_text(
        "WEBVTT\n\n00:01.000 --> 00:03.000\nSalt &amp; <c.red>Smoke</c>\n")
    film.with_suffix(".it.ass").write_text(
        "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize\n"
        "Style: Default,Arial,20\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, "
        "MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,"
        "{\\an8}Salt\\h&\\N{\\i1}Smoke{\\i0}\n")


def add(viewer):
    for name, kind in KINDS.items():
        # Without fetchers, because the namespace has nothing to draw posters with.
        options = {"EnablePhotos": True, "EnableInternetProviders": False, "EnableRealtimeMonitor": False,
                   "PathInfos": [{"Path": f"/work/more/{name}"}],
                   "TypeOptions": [{"Type": t, "ImageFetchers": [], "MetadataFetchers": []} for t in TYPES]}
        viewer.request(f"/Library/VirtualFolders?name={name}&paths=%2Fwork%2Fmore%2F{name}&refreshLibrary=false"
                       + (f"&collectionType={kind}" if kind else ""), {"LibraryOptions": options})
    viewer.request("/Library/Refresh", {})
    end = time.monotonic() + 45
    # Two films of the usual library, seven videos and the photos.
    while (seen := viewer.request(f"/Items?userId={viewer.user}&recursive=true&mediaTypes=Video,Photo&limit=0")
           ["TotalRecordCount"]) != 9 + PHOTOS:
        require(time.monotonic() < end, f"The server found only {seen} files")
        time.sleep(0.2)
    # The length of a video comes a moment later than its name.
    while any(not item.get("RunTimeTicks") for item in viewer.request(
            f"/Items?userId={viewer.user}&recursive=true&mediaTypes=Video")["Items"]):
        require(time.monotonic() < end, "The server did not read the videos")
        time.sleep(0.2)
    ids = {item["Name"]: item["Id"] for item in viewer.request(
        f"/Items?userId={viewer.user}&recursive=true&mediaTypes=Video")["Items"]}
    films = [ids[film] for film in SERIES]
    viewer.request(f"/Collections?name=Trees&ids={','.join(films)}", {})
    # A playlist belongs to the person who has made it.
    guest = copy(viewer)
    guest.open_phone()
    for name, kind, content in (("Evening", "Video", [ids["Pool"], *films]), ("Songs", "Audio", [])):
        guest.request("/Playlists", {"Name": name, "Ids": content, "UserId": guest.user, "MediaType": kind})
