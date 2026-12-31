# SPDX-License-Identifier: GPL-2.0-or-later
"""Two generated silent clips, a fresh Jellyfin and the normal Player library client."""
import json
import os
import re
from pathlib import Path
import secrets
import select
import subprocess
from check_helpers import add_chapters, require


def clip(name, codec, suffix, seconds=10):
    folder = Path("media", name)
    folder.mkdir(parents=True)
    path = (folder / name).with_suffix(suffix)
    settings = ["-x265-params", "log-level=error:pools=2:frame-threads=2"] if codec == "libx265" else []
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"testsrc2=size=320x180:rate=24:duration={seconds}",
        "-an", "-c:v", codec, "-threads", "2", "-preset", "veryfast", "-g", "48", "-sc_threshold", "0",
        *settings, str(path),
    ], check=True)
    return path


def remove_index(path):
    # Keep the duration and all cluster offsets in the generated file.
    # Replace only the seek directory and the cue table with EBML Void.
    data = bytearray(path.read_bytes())
    for tag in ("114d9b74", "1c53bb6b"):
        start = data.rindex(bytes.fromhex(tag))
        size = start + 4
        width = 9 - data[size].bit_length()
        require(1 <= width <= 8, "Invalid test record")
        payload = int.from_bytes(data[size:size+width], "big") ^ (1 << (7 * width))
        end = size + width + payload
        length = end - start - 9
        require(0 <= length and end <= len(data), "Invalid test record size")
        require(end < 4096 if tag == "114d9b74" else end == len(data), "Unexpected generated MKV layout")
        data[start:end] = bytes([0xec]) + ((1 << 56) | length).to_bytes(8, "big") + bytes(length)
    path.write_bytes(data)


def packets(path):
    record = subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_packets",
        "-show_entries", "packet=pts_time,data_hash", "-show_data_hash", "sha256",
        "-of", "json", str(path),
    ])
    return [(p["data_hash"], float(p["pts_time"])) for p in json.loads(record)["packets"]]


def check_references(path):
    trace = subprocess.run([
        "ffmpeg", "-v", "info", "-i", str(path), "-an", "-c:v", "copy",
        "-bsf:v", "trace_headers", "-f", "null", "-",
    ], check=True, stderr=subprocess.PIPE)
    counts = set(re.findall(rb"max_num_ref_frames[^=\n]*= (\d+)", trace.stderr))
    require(counts == {b"13"}, "Expected exactly 13 AVC references")


def uhd_sample():
    # The caller points at the known clear lab fixture. Keep only
    # the video packets inside the temporary server directory.
    original = Path("media/Coast/Coast.mp4")
    original.parent.mkdir()
    subprocess.run([
        "ffmpeg", "-nostdin", "-v", "error", "-protocol_whitelist", "file",
        "-f", "mov", "-i", "/sample.mp4", "-map", "0:v:0", "-c:v", "copy",
        "-an", "-sn", "-dn", "-map_metadata", "-1", "-map_chapters", "-1",
        "-tag:v", "hvc1", "-movflags", "+faststart", str(original),
    ], check=True)
    return original


def compare_uhd(original):
    print(Path("measure").read_text(), flush=True)
    expected = packets(original)
    seen = [int(t) for t in Path("present").read_text().splitlines()]
    require(len(expected) == len(seen) == 960, "Incomplete 4K test film")
    require(all(abs(got - round(pts * 1e6)) <= 1 for (_, pts), got in zip(expected, seen)),
            "4K composition time changed")

    def images(path):
        hashes = subprocess.check_output([
            "ffmpeg", "-nostdin", "-v", "error", "-xerror", "-threads", "3",
            "-i", str(path), "-an", "-map", "0:v:0", "-fps_mode", "passthrough",
            "-threads", "1", "-f", "framehash", "-hash", "sha256", "pipe:1",
        ], timeout=300)
        return [line.split(b",")[-1].strip() for line in hashes.splitlines()
                if line and not line.startswith(b"#")]

    frames = images(original)
    require(len(frames) == 960 and images("received.hevc") == frames,
            "Decoded 4K frame hashes differ")
    print("960 timestamps within 1 us. All 960 decoded pictures matched, including the first 96.")


