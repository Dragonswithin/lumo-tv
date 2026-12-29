# SPDX-License-Identifier: GPL-2.0-or-later
"""Kinds of libraries, lists and subtitles that a household has besides films.

Called from player.py for `make check-player-library`, inside the network namespace of
tools/jellyfin.sh. `make` writes the generated files before the server starts, and `add`
turns them into libraries, a collection and a playlist. The Player client in
player/examples/delivery/main.rs then compares what it gets. `player_music.py` has more songs than the one here. All videos are one silent clip. The photos are empty files, because a
server lists them by their name.
"""
from copy import copy
from pathlib import Path
import shutil
import struct
import subprocess
import time

from check_helpers import add_chapters, require

# More than the 256 entries of one answer before the first video.
PHOTOS = 300
KINDS = {"Films": "movies", "Shows": "tvshows", "Home": "homevideos", "Clips": "musicvideos", "Mixed": None, "Music": "music"}
TYPES = ("Video", "Photo", "PhotoAlbum", "Folder", "Movie", "MusicVideo", "MusicArtist", "MusicAlbum", "Audio",
         "Series", "Season", "Episode",
         "BoxSet", "Playlist")
# By year they are the other way round than by name.
SERIES = ("Amber (2012)", "Birch (2001)")
# Two seasons of a show. The second file of the first one has two episodes.
EPISODES = ("Season 01/Harbor S01E01", "Season 01/Harbor S01E02-E03", "Season 02/Harbor S02E01")
# The server makes one film of these two files.
PARTS = ("Birch (2001) - part1", "Birch (2001) - part2")
CUE = "1\n00:00:01,000 --> 00:00:03,000\n{}\n"


def disc(path):
    """Subtitles as a Blu-ray disc has them: a white box from 1 to 3 s, in a picture of 640x360."""
    width, height, left, top = 320, 40, 160, 300

    def part(kind, seconds, data=b""):
        return b"PG" + struct.pack(">IIBH", seconds * 90000, 0, kind, len(data)) + data

    def screen(number, state, *things):
        return struct.pack(">HHBHBBBB", 640, 360, 0x10, number, state, 0, 0, len(things)) + b"".join(things)

    area = struct.pack(">BBHHHH", 1, 0, left, top, width, height)
    white = bytes([0, 0, 1, 235, 128, 128, 255])
    # Each line is one run of the first color.
    lines = bytes([0, 0xC0 | width >> 8, width & 255, 1, 0, 0]) * height
    box = (struct.pack(">HBB", 0, 0, 0xC0) + (len(lines) + 4).to_bytes(3, "big")
           + struct.pack(">HH", width, height) + lines)
    shows = screen(0, 0x80, struct.pack(">HBBHH", 0, 0, 0, left, top))
    path.write_bytes(part(0x16, 1, shows) + part(0x17, 1, area) + part(0x14, 1, white) + part(0x15, 1, box)
                     + part(0x80, 1) + part(0x16, 3, screen(1, 0)) + part(0x17, 3, area) + part(0x80, 3))


