# SPDX-License-Identifier: GPL-2.0-or-later
"""Jellyfin delivery check. Only run inside tools/jellyfin.sh's disposable namespace."""

from contextlib import contextmanager, suppress
import hashlib
import http.client
import json
import os
from pathlib import Path
import secrets
import select
import socket
import socketserver
import subprocess
import sys
import threading
import time
from urllib.parse import parse_qs, urljoin, urlsplit

import delivery
from check_helpers import require

# The seek scenario's 62 Mbps Blue Hour lasts SEEK_SECONDS. Play On
# SeekFar jumps to SEEK_FAR, well beyond the guest's 8-second
# compressed queue. lab/check_uhd_seek.py imports both values.
SEEK_SECONDS = 64
SEEK_FAR = 40.5  # Seconds, between two IDRs


@contextmanager
def server(*, sender=False):
    web = ["--webdir", "/jellyfin/jellyfin-web"] if sender else ["--nowebclient"]
    published = []
    if os.getenv("LUMO_DISCOVERY_ALIAS") == "1" and os.getenv("LUMO_PLAYER_CHECK") == "discovery":
        published = ["--published-server-url", "http://container.invalid:8096"]
    if os.getenv("LUMO_DISCOVERY_WEB") == "1" and os.getenv("LUMO_PLAYER_CHECK") == "discovery":
        published = ["--published-server-url", "http://192.168.73.3:8096/web/index.html"]
    with open("startup.log", "wb") as log, subprocess.Popen([
        "/jellyfin/jellyfin", "--datadir", "/work/data", "--configdir", "/work/config",
        "--cachedir", "/work/cache", "--logdir", "/work/log", "--ffmpeg", "/ffmpeg/ffmpeg",
        *web, *published, "--nonetchange",
    ], stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT) as process:
        try:
            # The setup listener answers before the normal media server starts.
            end = time.monotonic() + 60
            while b"Main: Startup complete" not in Path("startup.log").read_bytes():
                require(process.poll() is None and time.monotonic() < end, "Test server failed to start")
                time.sleep(0.1)
            yield
        finally:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()