def vp9_movies():
    """Ordinary profile 0, profile 0 with Opus and unsupported profile 2."""
    for name, suffix, pixels in [
            ("Shore", ".mkv", "yuv420p"), ("Tide", ".webm", "yuv420p"), ("Cove", ".mkv", "yuv420p10le")]:
        folder = Path("media", name)
        folder.mkdir(parents=True)
        sound = ["-f", "lavfi", "-i", "sine=frequency=440:duration=4:sample_rate=48000",
                 "-c:a", "libopus"] if name == "Tide" else ["-an"]
        subprocess.run([
            "ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
            f"testsrc2=size=416x240:rate=24:duration=4,format={pixels}", *sound, "-c:v", "libvpx-vp9",
            "-threads", "2", "-g", "24", "-speed", "4", "-crf", "36", "-b:v", "0",
            str(folder / (name + suffix)),
        ], check=True)

    # A silent WebM can exercise the file reader without an audio remux.
    Path("media/Beach").mkdir()
    subprocess.run(["ffmpeg", "-v", "error", "-i", "media/Shore/Shore.mkv",
                    "-c:v", "copy", "-an", "media/Beach/Beach.webm"], check=True)


def compare_vp9():
    import hashlib
    import struct

    def packets(name):
        got = []
        with Path(name).open("rb") as stream:
            while header := stream.read(12):
                pts, length = struct.unpack("<qI", header)
                data = stream.read(length)
                require(len(data) == length, "Short VP9 block")
                got.append((pts, hashlib.sha256(data).hexdigest()))
        return got

    for name, suffix in [("Shore", "mkv"), ("Beach", "webm"), ("Tide", "webm")]:
        source = Path("media", name, f"{name}.{suffix}")
        rows = json.loads(subprocess.check_output([
            "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_packets",
            "-show_data_hash", "sha256", "-show_entries", "packet=pts_time,data_hash",
            "-of", "json", str(source),
        ]))["packets"]
        original = [(round(float(p["pts_time"]) * 1e6), p["data_hash"].split(":")[1]) for p in rows]
        sent = packets(name + ".5")
        require(len(sent) == len(original) == 96, "Lost VP9 pictures")
        # An audio remux may move the origin to account for encoder delay.
        for (t, data), (u, sample) in zip(original, sent):
            require(data == sample and t - original[0][0] == u - sent[0][0], "Changed VP9 picture or pace")
        if name != "Tide":
            seek = packets(name + ".6")
            require(seek == original[-len(seek):], "Wrong VP9 pictures after seek")
    frames = subprocess.check_output([
        "ffmpeg", "-v", "error", "-xerror", "-threads", "2", "-f", "h264", "-i", "Cove.5",
        "-an", "-fps_mode", "passthrough", "-threads", "1", "-f", "framehash", "pipe:1",
    ])
    require(len([s for s in frames.splitlines() if s and not s.startswith(b"#")]) == 96,
            "Incomplete replacement for ten-bit VP9")
    print("Player kept the VP9 packets and intervals, sought in both files and converted ten-bit video.")


def phone_movies():
    for name, size in (("Turned", "640x360"), ("Upright", "720x1280")):
        folder = Path("media", name)
        folder.mkdir(parents=True)
        source = folder / (name + ".mp4")
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
            f"testsrc2=size={size}:rate=24:duration=2", "-an",
            "-c:v", "libx264", "-threads", "2", "-preset", "veryfast", "-g", "24",
            "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
            # The pictures themselves have to say it too, because the film on its side is delivered
            # without new ones.
            "-x264-params", "colorprim=bt709:transfer=bt709:colormatrix=bt709",
            "plain.mp4" if name == "Turned" else str(source),
        ], check=True)
        if name == "Turned":
            subprocess.run([
                "ffmpeg", "-v", "error", "-display_rotation", "90", "-i", "plain.mp4",
                "-an", "-c", "copy", str(source),
            ], check=True)


