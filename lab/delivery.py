# SPDX-License-Identifier: GPL-2.0-or-later
"""Generate and measure the optional host delivery experiment."""

import json
from pathlib import Path
import subprocess

from check_helpers import require

HDR10 = ("hdr10=1:colorprim=9:transfer=16:colormatrix=9:"
         "master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)"
         "L(10000000,50):max-cll=1000,400")
HDR_TAGS = ["-color_primaries", "bt2020", "-color_trc", "smpte2084", "-colorspace", "bt2020nc"]


def direct_play(sources, limit, *, hdr, audio="aac"):
    """Choose one of the host experiment's editions, or leave fallback explicit."""
    container, codec, signal = ("mkv", "hevc", "HDR10") if hdr else ("mp4", "h264", "SDR")
    eligible = []
    for source in sources:
        rate = source.get("Bitrate")
        if (source.get("SupportsDirectPlay") is not True or source.get("Container") != container
                or type(rate) is not int or not 0 < rate <= limit * 1_000_000):
            continue
        # The test clips have one video and one audio track, with optional
        # sidecar captions. Confirm both tracks even if the server offers
        # Direct Play with a different audio codec than the one requested.
        streams = source.get("MediaStreams", [])
        pictures = [s for s in streams if s["Type"] == "Video"]
        sound = [s for s in streams if s["Type"] == "Audio"]
        if len(pictures) != 1 or len(sound) != 1:
            continue
        video = pictures[0]
        if (video.get("Codec") == codec and video.get("VideoRangeType") == signal
                and sound[0].get("Codec") == audio and sound[0].get("Channels") == 2):
            eligible.append(source)
    return max(eligible, key=lambda s: s["Bitrate"], default=None)


def media(name, rate, peak, buffer):
    """Synthetic metadata and bitrate test. These colors are not a calibrated HDR reference."""
    folder = Path("/work/media/Lumo Beacon (2026)")
    folder.mkdir(parents=True, exist_ok=True)
    movie = folder / f"{folder.name} - {name}.mkv"
    params = ("pools=8:frame-threads=3:log-level=error:keyint=24:min-keyint=24:scenecut=0:"
              "open-gop=0:repeat-headers=1:" + HDR10)
    ffmpeg = ["ffmpeg", "-nostdin", "-v", "error"]
    tags = HDR_TAGS
    subprocess.run([
        *ffmpeg, "-filter_threads", "5", "-f", "lavfi", "-i", "testsrc2=s=3840x2160:r=24:d=8",
        "-f", "lavfi", "-i", "sine=frequency=494:sample_rate=48000:duration=8",
        "-vf", "noise=alls=6:allf=t:all_seed=487,format=yuv420p10le", "-c:v", "libx265",
        "-preset", "ultrafast", "-b:v", f"{rate}M", "-maxrate", f"{peak}M", "-bufsize", f"{buffer}M",
        "-x265-params", params, *tags, "-c:a", "aac", "-b:a", "160k", "-ac", "2", "pattern.mkv",
    ], check=True, timeout=180)
    # Keep the container's color tags explicit as well as the frame metadata.
    subprocess.run([*ffmpeg, "-i", "pattern.mkv", "-c", "copy", *tags, movie], check=True, timeout=30)
    Path("pattern.mkv").unlink()
    analyze(movie, True)
    check_audio(movie, "aac")
    return movie


def hd_movie():
    """A separate ordinary H.264/AAC title for the 1080p SDR baseline."""
    movie = Path("/work/media/Lumo Meadow (2026).mp4")
    subprocess.run([
        "ffmpeg", "-nostdin", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=24:d=8",
        "-f", "lavfi", "-i", "sine=frequency=330:sample_rate=48000:duration=8",
        "-c:v", "libx264", "-preset", "ultrafast", "-threads", "4", "-pix_fmt", "yuv420p",
        "-x264-params", "colorprim=bt709:transfer=bt709:colormatrix=bt709",
        "-c:a", "aac", "-ac", "2", "-movflags", "+faststart", movie,
    ], check=True, timeout=60)
    analyze(movie, False, size=(1920, 1080))
    return movie


