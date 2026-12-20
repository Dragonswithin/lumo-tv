# SPDX-License-Identifier: GPL-2.0-or-later
"""Targeted, visible checks. The normal interactive image has no test PIN."""

import os
import struct
import time

from check_helpers import reboot_and_pair, require, select
from check_media import clip, jellyfin_tv
from check_motion import motion
from check_reconnect import reconnect


def check(session, case):
    board, view = session.board, session.view

    def until(condition, label, timeout=15, *, allowed_error=None):
        end = time.monotonic() + timeout
        while not condition():
            session.tick()
            require(not session.error or session.error == allowed_error, f"{label} failed")
            if time.monotonic() >= end:
                raise TimeoutError(f"Timed out waiting for {label}")

    def show(seconds=0.55):
        deadline = time.monotonic() + seconds
        until(lambda: time.monotonic() >= deadline, "display")

    def press(name):
        count = session.frames
        view.panel[name].click()
        until(lambda: session.frames == count + 1, name)
        show()

    if case == "unmarked":
        show(2)
        require(not board.frame and not board.cpu51 and not board.log.strip()
                and os.pread(board.ram, 64, 0x2000000) == bytes(64),
                "Unmarked boot went past the first stage")
    elif case == "corrupt":
        until(lambda: "LUMO no bootable image" in board.log, "both images to be rejected")
        require(not board.frame and "LUMO init" not in board.log, "Bad image started")
    else:
        until(lambda: session.ready, "controller and display")
        show()
        if case == "fallback":
            require("LUMO primary rejected" in board.log and "LUMO reserve" in board.log,
                    "Reserve boot was not observed")
        else:
            require("LUMO primary" in board.log and "LUMO reserve" not in board.log, "Unexpected boot path")
        if case == "panel":
            state = board.inputs()
            require(all(state["ddc"]) and all(state["hpd"]) and all(state["profiles"][:4]),
                    "C52 did not publish four complete EDID profiles")
            require(not state["profiles"][4] and not board.raster, "Converter was active in setup")

            def choices(link, previous=None):
                # Check each card's fill well inside its border before
                # comparing the full guest and desktop frames separately.
                image = view.screen.pixmap().toImage()
                require(session.page == "Setup" and not image.isNull(), "Missing connection choices")
                for name, y in (("Wi-Fi", 502), ("Bluetooth", 665)):
                    expected = 0xfffff8eb if name == link else 0xff172f43
                    native = struct.unpack_from("<I", board.osd, (1920 * y + 500) * 4)[0]
                    visible = image.pixelColor(image.width() * 500 // 1920, image.height() * y // 1080)
                    require(native == expected, f"Expected {link} focus on the guest")
                    require(visible.rgba() == expected, f"Expected {link} focus on the desktop")
                if previous is not None:
                    require(board.osd == previous[0], f"Guest did not restore the {link} screen")
                    require(image == previous[1], f"Desktop did not restore the {link} screen")
                return board.osd, image

            first = choices("Wi-Fi")
            press("Volume -")
            second = choices("Bluetooth")
            press("Input")
            nearby = view.screen.pixmap().toImage()
            require(session.page == "Connect", "Input did not confirm Bluetooth")
            press("Input")
            choices("Bluetooth", second)
            press("Volume +")
            choices("Wi-Fi", first)
            press("Input")
            require(session.page == "Connect" and nearby != view.screen.pixmap().toImage(),
                    "The connection screens were not distinct")
            require("LUMO key 1 " not in board.log, "Panel check received infrared")
        if case == "switch":
            press("Volume -")
            view.ble.click()
            for i in range(3):
                press("Input")
                if i != 1:
                    until(lambda count=1 + i // 2: board.log.count("LUMO Bluetooth ready") == count, "Bluetooth start")
                old = session.frames
                view.submit.click()
                until(lambda old=old: session.pending and session.frames > old, "PIN display")
                require("LUMO disposable pairing fixture" not in board.log, "Use the interactive image")
                show()
                if i == 1:
                    old = session.frames
                    view.cancel.click()
                    until(lambda old=old: not session.pending and session.frames > old, "phone cancellation")
                press("Input")
                require(not session.pending and session.page == "Setup", "Stale pairing screen")
                if i == 0:
                    until(lambda: "LUMO Bluetooth idle" in board.log, "Bluetooth stop")
                    disconnect = session.pool.submit(board.radio.call, board.radio.peer.disconnect())
                    until(disconnect.done, "LE disconnect")
                    disconnect.result()
                    press("Volume +")
                    view.wifi.click()
                if i == 1:
                    press("Volume -")
                    view.ble.click()
            require("LUMO page Home" not in board.log, "A cancelled request paired")
        measure = case in ("focus-wifi", "focus-bluetooth")
        retain = case in ("reconnect-wifi", "reconnect-bluetooth")
        advanced = measure or retain or case in (
            "hdmi", "hdmi5", "motion", "audio", "clip", "hd", "tracks", "stream", "transcode", "sender", "uhd", "uhd-long", "uhd-seek", "jellyfin-tv", "apps", "login", "offline", "app-exit", "restart",
        )
        if advanced or case in ("wifi", "bluetooth", "hold"):
            bluetooth = case in ("bluetooth", "focus-bluetooth", "reconnect-bluetooth", "audio", "offline")
            if bluetooth:
                require(board.network is None, "Bluetooth check requires a disconnected LAN")
                press("Volume -")
                view.ble.click()
            press("Input")
            marker = "LUMO Bluetooth ready" if bluetooth else "LUMO remote ready"
            until(lambda: marker in board.log, marker)
            previous = session.frames
            view.submit.click()
            until(lambda: session.pending and session.frames > previous, "displayed PIN")
            require("LUMO disposable pairing fixture" in board.log, "A test-only image is required")
            show()
            view.pin.setText(os.environ["LAB_TEST_DIGITS"])
            view.submit.click()
            until(lambda: session.paired and session.page == "Home", "pairing")
            show()
            if advanced:
                if measure:
                    focus_changes(session, until)
                elif retain:
                    reconnect(session, until, show, bluetooth)
                elif case == "motion":
                    motion(session, until, show)
                elif case == "restart":
                    restart(session, until, show)
                elif case == "app-exit":
                    from check_apps import app_exit
                    app_exit(session, until, show)
                elif case == "offline":
                    from check_apps import watchlist
                    watchlist(session, until)
                elif case == "login":
                    from check_apps import sign_in
                    sign_in(session, until)
                elif case == "apps":
                    from check_apps import lifecycle
                    lifecycle(session, until, show)
                elif case in ("hd", "tracks", "stream", "transcode", "sender", "uhd", "uhd-long", "uhd-seek", "jellyfin-tv"):
                    jellyfin_tv(session, until, show)
                elif case == "clip":
                    clip(session, until, show)
                elif case == "audio":
                    amplifier(session, until, show)
                else:
                    hdmi(session, until, show, converter_only=case == "hdmi5")
                print(f"{case} passed, {session.frames} guest frames", flush=True)
                return
            if case == "hold":
                for target in ("Setup", "Home"):
                    n = session.frames
                    start = time.monotonic()
                    button = view.panel["Input"]
                    button.setDown(True)
                    button.pressed.emit()
                    until(lambda: board.held == "Input", "Input down")
                    until(lambda wanted=target: session.page == wanted, "held Input", 7)
                    button.released.emit()
                    button.setDown(False)
                    print(f"Input held for {time.monotonic() - start:.2f} s to open {target}")
                    show()
                    require(session.frames == n + 1 and session.page == target, "Hold also caused a tap")
            view.keys["right"].click()
            until(lambda: "LUMO page Home focus 1 selected 0" in board.log and not session.job, "phone Right")
            show()
            view.keys["ok"].click()
            until(lambda: "LUMO page Input focus 1 selected 1" in board.log and not session.job, "phone OK")
            query = "/menu_native/dynamic/tv_settings/devices/current_input"
            # Exercise back-to-back TCP opens. The virtual MAC can raise
            # another RX event while Linux finishes the previous poll.
            def read_back():
                for _ in range(32 if case == "wifi" else 1):
                    reply = session.mobile.request(query, authorized=True)
                    require(reply["ITEMS"][0]["VALUE"] == "HDMI-2", "Input did not change")

            result = session.pool.submit(read_back)
            until(result.done, "input read-back")
            result.result()
            require("LUMO key 1 " not in board.log, "Unexpected infrared")
            show()
    print(f"{case} passed, {session.frames} guest frames", flush=True)


def focus_changes(session, until):
    """Time phone clicks through the visible Home repaint on a fresh board."""
    view, board = session.view, session.board
    count = view.inputs.count()
    samples = []
    require(session.selected == session.focus == 0 and not view.infrared.isChecked(), "Unexpected Home state")
    for n in range(100):
        direction = 1 if n < 50 else -1
        expected = (session.focus + direction) % count
        prior = session.frames
        key = view.keys["right" if direction > 0 else "left"]
        require(key.isEnabled(), "Phone busy before focus change")
        start = time.monotonic_ns()
        key.click()
        until(lambda old=prior: session.frames > old, "focus change")
        view.screen.repaint()
        samples.append((time.monotonic_ns() - start) / 1_000_000)
        # Inspect the raised tile's fill on the latched guest overlay. The
        # input under the highlight must stay idle until an explicit OK.
        active = [i for i in range(count)
                  if struct.unpack_from("<I", board.osd, (723 * 1920 + 155 + 244 * i) * 4)[0] == 0xfffff8eb]
        require(active == [expected] and not board.raster,
                f"Press {n + 1} highlighted {active}, expected tile {expected} and no video")
        # The guest logs its state *after* latching the frame. Finish the
        # phone exchange and cross-check that report before the next click.
        until(lambda target=expected: session.focus == target and not session.job, "focus report")
        require(session.page == "Home" and session.selected == 0, "Unintended input switch")
    samples.sort()
    on_time = sum(t <= 100 for t in samples)
    print(f"Home focus   {on_time}/100 within 100 ms   p95 {samples[94]:.1f} ms   "
          f"worst {samples[-1]:.1f} ms", flush=True)
    require(on_time >= 95, "Home focus exceeded the 100 ms target more than five times")


def volume_stress(session, until):
    """Keep a slow shared-receiver signal locked during rapid phone commands."""
    board = session.board
    generation, offset = board.generation, len(board.log)

    def burst():
        for _ in range(60):
            session.mobile.key(5, 1)
            session.mobile.key(5, 0)
        path = "/menu_native/dynamic/tv_settings/audio/volume"
        return session.mobile.request(path, authorized=True)["ITEMS"][0]["VALUE"]

    result = session.pool.submit(burst)

    def steady():
        require(board.generation == generation and board.raster and board.osd[3] == 0,
                "Volume change interrupted a locked picture")
        return result.done()

    until(steady, "120 volume commands at 23.976 Hz", 45)
    require(result.result() == 20 and "LUMO HDMI-" not in board.log[offset:],
            "Volume drifted or the guest lost lock during the key burst")
    print("120 phone volume commands at 23.976 Hz, no picture interruption", flush=True)


def hdmi(session, until, show, *, converter_only):
    """Verify guest reception, converter routing and visible pixels independently."""
    from sim import board_monitor, sx7a_cables as cables, sx7a_signals as signals

    board, view = session.board, session.view

    def edit(port):
        view.port.setCurrentIndex(port)
        source = view.sources[port]
        require(source.isVisible(), "Test source controls are hidden")
        return source

    def pattern(port, vic, color=0, audio=7, alt=False):
        source = edit(port)
        old = len(board.log)
        index = source.mode.findData(signals.Signal(signals.TIMINGS[vic], alt).word)
        require(index >= 2, f"Missing test timing {vic}")
        source.color.setCurrentIndex(color)
        source.audio.setCurrentIndex(audio)
        source.mode.setCurrentIndex(index)
        return old

    def picture(port, old):
        source = edit(port)
        signal = signals.SOURCES[port][source.word()]
        mode = signal.mode
        number = port + 1
        audio = source.audio.currentIndex()
        rate, bits = cables.PCM[audio - 1] if audio else (0, 0)
        sound = "No audio detected"
        if rate:
            sound = f"Audio {rate // 1000} kHz" if port == 4 else f"PCM {rate / 1000:g} kHz  {bits}-bit"
        scan = "i" if mode.interlaced else "p"
        refresh = f"{round(signal.hz)} Hz" if port == 4 else signal.rate
        detail = (f"LUMO HDMI-{number} {mode.image_width}x{mode.height}{scan}  {refresh}"
                  f"    /    {signals.COLORS[signal.color]}    /    {sound}")
        until(lambda: board.raster and board.raster[0] == signal and detail in board.log[old:]
              and board.inputs().get("active") == number and board.osd[-4:] == bytes(4),
              f"HDMI {number} {mode.resolution} {signal.rate} {sound}")
        show(0.3)
        seen = board.inputs()
        caps = seen["profiles"][port]
        require(signal.offer(caps) == "Advertised", "Mode missing from EDID")
        require(caps["vic"] == sum(1 << vic for vic, _ in modes) and caps["clock"] == 300
                and caps["y444"] and caps["y422"] and not caps["y420"], "Wrong video capabilities")
        require(caps["basic_audio"] and caps["pcm"] == 2 and caps["stereo"] == (1 << len(cables.PCM)) - 1,
                "Missing stereo PCM formats")
        require(seen.get("active") == number and seen["clock"][port] and seen["sampled"][port],
                "No matching measurement for this picture")
        if port == 4:
            require(seen["route"] == "converter", "Wrong converter route")
            if board.display:
                require(seen["switch"] is None, "Shared receiver remained selected on HDMI 5")
            status = seen["converter_status"]
            require(status["valid"] and status["status_read"] and status["khz"] == rate // 1000,
                    "Converter status was not measured")
        else:
            require(seen["route"] == "main" and seen["switch"] == number and sum(seen["clock"][:4]) == 1,
                    "Shared receiver on the wrong input")
            require(signal.matches_avi(seen.get("avi")), "Incomplete or stale AVI packet")
            require(seen.get("ssr") == [mode.image_width, mode.height >> mode.interlaced],
                    "Wrong field size sent to converter")
            if rate:
                report = seen["audio"]
                require(all(report[k] for k in ("valid", "packet_read", "clock_read", "rate_read", "detector_read"))
                        and (report["rate"], report["depth"]) == (rate, bits), "Missing stereo measurements")
            else:
                require("audio" not in seen, "Stale PCM report")
        require(signals.pattern_sampling(board.raster[1], mode) == signal.sampling, "Bad native source detail")
        frame = view.screen.pixmap().toImage()
        bar = frame.pixelColor(frame.width() * 3 // 10, frame.height() // 3)
        require(bar.alpha() == 255 and max(bar.red(), bar.green(), bar.blue()) > 150,
                "Expected a visible test bar behind the guest OSD")
        if mode.image_width * 3 == mode.height * 4:
            require(all(frame.pixelColor(frame.width() * x // 12, frame.height() // 3).rgba() == 0xff000000
                        for x in (1, 11)), "4:3 source stretched across the screen")
        print(f"HDMI {number}   {mode.resolution}   {signal.rate}   {signals.COLORS[signal.color]}   {sound}",
              flush=True)

    port = 4 if converter_only else 0
    require(not board.display and not board.raster and not board.inputs().get("active"),
            "Unexpected receiver before tuning")
    old = select(session, until, port)
    prefix = f"LUMO HDMI-{port + 1} "
    until(lambda: prefix + "Unplugged" in board.log[old:], "unplugged input")
    show()
    old = len(board.log)
    edit(port).mode.setCurrentIndex(1)
    until(lambda: prefix + "Searching" in board.log[old:], "powered cable without signal")
    show()
    require(not board.raster and not board.inputs()["clock"][port], "Cable alone locked")

    # Exercise the complete advertised video list on both reception paths.
    # Keep two equal clocks on different sockets for the switch test below.
    modes = ((16, 0), (19, 1), (5, 2), (95, 0), (1, 0), (4, 1),
             (31, 0), (32, 2), (33, 0), (34, 1), (93, 2), (94, 0))
    for vic, color in modes:
        for alt in range(2 if vic in signals.ALTERNATE else 1):
            before = board.generation
            picture(port, pattern(port, vic, color, alt=bool(alt)))
            require(board.generation == before + 1, "Unexpected picture during retuning")
            if not converter_only and vic == 32 and alt:
                volume_stress(session, until)

    last_picture = board.generation
    old = pattern(port, 63)
    until(lambda: prefix + "Unsupported" in board.log[old:] and not board.raster
          and board.osd[3] == 255, "unsupported signal screen")
    require(board.inputs()["sampled"][port] and not board.inputs().get("active"),
            "Unadvertised 120 Hz signal was not rejected")

    old = len(board.log)
    edit(port).mode.setCurrentIndex(0)
    until(lambda: board.inputs()["released"][port] and not board.raster
          and prefix + "Unplugged" in board.log[old:], "unplug and release")
    show()
    require(board.osd[3] == 255, "Missing signal screen was transparent")
    picture(port, pattern(port, 16))
    # Even a brief exposure between UI ticks increments the converter's
    # native raster generation. Only the reconnected picture is allowed.
    require(board.generation == last_picture + 1, "A rejected or unstable picture was briefly exposed")

    # Pull a live cable, then return with exactly the same signal.
    before = board.generation
    old = len(board.log)
    edit(port).mode.setCurrentIndex(0)
    until(lambda: board.inputs()["released"][port] and not board.raster and board.osd[3] == 255
          and prefix + "Unplugged" in board.log[old:], "release of a live source")
    picture(port, pattern(port, 16))
    require(board.generation == before + 1, "Reconnected source did not get a fresh picture")

    if converter_only:
        require(not board.display, "HDMI 5 started the shared receiver")
    else:
        initial = board.generation
        pattern(1, 16)
        pattern(2, 19, 1, audio=2)
        pattern(3, 5, 2, audio=6)
        pattern(4, 95, audio=4)
        show()
        require(board.generation == initial and board.inputs().get("active") == 1,
                "Editing a different source changed the picture")
        for target in (1, 2, 3, 4, 0):
            before = board.generation
            picture(target, select(session, until, target))
            require(board.generation != before, "Previous input's picture was reused")
        # Change the selection again as soon as the phone reads it back,
        # without waiting for each in-flight measurement to complete.
        for target in (2, 4, 1, 3):
            select(session, until, target)
        picture(0, select(session, until, 0))
    # HDMI 5 only reports whole kHz. Exercise each distinct rate there,
    # and every advertised rate and word size on the shared receiver.
    before = board.generation
    for audio in ((0, 1, 6, 7) if converter_only else range(len(cables.PCM) + 1)):
        old = len(board.log)
        edit(port).audio.setCurrentIndex(audio)
        picture(port, old)
        require(board.generation == before, "Audio change interrupted the picture")

    until(lambda: not any(board.osd), "information banner to clear", 5)
    count = session.frames
    show(0.35)
    require(session.frames == count, "Idle input continuously redrew its OSD")
    view.info.click()
    until(lambda: session.frames > count and not session.job and any(board.osd)
          and session.page == "Input", "phone Info")
    show()
    view.keys["back"].click()
    until(lambda: not session.job and session.page == "Home" and not board.raster, "stop on Back")
    show()
    require(not board.inputs().get("active"), "Input continued behind the home screen")
    if not converter_only:
        require(board.inputs()["switch"] is None, "Shared receiver remained selected")
        require(board.receiver_idle(), "Display mailbox remained busy")
        # Newer engines also count interrupts without inspecting message data.
        counters = getattr(board_monitor, "media_activity", None)
        activity = counters(board.video) if counters else None
        show(0.35)
        require(board.receiver_idle(), "Display mailbox restarted behind Home")
        if activity is not None:
            rx = activity.get("display")
            require(rx and rx.raises and rx.reads == rx.clears and "av" not in activity,
                    "Incomplete display mailbox exchange")
            require(counters(board.video) == activity, "Idle receiver did not sleep")
    require("LUMO video error" not in board.log and "LUMO amplifier error" not in board.log
            and "LUMO key 1 " not in board.log,
            "Receiver fault or unexpected infrared input")


def amplifier(session, until, show):
    """Observe the silent control port independently of the guest volume bar."""
    from sim import amp

    board, view = session.board, session.view

    def controls():
        state = amp.amplifier_controls(board.video)
        if state and "transfers" not in state:
            # The first control snapshot reports the same ten counters
            # separately at bytes 20..63, skipping the word at 36.
            state["transfers"] = struct.unpack("<4I4x6I", os.pread(board.video, 44, 20))
        return state

    def expect(volume=None, muted=False):
        off = volume is None
        master = 0xff if not volume else round(48 + (100 - volume) * 158 / 99)
        mute = 3 if muted or off else 0
        blocked = 3 if mute or not volume else 0

        def match():
            state = controls()
            return (not session.job and state and state["trim"] == "complete"
                    and state["shutdown"] == off and state["master"] == master
                    and state["soft_mute"] == mute and state["blocked"] == blocked)

        label = "standby" if off else f"volume {volume}, muted {muted}"
        until(match, label)
        show(0.32)
        require(match(), f"Unstable amplifier at {label}")
        state = controls()
        writes, reads, stops, rejected, trims, _, _, filters, partial, unsupported = state["transfers"]
        require(trims == 1 and stops == writes + reads and not (rejected or filters or partial or unsupported),
                "Incomplete or unexpected amplifier transaction")
        require(state["channels"] == [48, 48], "Unexpected channel adjustment")
        if "fine" in state:
            require(state["fine"] == 0, "Unexpected fine volume adjustment")
        print(f"Amplifier   {label}   master 0x{master:02x}   blocked {blocked}", flush=True)

    def set_volume(value):
        path = "/menu_native/dynamic/tv_settings/audio/volume"
        request = session.mobile.request
        item = request(path, authorized=True)["ITEMS"][0]
        request(path, {"HASHVAL": item["HASHVAL"], "REQUEST": "MODIFY", "VALUE": value}, authorized=True)
        require(request(path, authorized=True)["ITEMS"][0]["VALUE"] == value, "Volume did not change")

    require(not controls() and not board.network, "Expected an untouched amplifier and disconnected LAN")
    view.port.setCurrentIndex(1)
    source = view.sources[1]
    source.audio.setCurrentIndex(0)
    source.mode.setCurrentIndex(2)
    select(session, until, 1)
    until(lambda: board.raster and "No audio detected" in board.log, "silent HDMI picture")
    show()
    require(not controls(), "Amplifier started without audio")
    initial = board.generation
    source.audio.setCurrentIndex(7)
    expect(20)
    view.keys["volumeup"].click()
    expect(21)
    require(board.osd[(934 * 1920 + 1300) * 4 + 3] == 255, "Volume bar missing")
    view.panel["Volume -"].click()
    expect(20)
    view.keys["mute"].click()
    expect(20, True)
    for value in (0, 1, 100, 20):
        result = session.pool.submit(set_volume, value)
        until(result.done, "phone volume readback")
        result.result()
        expect(value, value == 0)
        if value == 0:
            view.keys["mute"].click()
            expect(0)
    source.audio.setCurrentIndex(0)
    expect()
    source.audio.setCurrentIndex(6)
    expect(20)
    require(board.generation == initial and board.raster, "Audio controls interrupted the picture")
    before = controls()
    show(0.65)
    require(controls() == before, "Idle amplifier was continuously reprogrammed")
    source.mode.setCurrentIndex(0)
    expect()
    require(not board.raster, "Stale picture after cable loss")
    view.port.setCurrentIndex(4)
    view.sources[4].mode.setCurrentIndex(2)
    select(session, until, 4)
    expect(20)
    require(board.inputs().get("active") == 5, "Converter source did not start")
    view.keys["power"].click()
    expect()
    require(session.page == "Asleep" and not board.raster, "Standby did not stop the picture")
    view.keys["power"].click()
    until(lambda: not session.job and session.page == "Home", "wake to Home")
    expect()
    view.keys["menu"].click()
    until(lambda: not session.job and session.page == "About", "wake preference")
    previous = board.frame
    view.keys["right"].click()
    until(lambda: not session.job and board.frame != previous, "choose last input")
    show()
    view.keys["power"].click()
    until(lambda: not session.job and session.page == "Asleep", "standby after preference")
    view.keys["power"].click()
    until(lambda: not session.job and session.page == "Input" and board.inputs().get("active") == 5
          and board.raster, "wake to HDMI 5")
    expect(20)
    view.keys["home"].click()
    until(lambda: not session.job and session.page == "Home" and not board.raster, "Home from HDMI 5")
    expect()
    require("LUMO amplifier error" not in board.log and "LUMO video error" not in board.log
            and "LUMO key 1 " not in board.log, "Media fault or unexpected infrared input")


def restart(session, until, show):
    """Cold boot and reset preferences without storing pairing data."""
    view = session.view

    def key(name):
        view.keys[name].click()
        until(lambda: not session.job, name)

    def audio(expected):
        future = session.pool.submit(session.mobile.request, "/menu_native/dynamic/tv_settings/audio",
                                     authorized=True)
        until(future.done, "audio readback")
        values = [entry["VALUE"] for entry in future.result()["ITEMS"]]
        require(values == expected, "Unexpected audio preferences")

    view.sources[3].mode.setCurrentIndex(2)
    select(session, until, 3)
    until(lambda: session.board.raster, "connected HDMI 4")
    key("volumeup")
    key("mute")
    audio([21, "On"])
    key("menu")
    until(lambda: session.page == "About", "open settings")
    key("right")
    show()
    reboot_and_pair(session, until, show, keep=True, destination="Input")
    until(lambda: session.selected == 3 and session.board.raster
          and session.board.inputs().get("active") == 4, "restore HDMI 4 after re-pairing")
    audio([21, "On"])
    print("Fresh virtual boot restored HDMI 4, mute and volume after pairing", flush=True)
    reboot_and_pair(session, until, show, keep=False)
    require(session.selected == session.focus == 0 and not session.board.raster,
            "Reset retained last input")
    audio([20, "Off"])
    key("power")
    until(lambda: session.page == "Asleep", "standby")
    key("power")
    until(lambda: session.page == "Home", "default wake preference")
    print("Reset restored Home, HDMI 1, volume 20 and sound on", flush=True)