class Library:
    def __init__(self, *, tv=False):
        self.auth = 'MediaBrowser Client="Lumo lab", Device="Test", DeviceId="lumo-lab", Version="0.1"'
        info = self.request("/System/Info/Public")
        require(info["StartupWizardCompleted"] is False, "A fresh test instance is required")
        if not tv:
            print(f"Disposable Jellyfin {info['Version']}", flush=True)
        self.request("/Startup/Configuration", {
            "UICulture": "en-US", "MetadataCountryCode": "US",
            "PreferredMetadataLanguage": "en", "ServerName": "Lumo lab",
        })
        password = secrets.token_hex(20)
        self.request("/Startup/User")
        self.request("/Startup/User", {"Name": "Viewer", "Password": password})
        self.request("/Startup/RemoteAccess", {"EnableRemoteAccess": False, "EnableAutomaticPortMapping": False})
        self.request("/Startup/Complete", {})
        login = self.request("/Users/AuthenticateByName", {"Username": "Viewer", "Pw": password})
        self.auth += f', Token="{login["AccessToken"]}"'
        self.user = login["User"]["Id"]
        self.request("/Library/VirtualFolders?name=Generated&collectionType=movies&paths=%2Fwork%2Fmedia"
                     "&refreshLibrary=false", {"LibraryOptions": {
                         "EnableInternetProviders": False, "EnableRealtimeMonitor": False,
                         "EnableChapterImageExtraction": False, "EnableTrickplayImageExtraction": False,
                         "EnableLUFSScan": False, "PathInfos": [{"Path": "/work/media"}],
                         # No online metadata or poster rendering in the minimal namespace.
                         "TypeOptions": [{"Type": "Movie", "ImageFetchers": [], "MetadataFetchers": []}],
                     }})
        self.request("/Library/Refresh", {})
        end = time.monotonic() + 45
        expected = {p for p in Path("/work/media").rglob("*") if p.suffix in {".avi", ".mp4", ".mkv", ".webm"}}
        films = {"vp9": 4, "conversion": 3}.get(os.getenv("LUMO_PLAYER_CHECK"), 3 if tv else 2)
        while time.monotonic() < end:
            results = self.request(f"/Items?userId={self.user}&recursive=true&includeItemTypes=Movie"
                                   "&fields=MediaSources,MediaStreams")["Items"]
            self.items = {
                Path(source["Path"]): item for item in results
                for source in item.get("MediaSources", []) if source.get("Bitrate")
            }
            if self.items.keys() == expected and len(results) == films:
                return
            time.sleep(0.2)
        raise RuntimeError("Jellyfin did not recognize the generated video track"
                           if results else "Generated movie missing from the test library")

    def request(self, path, body=None, *, binary=False):
        parts = urlsplit(path)
        require(path.startswith("/") and not parts.scheme and not parts.netloc, "Only local paths are allowed")
        conn = http.client.HTTPConnection("127.0.0.1", 8096, timeout=90)
        try:
            conn.request("GET" if body is None else "POST", path, None if body is None else json.dumps(body),
                         {"Content-Type": "application/json", "Authorization": self.auth})
            response = conn.getresponse()
            require(200 <= response.status < 300, f"Jellyfin returned HTTP {response.status}")
            data = response.read()
            if binary or not data:
                return data
            return json.loads(data)
        finally:
            conn.close()

    def negotiate(self, item, hdr, mbps, container, *, audio="aac", captions=None):
        # Hypothetical players. These are never sent as Lumo device capabilities.
        limit = mbps * 1_000_000
        profile = {
            "Name": "Delivery experiment", "MaxStaticBitrate": limit, "MaxStreamingBitrate": limit,
            "SubtitleProfiles": [{"Format": "srt", "Method": "External"}],
            "DirectPlayProfiles": [{"Type": "Video", "Container": container,
                                    "VideoCodec": "hevc,h264", "AudioCodec": audio}],
            # The AAC track ends 21 ms after the last video frame. Request
            # three-second segments so the final one contains both tracks.
            "TranscodingProfiles": [{"Type": "Video", "Context": "Streaming", "Container": "ts",
                                     "Protocol": "hls", "AudioCodec": audio, "VideoCodec": "h264,hevc",
                                     "MaxAudioChannels": "2", "SegmentLength": 3, "MinSegments": 1}],
            "CodecProfiles": [{"Type": "Video", "Codec": "hevc", "Conditions": [{
                "Condition": "EqualsAny", "Property": "VideoRangeType",
                "Value": "SDR|HDR10" if hdr else "SDR", "IsRequired": True,
            }]}],
        }
        request = {
            "DeviceProfile": profile, "UserId": self.user, "MaxStreamingBitrate": limit,
            "EnableDirectPlay": True, "EnableDirectStream": True, "EnableTranscoding": True,
            "AllowVideoStreamCopy": True, "AllowAudioStreamCopy": True,
        }
        if captions is not None:
            request["MediaSourceId"], request["SubtitleStreamIndex"] = captions
        return self.request(f"/Items/{item}/PlaybackInfo?userId={self.user}", request)["MediaSources"]

    def with_captions(self, item, source, limit):
        track = next(s for s in source["MediaStreams"] if s["Type"] == "Subtitle" and s["IsExternal"])
        sid, index = source["Id"], track["Index"]
        selected = self.negotiate(item, True, limit, "mkv", captions=(sid, index))
        version = next(s for s in selected if s["Id"] == sid)
        require(version["SupportsDirectPlay"] and any(
            s["Type"] == "Subtitle" and s["Index"] == index and s["DeliveryMethod"] == "External"
            for s in version["MediaStreams"]), "Selecting external captions changed the playback method")
        data = self.request(f"/Videos/{item}/{sid}/Subtitles/{index}/Stream.srt", binary=True)
        expected = Path(source["Path"]).with_suffix(".en.srt").read_text()
        require(data.decode("utf-8-sig").splitlines() == expected.splitlines(), "Caption cues changed")
        print("English subtitles delivered separately from the selected HDR10 edition", flush=True)
        return version

    def check_direct(self, movie, limit, *, hdr=True):
        item = self.items[movie]["Id"]
        options = self.negotiate(item, hdr, limit, "mkv" if hdr else "mp4")
        source = delivery.direct_play(options, limit, hdr=hdr)
        require(source is not None, "Expected a compatible Direct Play version")
        require(Path(source["Path"]) == movie, "Picked the wrong version of this movie")
        rate = source["Bitrate"] / 1e6
        if hdr:
            require(40 < rate < 100 if limit == 100 else 0 < rate < 40, "Unexpected source bitrate")
            source = self.with_captions(item, source, limit)
        original = self.request(f"/Videos/{item}/stream?static=true&mediaSourceId={source['Id']}", binary=True)
        with movie.open("rb") as file:
            require(hashlib.sha256(original).digest() == hashlib.file_digest(file, "sha256").digest(),
                    "Direct Play changed the original file")
        label = "4K HDR10" if hdr else "1080p SDR"
        print(f"Direct Play   {limit} Mbps limit   {rate:.2f} Mbps average   "
              f"original {label} file verified", flush=True)
        return item, delivery.measure(original, movie, limit)

    def hls(self, path, output):
        # This experiment requests one muxed MPEG-TS rendition of a short
        # movie. Follow its playlist and fetch every segment in order.
        for _ in range(2):
            lines = self.request(path, binary=True).decode().splitlines()
            require(lines and lines[0] == "#EXTM3U", "Expected a Jellyfin HLS playlist")
            files = [urljoin(path, line) for line in lines if line and not line.startswith("#")]
            require(files, "Empty HLS playlist")
            if any(line.startswith("#EXT-X-STREAM-INF:") for line in lines):
                path = files[0]
                continue
            require("#EXT-X-ENDLIST" in lines and sum(line.startswith("#EXTINF:") for line in lines) == len(files),
                    "Expected a complete VOD playlist")
            with output.open("wb") as stream:
                for segment in files:
                    data = self.request(segment, binary=True)
                    require(data.startswith(b"\x47") and len(data) % 188 == 0, "Expected MPEG-TS packets")
                    stream.write(data)
            return len(files)
        raise RuntimeError("No HLS media playlist")

    def phone(self, guest_password):
        """The simulated phone signs in as an ordinary viewer in this fresh server only."""
        self.titles = {item["Name"]: item["Id"] for item in self.items.values()}
        require(set(self.titles) == {"Blue Hour", "First Light", "Night Flight"}, "Unexpected library names")
        # Commands use the title ID. Watch progress for the edition which
        # the guest can actually play, even when the HD edition is primary.
        self.editions = {
            item["Name"]: source["Id"] for path, item in self.items.items()
            for source in item["MediaSources"] if Path(source["Path"]) == path and
            (path.suffix == ".avi" or path.name in {"Night Flight - 1080p.mp4", "Blue Hour - 2160p.mp4"})
        }
        require(self.titles.keys() == self.editions.keys(), "Missing playable edition")
        smaller = Path("/work/media/Night Flight/Night Flight - 720p.mp4")
        if smaller in self.items:
            self.editions["Night Flight 720p"] = next(
                s["Id"] for s in self.items[smaller]["MediaSources"] if Path(s["Path"]) == smaller)
        for edition in ("Original", "Stream"):
            path = Path(f"/work/media/Blue Hour/Blue Hour - {edition}.mp4")
            if path in self.items:
                self.editions["Blue Hour " + edition] = next(
                    s["Id"] for s in self.items[path]["MediaSources"] if Path(s["Path"]) == path)
        # The normal five-minute minimum excludes these eight-second test movies.
        config = self.request("/System/Configuration")
        config["MinResumeDurationSeconds"] = 1
        self.request("/System/Configuration", config)
        self.guest_password = guest_password
        self.request("/Users/New", {"Name": "Guest", "Password": self.guest_password})
        self.open_phone()

    def open_phone(self):
        self.auth = 'MediaBrowser Client="Lumo lab", Device="Phone", DeviceId="lumo-phone", Version="0.1"'
        viewer = self.request("/Users/AuthenticateByName", {"Username": "Guest", "Pw": self.guest_password})
        require(viewer["User"]["Policy"]["IsAdministrator"] is False, "Expected an ordinary viewer")
        self.auth += f', Token="{viewer["AccessToken"]}"'
        self.user = viewer["User"]["Id"]

    def target(self):
        sessions = self.request("/Sessions?deviceId=lumo-tv")
        matches = [s for s in sessions if s.get("UserId") == self.user and s.get("DeviceId") == "lumo-tv"
                   and s.get("SupportsRemoteControl") and "Video" in s.get("PlayableMediaTypes", [])]
        return matches[0] if len(matches) == 1 else None

    def remote(self, action):
        """Use Jellyfin's Play On API for the same disposable viewer."""
        if action == "close":
            self.request("/Sessions/Logout", {})
            self.auth = ""
            return True
        target = self.target()
        if action == "available" or not target:
            return bool(target)
        path = f"/Sessions/{target['Id']}/Playing"
        if action in self.titles:
            path += f"?playCommand=PlayNow&itemIds={self.titles[action]}"
        elif action in ("Pause", "Unpause", "Stop"):
            path += "/" + action
        elif action in ("Seek", "SeekFar", "SeekLong", "SeekEnd"):
            second = {"Seek": 4, "SeekFar": SEEK_FAR, "SeekLong": 9304, "SeekEnd": 10796}[action]
            path += f"/Seek?seekPositionTicks={round(second * 10_000_000)}"
        else:
            return False
        self.request(path, {})
        return True

    def progress(self):
        # Observe only the generated titles, as a second client for Guest.
        state = {}
        for name, edition in self.editions.items():
            data = self.request(f"/UserItems/{edition}/UserData?userId={self.user}")
            state[name] = [data["PlaybackPositionTicks"], data["Played"]]
        sessions = self.request("/Sessions?deviceId=lumo-tv")
        state["transcoding"] = any(s.get("PlayState", {}).get("PlayMethod") == "Transcode" for s in sessions)
        state["paused"] = any(s.get("PlayState", {}).get("IsPaused") for s in sessions)
        state["audio"] = next((s["PlayState"]["AudioStreamIndex"] for s in sessions
                               if "AudioStreamIndex" in s.get("PlayState", {})), None)
        state["captions"] = any(isinstance(i, int) and i >= 0
                                for i in (s.get("PlayState", {}).get("SubtitleStreamIndex") for s in sessions))
        return state