def decode(data):
    """Decode the full video and audio. Hash the pixels independently of the audio."""
    result = subprocess.run([
        "ffmpeg", "-nostdin", "-v", "error", "-xerror", "-threads", "4", "-i", "pipe:0",
        "-progress", "pipe:2", "-nostats", "-map", "0:v:0", "-fps_mode", "passthrough",
        "-f", "hash", "-hash", "sha256", "pipe:1", "-map", "0:a:0", "-f", "null", "-",
    ], input=data, capture_output=True, check=True, timeout=90)
    info = dict(line.split("=", 1) for line in result.stderr.decode().splitlines() if "=" in line)
    require(info.get("progress") == "end" and int(info["frame"]) == 192
            and abs(int(info["out_time_us"]) - 8_000_000) <= 100_000
            and result.stdout.startswith(b"SHA256="), "Incomplete eight-second media delivery")
    return result.stdout


def payload(packets, rate):
    """Peak one-second payload in Mbps and ideal initial wait in seconds.

    Each pair is a presentation timestamp in microseconds and a byte count.
    Assume in-order presentation, a constant useful rate in bits per
    microsecond (Mbps) and unlimited storage. Ignore transport, decoding
    and seeking. Every packet must be available at its presentation time.
    """
    if not packets or rate <= 0 or any(n <= 0 for _, n in packets):
        raise ValueError("Expected media packets and a positive rate")
    packets = sorted(packets)
    window = peak = left = total = wait = 0
    first = packets[0][0]
    for stamp, size in packets:
        window += size
        total += size
        while packets[left][0] <= stamp - 1_000_000:
            window -= packets[left][1]
            left += 1
        peak = max(peak, window)
        wait = max(wait, total * 8 / rate - (stamp - first))
    return peak * 8 / 1e6, wait / 1e6


def measure(original, path, limit):
    """Decode all returned video and audio, then model the verified file's payload."""
    pixels = decode(original)
    report = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_entries", "packet=pts_time,size", "-of", "json", path,
    ], timeout=30))
    packets = [(round(float(p["pts_time"]) * 1e6), int(p["size"])) for p in report["packets"]]
    peak, wait = payload(packets, limit)
    require(wait < 1, "Selected edition exceeded one second of ideal startup buffering")
    print(f"Host decode   192 frames   audio + video   {peak:.2f} Mbps peak (1 s)   "
          f"ideal startup wait at {limit} Mbps   {wait:.3f} s", flush=True)
    if limit == 100 and peak > 40:
        _, slow = payload(packets, 40)
        require(slow > 1, "Expected a buffer deficit for the large edition at 40 Mbps")
        print(f"Same original at 40 Mbps of payload   ideal startup wait   {slow:.3f} s", flush=True)
    return pixels


def analyze(path, hdr, *, size=(3840, 2160)):
    """Check decoded frame attributes as well as the stream header."""
    result = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", "v:0", "-read_intervals", "%+#8",
        "-show_entries", "stream=width,height,codec_name,pix_fmt,color_transfer,color_primaries:"
        "frame=color_transfer,color_primaries:frame_side_data=side_data_type", "-of", "json", path,
    ], timeout=30))
    stream = result["streams"][0]
    frame = result["frames"][0]
    tags = {s["side_data_type"] for s in frame.get("side_data_list", [])}
    video = stream["codec_name"], stream["pix_fmt"]
    colors = {(d.get("color_transfer"), d.get("color_primaries")) for d in (stream, frame)}
    require((stream["width"], stream["height"]) == size, f"Expected resolution {size}")
    if hdr:
        require(video == ("hevc", "yuv420p10le") and colors == {("smpte2084", "bt2020")}
                and {"Mastering display metadata", "Content light level metadata"} <= tags,
                "Expected original HDR10 signaling")
    else:
        require(video == ("h264", "yuv420p") and colors == {("bt709", "bt709")}
                and not {"Mastering display metadata", "Content light level metadata"} & tags,
                "Expected SDR fallback for the pinned server and profile")
    return f"{size[0]} x {size[1]}   {video[0]}   {video[1]}   {stream['color_transfer']}"


def check_audio(path, audio):
    streams = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", "a:0", "-show_entries", "stream=codec_name,channels",
        "-of", "json", path,
    ], timeout=30))["streams"]
    require(len(streams) == 1 and streams[0]["codec_name"] == audio and streams[0]["channels"] == 2,
            f"Expected {audio} stereo")


def check_hls(path, pixels, audio):
    """Verify the returned streams, including audio conversion during a remux."""
    result = analyze(path, pixels is not None)
    check_audio(path, audio)
    delivered = decode(path.read_bytes())
    if pixels is not None:
        require(pixels == delivered, "HLS changed the original HDR pictures")
    return f"{result}   {audio}   192 frames"