def compare_phone():
    def pictures(path, local=False):
        # FFmpeg turns the source as its file says. What Player sends of it is still on its side, and
        # the example checks that it says 270° clockwise with that.
        turn = "transpose=cclock," if local else ""
        return subprocess.check_output([
            "ffmpeg", "-nostdin", "-v", "error", "-xerror", "-threads", "3",
            # Compare sample planes directly. Converting to gray through
            # an assumed color matrix confounds range with orientation.
            "-i", str(path), "-an", "-map", "0:v:0", "-vf", turn + "scale=90:160:flags=area,format=yuv420p",
            "-fps_mode", "passthrough", "-threads", "1", "-f", "rawvideo", "pipe:1",
        ], timeout=30)

    for name in ("Turned", "Upright"):
        delivered = name.lower() + (".h264" if name == "Turned" else ".hevc")
        shape = json.loads(subprocess.check_output([
            "ffprobe", "-v", "error", "-show_streams", "-of", "json", delivered,
        ], timeout=15))["streams"][0]
        width, height = shape["width"], shape["height"]
        local = name == "Turned"
        # In HEVC the upright one keeps all of its rows.
        expected_shape = (width, height) == ((640, 360) if local else (720, 1280))
        require(expected_shape, f"Unexpected phone picture size {width} by {height}")
        expected = pictures(Path("media", name, name + ".mp4"))
        actual = pictures(delivered, local)
        require(all(shape.get(field) == "bt709" for field in
                    ("color_space", "color_transfer", "color_primaries")), "Unexpected color tags")
        expected_size = 90 * 160
        size = expected_size * 3 // 2
        require(len(actual) == len(expected) == 48 * size, "Missing phone pictures")
        # Check each plane on every picture. Allow two levels out of
        # 255 for the second encode and rounding of scaled coordinates.
        worst = []
        for start, length in ((0, expected_size), (expected_size, expected_size // 4),
                              (expected_size * 5 // 4, expected_size // 4)):
            worst.append(max(sum(abs(x - y) for x, y in zip(expected[i:i + length], actual[i:i + length]))
                             / length for i in range(start, len(actual), size)))
        print(f"{name} {width}x{height}, 48 frames, largest plane errors",
              " ".join(f"{error:.2f}" for error in worst), flush=True)
        require(max(worst) <= (0 if local else 2), "Delivery does not match the upright reference")


def changing_movie():
    """The first four seconds fit. The second AVC sequence needs conversion."""
    folder = Path("media/Fog")
    folder.mkdir(parents=True)
    for name, size, seconds in (("wide", "320x180", 4), ("tall", "720x1280", 6)):
        subprocess.run([
            "ffmpeg", "-v", "error", "-nostdin", "-f", "lavfi", "-i",
            f"testsrc2=size={size}:rate=24:duration={seconds}", "-an", "-c:v", "libx264",
            "-threads", "2", "-preset", "veryfast", "-g", "48", "-bf", "0",
            "-sc_threshold", "0", "-x264-params", "repeat-headers=1", name + ".mp4",
        ], check=True)
    Path("list").write_text("file wide.mp4\nfile tall.mp4\n")
    subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-f", "concat", "-i", "list",
                    "-c:v", "copy", str(folder / "Fog.mkv")], check=True)
    # Reuse the opening for the library's second, ordinary movie.
    Path("media/Coast").mkdir()
    Path("wide.mp4").rename("media/Coast/Coast.mp4")


def versions():
    """Two copies of one cut. The labels in the text track identify each copy."""
    folder = Path("media/Channel")
    folder.mkdir()
    for edition, size in (("Large", "640x360"), ("Small", "320x180")):
        cue = Path("cue.srt")
        cue.write_text(f"1\n00:00:03,000 --> 00:00:07,000\n{edition} boat.\n")
        subprocess.run([
            "ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i",
            f"testsrc2=size={size}:rate=24:duration=10", "-i", str(cue),
            "-map", "0:v", "-map", "1:s", "-c:s", "mov_text", "-metadata:s:s:0", "language=eng",
            "-c:v", "libx264", "-threads", "2", "-preset", "veryfast", "-bf", "0",
            "-g", "24", "-sc_threshold", "0", str(folder / f"Channel - {edition}.mp4"),
        ], check=True)


def watch_smaller(viewer):
    """The virtual phone stops in the smaller version before Player signs in."""
    name = Path("/work/media/Channel/Channel - Small.mp4")
    film = viewer.items[name]
    small, = (s["Id"] for s in film["MediaSources"] if Path(s["Path"]) == name)
    require(small != film["Id"], "Expected the larger movie as the main listing")
    playing = {
        "ItemId": film["Id"], "MediaSourceId": small, "PlaySessionId": secrets.token_hex(16),
        "PlayMethod": "DirectPlay", "PositionTicks": 0, "CanSeek": True,
    }
    viewer.request("/Sessions/Playing", playing)
    playing["PositionTicks"] = 45_000_000
    viewer.request("/Sessions/Playing/Stopped", playing)
    for item, ticks in ((small, 45_000_000), (film["Id"], 0)):
        data = viewer.request(f"/UserItems/{item}/UserData?userId={viewer.user}")
        require(data["PlaybackPositionTicks"] == ticks, "Expected separate positions on this server")


def run(server, library):
    mode = os.environ["LUMO_PLAYER_CHECK"]
    if mode not in ("mp4", "vp9", "portrait", "change", "interruption", "short"):
        direct = clip("Fog", "libx264", ".mkv", 36 if mode == "seek" else 10)
        if mode == "seek":
            remove_index(direct)
        if mode == "service":
            add_chapters(direct, ("Harbor", "Mist", "Landfall"), 3)
        direct.with_suffix(".en.srt").write_text("1\n00:00:01,000 --> 00:00:03,000\nFollow the coast.\n")
    convert = mode == "conversion"
    if mode in ("interruption", "short"):
        # MPEG-4 Part 2 requires Jellyfin to produce a new video stream.
        clip("Fog", "mpeg4", ".mkv", 20)
        clip("Rain", "libx264", ".mkv", 2)
        if mode == "short":
            # Keep the five-second substitute outside the library at scan time.
            clip("Opening", "mpeg4", ".mkv", 5).rename("short.mkv")
            Path("media/Opening").rmdir()
    elif mode == "versions":
        versions()
    elif mode == "change":
        changing_movie()
    elif mode == "portrait":
        phone_movies()
    elif mode == "vp9":
        vp9_movies()
    elif convert:
        folder = Path("media/Dense")
        folder.mkdir()
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
            "testsrc2=size=1920x1080:rate=24:duration=2",
            "-an", "-c:v", "libx264", "-threads", "3", "-preset", "veryfast",
            "-refs", "13", "-bf", "0", "-g", "24", "-sc_threshold", "0",
            str(folder / "Dense.mkv"),
        ], check=True)
        check_references(folder / "Dense.mkv")
        folder = Path("media/Wide")
        folder.mkdir()
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i",
            "testsrc2=size=3840x2160:rate=24:duration=2",
            "-an", "-c:v", "libx264", "-threads", "3", "-preset", "ultrafast", "-g", "24",
            str(folder / "Wide.mkv"),
        ], check=True)
    elif mode == "uhd":
        original = uhd_sample()
    else:
        # A second movie outside the Hub search also checks result filtering.
        original = clip("Rain", "libx265", ".mp4")
        if mode == "library":
            import player_library
            player_library.make(direct)
        if mode in ("music", "pictures"):
            import player_music
            player_music.make()
        if mode == "books":
            import player_books
            player_books.make()
        if mode in ("server", "mp4"):
            # A second, unused media region requires the old preparation
            # path, while retaining exactly the same pictures and clock.
            remux = original
            if mode == "mp4":
                remux = Path("media/Clouds/Clouds.mp4")
                remux.parent.mkdir()
                remux.write_bytes(original.read_bytes())
            with remux.open("ab") as f:
                f.write(b"\0\0\0\x09mdat\0")
    with server():
        viewer = library()
        if mode == "discovery":
            import player_service
            return player_service.discovery(viewer)
        config = viewer.request("/System/Configuration")
        config["MinResumeDurationSeconds"] = 1
        viewer.request("/System/Configuration", config)
        viewer.guest_password = secrets.token_hex(20)
        viewer.request("/Users/New", {"Name": "Guest", "Password": viewer.guest_password})
        if mode == "library":
            player_library.add(viewer)
        if mode in ("music", "pictures"):
            player_music.add(viewer)
        if mode == "books":
            player_books.add(viewer)
        if mode in ("pictures", "hub", "captions"):
            import player_pictures
            (player_pictures.add if mode == "pictures" else player_pictures.add_poster)(viewer)
        # From here on an ordinary viewer.
        viewer.open_phone()
        if mode == "versions":
            watch_smaller(viewer)
        if os.environ["LUMO_PLAYER_CHECK"] == "access":
            import player_access
            return player_access.run(viewer)
        if mode in ("hub", "captions"):
            import player_service
            return player_service.hub(viewer, captions=mode == "captions")
        if mode in ("service", "seek", "change", "interruption", "short"):
            import player_service
            return player_service.run(viewer, mode)
        command = ["prlimit", "--as=67108864", "--", "/player"] if mode == "uhd" else ["/player"]
        with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as process:
            try:
                require(select.select([process.stdout], [], [], 15)[0], "Missing test code")
                code = process.stdout.readline(10).strip()
                require(len(code) == 6 and code.isascii() and code.isdigit(), "No test code")
                approved = viewer.request(f"/QuickConnect/Authorize?code={code}", {})
                require(approved is True, "Could not authorize the synthetic viewer")
                process.communicate("ok\n", timeout=60)
                require(process.returncode == 0, "Player did not finish")
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
        if mode == "versions":
            print("Player resumed the smaller file from search and read its own subtitles.")
            return
        if mode == "library":
            player_library.compare()
            print("Player found home and music videos behind photos, a show, a film in two files, a collection and a playlist, read four kinds of subtitles and had three others drawn.")
            return
        if mode == "music":
            return player_music.compare()
        if mode == "books":
            return player_books.compare()
        if mode == "pictures":
            return player_pictures.report()
        if mode == "portrait":
            return compare_phone()
        if mode == "vp9":
            return compare_vp9()
        if mode == "uhd":
            return compare_uhd(original)
        if convert:
            for name, count, size in [("converted.h264", 48, "1920,1080"), ("next.h264", 240, "320,180"),
                                      ("large.hevc", 48, "3840,2160"), ("full.h264", 48, "1920,1080")]:
                shape = subprocess.check_output([
                    "ffprobe", "-v", "error", "-show_entries", "stream=width,height", "-of", "csv=p=0", name,
                ], text=True).strip()
                require(shape == size, f"{name} has {shape} and not {size}")
                frames = subprocess.check_output([
                    "ffmpeg", "-v", "error", "-threads", "3", "-i", name,
                    "-an", "-map", "0:v:0", "-fps_mode", "passthrough", "-threads", "1",
                    "-f", "framehash", "pipe:1",
                ])
                require(len([s for s in frames.splitlines() if s and not s.startswith(b"#")]) == count,
                        "Missing frames after conversion")
            print("Decoded 48 converted frames, then 240 from the next direct file. H.264 in 4K came as "
                  "48 frames of HEVC in 4K, and in 1080p after the server was called too slow.")
            return
        source = packets(original)
        if mode == "mp4":
            for ms, key in [(4500, 4), (8300, 8), (0, 0)]:
                rows = [line.split() for line in Path(f"seek-{ms}").read_text().splitlines()]
                first = next(i for i, (_, pts) in enumerate(source) if pts == key)
                expected = source[first:]
                require(len(rows) == len(expected), "Missing direct MP4 packet")
                for (got, code), (wanted, pts) in zip(rows, expected):
                    require(wanted == f"SHA256:{code}" and abs(int(got) / 1e9 - pts) <= .000000501,
                            "Direct packet or timestamp changed")
                print(f"Direct MP4 from {key} s, {len(rows)} HEVC packets matched.")
            print("Pause and resume position of 4.5 s saved.")
        else:
            require(direct.read_bytes()[-64:] == Path("tail").read_bytes(), "Direct seek mismatch")
        stream = packets("remux.mkv")
        require(stream and len(stream) <= len(source), "Missing remuxed stream")
        tail = source[-len(stream):]
        require(all(a == b and abs(pts - time) < .001
                    for (a, pts), (b, time) in zip(stream, tail)), "Packet or timestamp changed")
        require(stream[0][1] == 4, "Expected the keyframe before the requested position")
        if mode == "server":
            print("Player signed in, browsed, read subtitles, sought and saved 4.5 s, then signed out.")
        print(f"MP4 in Matroska from 4 s, {len(stream)} HEVC packets matched within 1 ms.")
