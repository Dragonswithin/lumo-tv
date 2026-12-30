# SPDX-License-Identifier: GPL-2.0-or-later
"""One disposable Jellyfin viewer, the Player executable and a local display-clock peer."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import select
import socket
import struct
import subprocess
import time

from check_helpers import require

CONTROL = "/work/run/socket"
DOOR = "/work/pictures"
LOGIN = Path("/work/settings/session.json")
HEADER = struct.Struct("<IIqI")


def send(stream, **fields):
    stream.sendall(json.dumps(fields).encode() + b"\n")


def connect():
    stream = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    stream.settimeout(10)
    stream.connect(CONTROL)
    return stream


class Rows(dict):
    """The rows of a page by their names, and to which other page the answer leads."""
    leads = None


def response(stream, *, fails=False):
    page = Rows()
    with stream.makefile("rb") as data:
        for _ in range(106):
            line = json.loads(data.readline(4096))
            if "failed" in line or "done" in line:
                require(("failed" in line) == fails, "Unexpected outcome for Player page")
                return page
            if "row" in line:
                page[line["row"]] = line
            page.leads = line.get("go", page.leads)
    raise RuntimeError("Player page has no end")


def page(name="home", row=None, value=None, *, ticket=7, fails=False):
    with connect() as stream:
        send(stream, order="choose" if row else "page", page=f"player/{ticket}/{name}", row=row, value=value)
        return response(stream, fails=fails)


def jellyfin(ticket=7):
    """Take the same source link as OK, including on a new TV."""
    sources = page(ticket=ticket)
    require("source-jellyfin" in sources and "search" not in sources, "Missing source selection")
    return page(sources["source-jellyfin"]["opens"], ticket=ticket)


@contextmanager
def player():
    with subprocess.Popen(["/player", "settings=/work/settings", "run=/work/run", f"door={DOOR}"],
                          stderr=subprocess.PIPE, stdin=subprocess.DEVNULL) as process:
        try:
            require(select.select([process.stderr], [], [], 5)[0], "Player did not start")
            require(process.stderr.readline(256).strip() == b"Lumo Player ready", "Player failed to start")
            yield
        finally:
            stop(process)
        require(process.returncode == 0 and not Path(CONTROL).exists(), "Player failed to leave")


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def check_finished(viewer):
    # The test display clock cannot show the pictures. Decode what was sent
    # and compare the whole final GOP, including pictures before the jump.
    fog = Path("/work/media/Fog/Fog.mkv")

    def decoded(path):
        rows = subprocess.check_output([
            "ffmpeg", "-v", "error", "-nostdin", "-xerror", "-threads", "2", "-i", str(path),
            "-an", "-map", "0:v:0", "-fps_mode", "passthrough", "-threads", "1", "-f", "framehash", "-",
        ])
        return [line.split(b",")[-1] for line in rows.splitlines() if line and not line.startswith(b"#")]

    after = decoded("final.h264")
    require(len(after) == 48 and after == decoded(fog)[-48:], "Wrong final images after seek")
    item = viewer.items[fog]["Id"]
    end = time.monotonic() + 5
    while True:
        saved = viewer.request(f"/Items/{item}?userId={viewer.user}")["UserData"]
        if saved["Played"] and saved["PlaybackPositionTicks"] == 0:
            print("Final 48 decoded pictures matched. Jellyfin marked the film watched and cleared Resume.")
            return
        require(time.monotonic() < end, "Jellyfin did not complete the film")
        time.sleep(.05)


def hub(viewer, *, captions=False):
    """Run the UI and its actual Hub and Player through their private sockets."""
    with player(), socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as confirm:
        confirm.bind("/work/confirm")
        confirm.settimeout(12)
        confirm.listen(1)
        with subprocess.Popen(["/hub", "settings=/work/hub-settings", "run=/work/hub-run",
                               "catalog=/work/catalog"], stderr=subprocess.PIPE, stdin=subprocess.DEVNULL) as shelf:
            try:
                require(select.select([shelf.stderr], [], [], 5)[0], "Hub did not start")
                require(shelf.stderr.readline(256).strip() == b"Lumo Hub ready", "Hub failed to start")
                case = "switch_paused_captions" if captions else "from_home_to_the_same_title"
                if os.environ.get("LUMO_PLAYER_LITEFIN") == "1":
                    case = "review_the_litefin_server"
                if os.environ.get("LUMO_PLAYER_RETURN") == "1":
                    case = "return_from_hdmi_to_resume"
                if os.environ.get("LUMO_PLAYER_FINISH") == "1":
                    case = "finish_after_jump_and_play_again"
                with subprocess.Popen(["/base-test", "--ignored", "--exact",
                                       f"player_link::tests::library::{case}",
                                       "--nocapture"], stdin=subprocess.DEVNULL) as test:
                    try:
                        with confirm.accept()[0] as client:
                            client.settimeout(2)
                            code = client.recv(6, socket.MSG_WAITALL).decode("ascii")
                        require(len(code) == 6 and code.isdigit(), "No test code")
                        require(viewer.request(f"/QuickConnect/Authorize?code={code}", {}) is True,
                                "Could not authorize the synthetic viewer")
                        require(test.wait(timeout=40) == 0, "The Hub visit failed")
                        require(not Path(DOOR).exists(), "Film socket survived exit")
                        if case == "finish_after_jump_and_play_again":
                            check_finished(viewer)
                    finally:
                        stop(test)
            finally:
                stop(shelf)
            require(shelf.returncode == 0, "Hub failed to leave")


@contextmanager
def visit(ticket=7):
    with connect() as control, control.makefile("rb") as notices:
        send(control, order="visit", ticket=ticket)
        require(json.loads(notices.readline(4096)) == {"film": "none"}, "New visit was not empty")
        yield control, notices


def blocked():
    with socket.socket() as slow, connect() as request:
        slow.settimeout(3)
        slow.bind(("127.0.0.1", 0))
        slow.listen(1)
        address = f"127.0.0.1:{slow.getsockname()[1]}"
        send(request, order="choose", page="player/7/setup", row="address", value=address)
        with slow.accept()[0] as held, connect() as live:
            require(held.recv(1024).startswith(b"GET /System/Info/Public "), "Missing public query")
            live.settimeout(.5)
            send(live, order="alive")
            response(live, fails=True)
        # The server never answered. The address stays on the page, for another try.
        setup = response(request)
        require("reconnect" in setup and setup["address"]["text"] == address, "Missing editable address")


def notice(notices, key, value, **expected):
    for _ in range(32):
        record = json.loads(notices.readline(4096))
        if record.get(key) == value and all(record.get(k) == v for k, v in expected.items()):
            return record
    raise RuntimeError("Missing Player notice")


def detail(ticket=7):
    found = page("source-jellyfin", "search", "Fog", ticket=ticket)
    require(len(found) == 1, "Missing generated title")
    return next(iter(found.values()))["opens"]


def feedback(stream, number, kind, pts=0):
    stream.sendall(HEADER.pack(number, kind, pts, 0))


def packet(source):
    header = source.read(HEADER.size)
    require(len(header) == HEADER.size, "Film ended before the requested picture")
    number, kind, pts, size = HEADER.unpack(header)
    require(size <= 6 * 1024 * 1024, "Oversized media payload")
    data = source.read(size)
    require(len(data) == size, "Missing media payload")
    return number, kind, pts, data


def media(source):
    return packet(source)[:3]


def play(door, control, notices):
    name = detail()
    info = page(name)
    subs = info["subtitles"]["opens"]
    tracks = page(subs)
    row = next(row for row in tracks if row.startswith("pick."))
    page(subs, row)
    page(name, "play")
    notice(notices, "film", "opening")
    with door.accept()[0] as base, base.makefile("rb") as source:
        base.settimeout(4)
        number, kind, start = media(source)
        require((kind, start) == (1, 0), "Wrong start")
        feedback(base, number, 14)
        seen = 0
        for _ in range(120):
            stream, kind, pts = media(source)
            if kind == 3:
                seen += 1
                if seen == 1:
                    feedback(base, number, 10)
                feedback(base, number, 7, pts)
                if pts >= 1_500_000:
                    break
        require(seen >= 30, "Too few pictures")
        notice(notices, "film", "plays")
        notice(notices, "subtitle", "Follow the coast.")
        send(control, order="pause")
        notice(notices, "film", "paused", taken=1)

        def arrive(number, to, key):
            """The new stream of a jump, with the key picture before this place, still paused."""
            for _ in range(100):
                stream, kind, pts = media(source)
                if stream != number:
                    require((kind, pts) == (1, to), "Unexpected seek")
                    break
            else:
                raise RuntimeError("No new stream after a jump")
            paused = False
            for _ in range(12):
                active, kind, pts = media(source)
                require(active == stream, "Previous title crossed a seek")
                if kind == 4:
                    paused = True
                if kind == 3:
                    require(pts == key and paused, "Expected the preceding paused keyframe")
                    break
            else:
                raise RuntimeError("Seek has no picture")
            feedback(base, stream, 10)
            feedback(base, stream, 11, to)
            return stream

        chapters = page("tracks")["chapters"]["opens"]
        rows = page(chapters)
        require([row["title"] for row in rows.values()] == ["Harbor", "Mist", "Landfall"], "Wrong chapters")
        require(page(chapters, "chapter.1").leads == "film", "A chapter does not lead to the film")
        number = arrive(number, 3_000_000, 2_000_000)
        # The base has sent one order, and this was none.
        notice(notices, "film", "paused", taken=1, position=3000)
        send(control, order="seek", to=4500)
        arrive(number, 4_500_000, 4_000_000)
        notice(notices, "film", "paused", taken=2, position=4500)
        # End just the retained visit, with neither Stop nor another page request.
        notices.close()
        control.close()
        try:
            require(len(source.read(4 * 1024 * 1024)) < 4 * 1024 * 1024, "Film did not close")
        except ConnectionResetError:
            pass
    return name


def play_unindexed(door, control, notices):
    """Short jump in the file, long jump through the server, pause kept throughout."""
    title = detail()
    page(title)
    page(title, "play")
    notice(notices, "film", "opening")
    with door.accept()[0] as base, base.makefile("rb") as source:
        base.settimeout(12)
        first, kind, at = media(source)
        require((kind, at) == (1, 0), "Wrong start")
        feedback(base, first, 14)
        for _ in range(32):
            number, kind, at = media(source)
            if kind == 3:
                feedback(base, first, 10)
                feedback(base, first, 7, at)
                if at >= 100_000:
                    break
        notice(notices, "film", "plays")
        send(control, order="pause")
        notice(notices, "film", "paused", taken=1)
        for step, target in enumerate((5, 20), 2):
            send(control, order="seek", to=target * 1000)
            expected = first + (1 if target == 5 else 3)
            paused = started = False
            for _ in range(300):
                stream, kind, pts = media(source)
                if stream < expected and not started:
                    require(kind != 1, "Unexpected intermediate delivery")
                    continue
                require(stream == expected, "Unexpected stream after skip")
                if kind == 1:
                    require(not started and pts == target * 1_000_000, "Wrong jump")
                    started = True
                    feedback(base, stream, 14)
                if kind == 4:
                    paused = True
                if kind == 3 and pts == target * 1_000_000:
                    require(paused and started, "Pause did not survive the jump")
                    feedback(base, stream, 10)
                    feedback(base, stream, 11, pts)
                    break
            else:
                raise RuntimeError("Missing target picture")
            notice(notices, "film", "paused", taken=step, position=target * 1000)
            print(f"Paused at {target} s on stream {expected - first + 1}.", flush=True)
        send(control, order="stop")
        require("why" not in notice(notices, "film", "none"), "Stop failed")
    require("play" in page(title), "Could not return to the title")
    return title


def discovery(viewer):
    """The real client must find this local server even without an internet route."""
    require(os.getenv("LUMO_TEST_LIBRARY") == "isolated" and Path.cwd() == Path("/work")
            and socket.if_nameindex() == [(1, "lo"), (2, "playerlab")], "Use the discovery lab")
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as door:
        door.bind(DOOR)
        door.listen(1)
        with player(), visit():
            picker = jellyfin()
            require(list(picker)[:2] == ["discover", "address"], "Missing setup choices")
            alias = os.getenv("LUMO_DISCOVERY_ALIAS") == "1"
            web = os.getenv("LUMO_DISCOVERY_WEB") == "1"
            if not alias and not web:
                # A typo should be editable, even when entered from the phone
                # as a browser link. Never carry its web route into the field.
                with socket.socket() as closed:
                    closed.bind(("127.0.0.1", 0))
                    typo = f"Http://127.0.0.1:{closed.getsockname()[1]}"
                    error = page("setup", "address", typo + "/web/index.html#!/home")
                    require(error["address"]["text"] == typo and "reconnect" in error,
                            "Missing editable address")
                    require("reconnect" in page("setup", "reconnect") and not LOGIN.exists(),
                            "Retry did not preserve the setup page")
                again = page("setup", "address", "Http://127.0.0.1:8096/web/#/home")
                require("code" in again and "source-jellyfin" in page("home", "cancel") and not LOGIN.exists(),
                        "Could not change servers before approval")
                jellyfin()
            start = time.monotonic()
            replies = page("setup", "discover")
            elapsed = time.monotonic() - start
            found = [key for key in replies if key.startswith("server.")]
            require(len(found) == 1 and not LOGIN.exists(), "Expected one unsigned server")
            value = None
            if alias:
                offer = replies[found[0]]
                require("asks" in offer and "container.invalid" not in str(replies),
                        "Expected an editor without the other host")
                value = offer["text"]
                require(value == "http://192.168.73.3:8096", "Expected the local sender only")
                require(not LOGIN.exists() and found[0] in page("servers"), "Server chosen automatically")
            else:
                require("asks" not in replies[found[0]], "Unexpected address review")
            if web:
                # A wrong port entered on the results page must leave the
                # last search available, without another discovery request.
                with socket.socket() as closed:
                    closed.bind(("127.0.0.1", 0))
                    typo = f"127.0.0.1:{closed.getsockname()[1]}"
                    failed = page("servers", "address", typo)
                    require(failed["address"]["text"] == typo and not LOGIN.exists(), "Lost draft")
                restored = page(failed["last-search"]["opens"])
                require(restored[found[0]] == replies[found[0]] and restored["address"]["text"] == typo,
                        "Lost previous server or edit")
                require("/web/" not in str(restored[found[0]]), "Player kept the web client path")
            if not alias and not web:
                # Discovery can work on a server that cannot issue a code.
                # This configuration belongs to the disposable server only.
                config = viewer.request("/System/Configuration")
                require(config["QuickConnectAvailable"], "Expected Quick Connect at startup")
                viewer.request("/System/Configuration", {**config, "QuickConnectAvailable": False})
                disabled = page("servers", found[0])
                require(list(disabled)[:3] == ["reconnect", "address", "last-search"]
                        and "Turn on Quick Connect" in disabled["reconnect"]["help"]
                        and disabled["address"]["text"] and not LOGIN.exists(),
                        "Missing Quick Connect advice or retry address")
                viewer.request("/System/Configuration", config)
                code = page("setup", "reconnect")["code"]["fact"]
                print("Quick Connect off. Retry got a code for the same server after enabling it.")
            else:
                code = page("servers", found[0], value)["code"]["fact"]
            require(len(code) == 6 and code.isascii() and code.isdigit() and not LOGIN.exists(),
                    "Expected Quick Connect before any saved account")
            require(viewer.request(f"/QuickConnect/Authorize?code={code}", {}) is True, "Cannot authorize")
            require("refresh" in page() and "search" in jellyfin() and LOGIN.is_file(), "Missing library")
            require("confirm" in page("logout") and "source-jellyfin" in page("logout", "confirm")
                    and not LOGIN.exists(), "Login remained on sign-out")
    kind = "via the sender address editor" if alias else "without a default route"
    if web:
        kind = "from a published web link after a failed edit"
    print(f"Found Jellyfin {kind} in {elapsed:.3f} s. Quick Connect and sign-out passed.")


def play_change(door, control, notices):
    title = detail()
    page(title)
    page(title, "play")
    notice(notices, "film", "opening")
    times = []
    converted = bytearray()
    shapes = []
    cut = None
    with door.accept()[0] as base, base.makefile("rb") as source:
        base.settimeout(15)
        first, kind, at = media(source)
        require((kind, at) == (1, 0), "Wrong start")
        feedback(base, first, 14)
        active = first
        seen = 0
        for _ in range(400):
            number, kind, at, data = packet(source)
            if number != active:
                require(number == first + 1 and kind == 1 and at == 3_000_000,
                        f"Wrong conversion target at {at} us on stream {number - first + 1}")
                require(seen >= 72, "Expected a direct opening")
                print(f"Converted from {at} us after {seen} direct pictures.", flush=True)
                active, seen = number, 0
                feedback(base, active, 14)
            if kind == 16 and active != first and 0 < at <= 0xffff_ffff:
                shapes.append((at >> 16, at & 65535))
            if kind != 3:
                continue
            if active == first:
                require(at < 4_000_000, "Oversize picture reached Base")
            seen += 1
            if seen == 1:
                feedback(base, active, 10)
            # Leave the display at three seconds while the reader
            # approaches the header at four. Do not acknowledge ahead.
            if active == first:
                feedback(base, active, 7, min(at, 3_000_000))
            else:
                if len(shapes) == 2 and cut is None:
                    cut = at
                times.append(at)
                require(len(converted) + len(data) <= 8 * 1024 * 1024, "Unexpected size for this clip")
                converted.extend(data)
                feedback(base, active, 7, min(at, 7_000_000))
                if at >= 7_000_000:
                    break
        else:
            raise RuntimeError("No converted pictures past the size change")
        require(active == first + 1 and seen >= 90, "Missing converted frames")
        send(control, order="pause")
        notice(notices, "film", "paused", taken=1, position=7000)
        send(control, order="stop")
        require("why" not in notice(notices, "film", "none"), "Stop failed")
    require("resume" in page(title), "Missing Resume on return to title")
    require(shapes and shapes[0] == (320, 180), "Missing original shape on the replacement stream")
    require(len(shapes) == 2 and shapes[1] == (608, 1080), "Wrong display aspect at the cut")
    require(cut == 4_000_000, f"Shape sent at {cut} us. Order near the cut {[n for n in times if 3800000 < n < 4250000]}")
    print("Reopened picture sizes", shapes, "changed at", cut, "us", flush=True)
    Path("changed.h264").write_bytes(converted)
    compare_change(sorted(times))
    return title


def compare_change(times):
    """Compare luma and both chroma planes after restoring the upright shape."""
    def sample(path, n):
        return subprocess.check_output([
            "ffmpeg", "-v", "error", "-xerror", "-nostdin", "-i", path,
            "-an", "-vf", f"select=eq(n\\,{n}),scale=90:160:flags=area,format=yuv420p",
            "-frames:v", "1", "-f", "rawvideo", "pipe:1",
        ], timeout=12)

    for n in (48, 72):
        frame = round((times[n] - 4_000_000) * 24 / 1e6)
        reference = sample("tall.mp4", frame)
        output = sample("changed.h264", n)
        require(len(reference) == len(output) == 21600, "Missing changed picture")
        errors = [sum(abs(a - b) for a, b in zip(output[i:j], reference[i:j])) / (j - i)
                  for i, j in ((0, 14400), (14400, 18000), (18000, 21600))]
        print("Shape comparison at", times[n], "us. Mean plane errors",
              " ".join(f"{e:.2f}" for e in errors), flush=True)
        # The server scales 720x1280 down to 320x180 before encoding.
        # Allow an average of three sample levels in each plane.
        require(max(errors) <= 3, "Converted picture does not match the upright source")


def play_interrupted(door, control, notices):
    title = detail()
    page(title)
    short = os.getenv("LUMO_PLAYER_CHECK") == "short"
    movie = Path("media/Fog/Fog.mkv")
    if short:
        # The lab disables library monitoring. Jellyfin still knows the
        # full runtime but its first conversion runs out of input early.
        movie.rename("full.mkv")
        Path("short.mkv").rename(movie)
    page(title, "play")
    notice(notices, "film", "opening")
    with door.accept()[0] as base, base.makefile("rb") as source:
        base.settimeout(15)
        active, kind, start = media(source)
        require((kind, start) == (1, 0), "Missing conversion")
        feedback(base, active, 14)
        first = active
        ready = False
        held = 0
        restarted = None
        drained = False
        resumed = []
        for _ in range(800):
            number, kind, at = media(source)
            if number != active:
                require(number == first + 1 and kind == 1, "Expected one fresh delivery")
                require(drained == short, "Wrong reason for the replacement")
                if short:
                    require(at == held, "Did not use the last display clock")
                require(1_000_000 <= at <= held < 12_000_000 and held - at <= 500_000,
                        f"Wrong restart position {at} us after {held} us")
                print(f"Reopened at the last display clock of {at} us.", flush=True)
                active, ready, restarted = number, False, at
                feedback(base, active, 14)
            if kind == 9 and short and active == first:
                require(not drained and 4_950_000 <= at <= 5_050_000, f"Unexpected end at {at} us")
                Path("full.mkv").replace(movie)
                print(f"Clean end at {at} us. Restored the 20 s movie.", flush=True)
                held = at
                feedback(base, active, 7, held)
                feedback(base, active, 12)
                drained = True
            if kind != 3:
                continue
            if not ready:
                feedback(base, active, 10)
                ready = True
            if active == first:
                held = max(held, at // 500_000 * 500_000)
                feedback(base, active, 7, held)
            else:
                if not resumed:
                    require(at <= restarted + 50_000, "Replacement skipped the resume point")
                    print(f"First replacement picture at {at} us.", flush=True)
                # Compare presentation times below, since later references
                # can arrive ahead of earlier pictures in decode order.
                resumed.append(at)
                feedback(base, active, 7, min(at, 12_000_000))
                if at >= 12_000_000:
                    break
        else:
            raise RuntimeError("Replacement did not reach 12 s")
        # At 24 fps each picture is 41 or 42 ms apart in Matroska.
        # Stop short of the most recent reference still awaiting B frames.
        display = sorted(t for t in resumed if restarted <= t <= 11_500_000)
        require(display and display[0] <= restarted + 42_000 and display[-1] >= 11_458_000,
                "Missing pictures at the resume point or before the stop")
        require(all(41_000 <= b - a <= 42_000 for a, b in zip(display, display[1:])),
                "Gap or repeat in the new delivery")
        print(f"Continuous replacement pictures from {display[0]} through {display[-1]} us.", flush=True)
        send(control, order="pause")
        notice(notices, "film", "paused", taken=1, position=12000)
        send(control, order="stop")
        require("why" not in notice(notices, "film", "none"), "Stop failed")
    return title


def run(viewer, mode):
    unindexed = mode == "seek"
    change = mode == "change"
    interrupted = mode == "interruption"
    require(os.getenv("LUMO_TEST_LIBRARY") == "isolated" and Path.cwd() == Path("/work"), "Use the lab")
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as door:
        door.bind(DOOR)
        door.listen(1)
        door.settimeout(5)
        with player():
            page(fails=True)
            with visit() as (control, notices):
                page(ticket=8, fails=True)
                require("address" in jellyfin(), "Expected a signed-out visit")
                if mode == "service":
                    blocked()
                port = 8097 if interrupted else 8096
                code = page("setup", "address", f"127.0.0.1:{port}")["code"]["fact"]
                require(len(code) == 6 and code.isascii() and code.isdigit(), "No test code")
                require(viewer.request(f"/QuickConnect/Authorize?code={code}", {}) is True, "Cannot authorize")
                require("refresh" in page() and "search" in jellyfin(), "Missing library")
                require(LOGIN.stat().st_mode & 0o777 == 0o600, "Login is not private")
                check, expected = {
                    "change": (play_change, 70_000_000),
                    "interruption": (play_interrupted, 120_000_000),
                    "short": (play_interrupted, 120_000_000),
                    "seek": (play_unindexed, 200_000_000),
                    "service": (play, 45_000_000),
                }[mode]
                title = check(door, control, notices)
            saved = f"/Items/{title.split('.')[1]}?userId={viewer.user}"
            end = time.monotonic() + 6
            while viewer.request(saved)["UserData"]["PlaybackPositionTicks"] != expected:
                require(time.monotonic() < end, "Display time did not reach Jellyfin")
                time.sleep(.05)
        if interrupted or mode == "short":
            print("Converted stream recovered once and saved 12 seconds.")
            return
        if change:
            print("One conversion, continued past the new sequence, paused and saved 7 s.")
            return
        if unindexed:
            print("No index, paused jumps to 5 and 20 seconds, title return and saved position passed.")
            return
        with player(), visit(11):
            require("begun" in jellyfin(ticket=11), "Reopening lost the login or Continue Watching")
            info = page(title, ticket=11)
            require(info["resume"]["title"] == "Resume at 0:04", "Reopening lost the stop")
            page("logout", ticket=11)
            require("source-jellyfin" in page("logout", "confirm", ticket=11), "Cannot sign out")
            require(not LOGIN.exists(), "Login remained after sign-out")
    print("Player process with Jellyfin, separate health probe, subtitle, chapter, paused jump and socket close passed.")
    print("Reopened with the same viewer at 4.5 s, then removed the login.")