class Relay(socketserver.BaseRequestHandler):
    """One fixed connection to the throwaway server. No DNS or routing."""

    def handle(self):
        try:
            with socket.create_connection(("127.0.0.1", 8096), timeout=10) as local:
                self.request.settimeout(10)
                peers = {self.request: local, local: self.request}
                delivered = 0
                while ready := select.select(list(peers), [], [], 10)[0]:
                    for sock in ready:
                        data = sock.recv(65536)
                        if not data:
                            return
                        if sock is local and not self.server.delivery.wait(5):
                            return
                        if sock is local and (limit := getattr(self.server, "cut", None)):
                            # Only the generated film exceeds this size. Break one
                            # response without parsing or storing the viewer's data.
                            if delivered + len(data) >= limit:
                                self.server.cut = None
                                self.request.sendall(data[:limit - delivered])
                                print(f"Interrupted the first large response at {limit} bytes.", flush=True)
                                return
                            delivered += len(data)
                        peers[sock].sendall(data)
        except OSError:
            # Home and input changes can close an active download at any point.
            pass


def tv_library(mode):
    from film import avi
    from night_flight import generate, long_movie

    folder = Path("media/Blue Hour")
    folder.mkdir(parents=True)
    first = Path("media/First Light (2026).avi")
    first.write_bytes(avi())
    first.with_suffix(".en.srt").write_bytes(Path("/first-light.srt").read_bytes())
    blue = folder / f"{folder.name} - 360p.avi"
    blue.write_bytes(avi(evening=True))
    blue.with_suffix(".en.srt").write_bytes(Path("/blue-hour.srt").read_bytes())
    night = Path("media/Night Flight")
    longer = mode in ("--sender", "--stream")
    generate(night, reference=mode == "--hd", dual=not longer)
    if longer:
        long_movie(night, seconds=120 if mode == "--sender" else 3 * 3600)
    conversion = mode == "--transcode"
    if mode in ("--uhd-long", "--uhd-seek"):
        from blue_hour import sustained
        if mode == "--uhd-long":
            hd = sustained(folder, blue)
        else:
            hd = sustained(folder, blue, seconds=SEEK_SECONDS, rate=("Original", 62))
        height = 2160
        blue.unlink()
        blue.with_suffix(".en.srt").unlink()
    elif mode == "--uhd":
        from blue_hour import editions
        hd, smaller = editions(folder, blue)
        height = 2160
    else:
        # Convert the SDR artwork to PQ for a signaling test. This cannot
        # recover missing highlight detail or serve as calibrated HDR material.
        height = 2160 if conversion else 1080
        hd = folder / f"{folder.name} - {height}p.mp4"
        subprocess.run([
            "ffmpeg", "-nostdin", "-v", "error", "-i", blue, "-filter_threads", "3",
            "-vf", "format=gbrp,zscale=matrixin=gbr:transferin=iec61966-2-1:primariesin=709:"
            "rangein=full:primaries=2020:matrix=2020_ncl:transfer=smpte2084:range=limited:npl=100,"
            f"format=yuv420p10le,scale={height * 16 // 9}:{height}:flags=neighbor", "-pix_fmt", "yuv420p10le",
            "-c:v", "libx265", "-preset", "ultrafast", "-threads", "4",
            "-x265-params", "pools=4:log-level=error:" + delivery.HDR10, *delivery.HDR_TAGS,
            "-c:a", "aac", "-ac", "2", "-movflags", "+faststart", hd,
        ], check=True, timeout=60)
        if conversion:
            blue.unlink()
            blue.with_suffix(".en.srt").rename(hd.with_suffix(".en.srt"))
    with server(sender=mode == "--sender"), socketserver.ThreadingUnixStreamServer("/link/server", Relay) as bridge:
        phone = Library(tv=True)
        if mode == "--uhd":
            title = phone.items[hd.resolve()]
            require(len(title["MediaSources"]) == 3 and all(
                phone.items[m.resolve()]["Id"] == title["Id"] for m in (blue, smaller)),
                "Expected two HDR10 encodes and a compatible SDR copy")
        if conversion or mode in ("--uhd-long", "--uhd-seek"):
            require(len(phone.items[hd.resolve()]["MediaSources"]) == 1, "Expected only one 4K source")
        else:
            require(phone.items[blue.resolve()]["Id"] == phone.items[hd.resolve()]["Id"],
                    "Expected both editions of Blue Hour in one Jellyfin item")
        require(any(stream.get("Height") == height and stream.get("Width") == height * 16 // 9
                    and stream.get("VideoRangeType") == "HDR10" and stream.get("BitDepth") == 10
                    and stream.get("Codec") == "hevc"
                    for source in phone.items[hd.resolve()]["MediaSources"] if source["Path"] == str(hd.resolve())
                    for stream in source["MediaStreams"]), "Jellyfin did not recognize the HDR10 edition")
        generated = sys.stdin.readline(42).strip()
        require(len(generated) == 40 and all(c in "0123456789abcdef" for c in generated),
                "A fresh virtual phone account is required")
        phone.phone(generated)
        del generated
        bridge.delivery = threading.Event()
        bridge.delivery.set()
        bridge.daemon_threads = True
        thread = threading.Thread(target=bridge.serve_forever, daemon=True)
        thread.start()
        try:
            print("ready", flush=True)
            for line in sys.stdin:
                code = line.strip()
                if code in {"hold", "resume"}:
                    if code == "hold":
                        bridge.delivery.clear()
                    else:
                        bridge.delivery.set()
                    print("ok", flush=True)
                    continue
                if not phone.auth:
                    phone.open_phone()
                if code.startswith("remote "):
                    allowed = mode != "--sender" or code == "remote available"
                    print("ok" if allowed and phone.remote(code[7:]) else "unavailable", flush=True)
                    continue
                if code == "progress":
                    print(json.dumps(phone.progress()), flush=True)
                    continue
                approved = False
                if len(code) == 6 and code.isascii() and code.isdigit():
                    # Jellyfin can decline expired or mistyped codes.
                    with suppress(RuntimeError):
                        approved = phone.request(f"/QuickConnect/Authorize?code={code}", {}) is True
                print("approved" if approved else "declined", flush=True)
        finally:
            bridge.delivery.set()
            bridge.shutdown()
            thread.join()