def make(film):
    clip = Path("clip.mp4")
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=24:duration=3",
        "-an", "-c:v", "libx264", "-preset", "veryfast", str(clip),
    ], check=True)
    for name in ("Home/Trip/Z Boat.mp4", "Home/Garden/Roses.mp4", "Clips/Some Band/Some Band - Tide.mp4",
                 "Mixed/Holiday/Beach.mp4", "Mixed/Holiday/Pool.m4v", "Films/Amber (2012)/Amber (2012).mp4",
                 *(f"Films/Birch (2001)/{part}.mp4" for part in PARTS),
                 *(f"Shows/Harbor (2010)/{episode}.mp4" for episode in EPISODES)):
        path = Path("more", name)
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(clip, path)
    # As a phone or a camera has it. The server calls this file and the .m4v a mov.
    subprocess.run(["ffmpeg", "-v", "error", "-i", str(clip), "-c", "copy", "more/Mixed/Holiday/Sand.mov"], check=True)
    subtitles, signs = Path("signs.sup"), Path("more/Films/Signs (1990)/Signs (1990).mkv")
    disc(subtitles)
    signs.parent.mkdir()
    # Dark, so that a white box stands out, and longer than the 5 s before its end, where the server
    # begins if somebody jumps to a later place. The same subtitles as on a Blu-ray disc, a DVD
    # and in a broadcast.
    dark = "color=c=0x101010:size=640x360:rate=24:duration=12"
    tracks = [("copy", "eng"), ("dvdsub", "ger"), ("dvbsub", "gre")]
    options = [option for number, (codec, language) in enumerate(tracks)
               for option in ("-map", "1:s", f"-c:s:{number}", codec,
                              f"-metadata:s:s:{number}", f"language={language}")]
    subprocess.run(["ffmpeg", "-v", "error", "-copyts", "-f", "lavfi", "-i", dark, "-fix_sub_duration",
                    "-i", str(subtitles), "-map", "0:v", "-c:v", "libx264", "-preset", "veryfast", *options,
                    "-disposition:s:0", "default", str(signs)], check=True)
    add_chapters(signs, ("Intro", None, "Caf\u00e9"), 5)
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
    # Two films of the usual library, twelve videos and the photos.
    while (seen := viewer.request(f"/Items?userId={viewer.user}&recursive=true&mediaTypes=Video,Photo&limit=0")
           ["TotalRecordCount"]) != 14 + PHOTOS:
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
    segments(viewer, films[0])
    viewer.request(f"/Collections?name=Trees&ids={','.join(films)}", {})
    # A playlist belongs to the person who has made it.
    guest = copy(viewer)
    guest.open_phone()
    for name, kind, content in (("Evening", "Video", [ids["Pool"], *films]), ("Songs", "Audio", [])):
        guest.request("/Playlists", {"Name": name, "Ids": content, "UserId": guest.user, "MediaType": kind})


def segments(viewer, film):
    """Only a plugin fills this list, and there is none here. So the server's own description has to say
    what an entry looks like."""
    require(viewer.request(f"/MediaSegments/{film}")["Items"] == [], "Who has found an intro here?")
    about = viewer.request("/api-docs/openapi.json")
    require("/MediaSegments/{itemId}" in about["paths"], "The parts of a film have another address")
    forms = about["components"]["schemas"]
    fields = forms["MediaSegmentDto"]["properties"]
    require({"Type", "StartTicks", "EndTicks"} <= set(fields), f"Other fields: {sorted(fields)}")
    require({"Intro", "Recap", "Outro"} <= set(forms["MediaSegmentType"]["enum"]), "Other kinds of parts")


def compare():
    """The box is in the pictures from 1 to 3 s, also if the film starts between them."""
    for name in ("eng-0", "eng-2", "deu-0", "ell-0"):
        # The part of the picture that has the box, as one point for each picture.
        light = subprocess.check_output([
            "ffmpeg", "-nostdin", "-v", "error", "-i", name + ".h264", "-vf", "crop=320:40:160:300,scale=1:1",
            "-pix_fmt", "gray", "-fps_mode", "passthrough", "-f", "rawvideo", "pipe:1"])
        times = [int(time) / 1e6 for time in Path(name + ".times").read_text().split()]
        require(len(times) == len(light) == 24 * (12 - int(name[-1])), f"{name}: {len(light)} pictures")
        lit = [time for time, value in zip(times, light) if value > 120]
        begin = max(1, int(name[-1]))
        # FFmpeg is up to 0.17 s late with the subtitles that are there after a jump, and with the end
        # of others in some runs.
        require(lit and -.05 <= lit[0] - begin <= .33 and -.05 <= lit[-1] - 3 <= .33,
                f"{name}: subtitles from {lit[:1]} to {lit[-1:]}")