def main():
    interfaces = [(1, "lo")]
    if sys.argv[1:] == ["--player"]:
        if os.getenv("LUMO_PLAYER_CHECK") == "discovery":
            interfaces.append((2, "playerlab"))
    require(socket.if_nameindex() == interfaces and Path.cwd() == Path("/work"),
            "Use make check-jellyfin in a private network namespace")
    if sys.argv[1:] == ["--player"]:
        import player_client
        litefin = os.getenv("LUMO_PLAYER_LITEFIN") == "1"
        if litefin or os.getenv("LUMO_PLAYER_CHECK") == "interruption":
            with socketserver.ThreadingTCPServer(("127.0.0.1", 8920 if litefin else 8097), Relay) as bridge:
                bridge.delivery = threading.Event()
                bridge.delivery.set()
                if litefin:
                    # Only Player in this namespace trusts this temporary certificate.
                    import ssl
                    subprocess.run(["openssl", "req", "-config", "/dev/null", "-new",
                                    "-x509", "-newkey", "ec",
                                    "-pkeyopt", "ec_paramgen_curve:P-256", "-noenc", "-days", "1",
                                    "-subj", "/CN=localhost", "-addext", "subjectAltName=IP:127.0.0.1",
                                    "-addext", "basicConstraints=critical,CA:FALSE",
                                    "-keyout", "lab.key", "-out", "lab.pem"], check=True, timeout=10)
                    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
                    context.load_cert_chain("lab.pem", "lab.key")
                    bridge.socket = context.wrap_socket(bridge.socket, server_side=True)
                else:
                    bridge.cut = 150_000
                thread = threading.Thread(target=bridge.serve_forever)
                thread.start()
                try:
                    player_client.run(server, Library)
                    if not litefin:
                        require(bridge.cut is None, "Test did not interrupt a stream")
                finally:
                    bridge.shutdown()
                    thread.join()
            return
        player_client.run(server, Library)
        return
    if sys.argv[1:] in (["--tv"], ["--hd"], ["--stream"], ["--transcode"], ["--sender"], ["--uhd"], ["--uhd-long"], ["--uhd-seek"]):
        tv_library(sys.argv[1])
        return
    movie = delivery.media("Original", 59, 89, 68)
    alternate = delivery.media("Stream", 24, 32, 26)
    for version in (movie, alternate):
        version.with_suffix(".en.srt").write_text("1\n00:00:00,000 --> 00:00:08,000\n[Steady tone]\n")
    hd = delivery.hd_movie()
    with server():
        client = Library()
        client.check_direct(hd, 100, hdr=False)
        item, pixels = client.check_direct(movie, 100)
        require(client.items[alternate]["Id"] == item, "Jellyfin did not group the two HDR versions")
        options = client.negotiate(item, True, 100, "mkv", audio="ac3")
        require(delivery.direct_play(options, 100, hdr=True, audio="ac3") is None,
                "Direct Play selected an AAC edition for an AC-3-only client")
        for hdr, limit, container, audio, reason in [
            (True, 100, "mp4", "aac", "ContainerNotSupported"),
            # Request the same container change with a different sound
            # format. Verify what the server sends on the wire below.
            (True, 100, "mp4", "ac3", "AudioCodecNotSupported"),
            (False, 100, "mkv", "aac", "VideoRangeTypeNotSupported"),
            (True, 40, "mkv", "aac", "ContainerBitrateExceedsLimit"),
        ]:
            options = client.negotiate(item, hdr, limit, container, audio=audio)
            source = next(s for s in options if Path(s["Path"]) == movie)
            require(not source["SupportsDirectPlay"], "Unexpected direct playback")
            url = source["TranscodingUrl"]
            reasons = parse_qs(urlsplit(url).query)["TranscodeReasons"][0].split(",")
            require(reason in reasons, f"Expected {reason}")
            path = Path("stream.ts")
            count = client.hls(url, path)
            copy = reason in ("ContainerNotSupported", "AudioCodecNotSupported")
            result = delivery.check_hls(path, pixels if copy else None, audio)
            print(f"{reason}   {limit} Mbps   {result}   {count} segments", flush=True)
        client.check_direct(alternate, 40)


if __name__ == "__main__":
    main()
