# SPDX-License-Identifier: GPL-2.0-or-later
"""Follow actual converter pixels through both receivers and the visible lab."""

from check_helpers import check_standby, require, select

from sim import sx7a_signals as signals


def target(session, port):
    """Locate the white field by its pixels, independently of the frame counter."""
    signal, pixels = session.board.raster
    width, height = signal.mode.image_width, signal.mode.height
    unit = (height // 128) & ~1
    top = (height // 4) & ~1
    row = (top + unit * 3) * width * 4
    offset = pixels.find(b"\xff" * (unit * 14 * 4), row, row + width * 4)
    require(offset >= row, "Moving target missing from the native source")
    # The preceding black pixel also ends in an opaque alpha byte.
    left = (offset - row + 3) // 4 - unit
    require(0 <= left <= width - 16 * unit and left % 2 == 0, "Moving target outside the source")
    y = top + unit * 8
    image = session.view.screen.pixmap().toImage()
    ticks = 0
    for i in range(1, 15):
        x = left + i * unit + unit // 2
        at = (y * width + x) * 4
        native = pixels[at]
        visible = image.pixelColor(x * image.width() // width, y * image.height() // height)
        require(native in (0, 255) and pixels[at:at + 4] == bytes((native, native, native, 255))
                and all(abs(channel - native) < 70 for channel in visible.getRgb()[:3]),
                "Screen did not show the converter's moving target")
        if native == 0:
            ticks += 1
    require(ticks == port + 1, "Picture belongs to the previous HDMI socket")
    # Only after finding the actual position, compare it with the selected
    # receiver's 120-picture crossing, including the return journey.
    phase = (session.board.picture - 1) % 240
    travel = width - width // 4 - 16 * unit
    expected = width // 8 + travel * min(phase, 240 - phase) // 120
    require(left == expected & ~1, "The pixels and receiver picture number disagree")
    return left


def motion(session, until, show):
    board, view = session.board, session.view
    initial = board.osd

    def configure(port, code):
        view.port.setCurrentIndex(port)
        source = view.sources[port]
        index = source.mode.findData(signals.Signal(signals.TIMINGS[code], True).word)
        require(index > 1, "Missing fractional test source")
        if source.word() <= 1:
            source.color.setCurrentIndex(1 if code == 32 else 2)
        source.mode.setCurrentIndex(index)
        if not source.motion.isChecked():
            source.motion.click()
        require(source.motion.isChecked(), "Motion unavailable")

    def watch(port, count=12):
        number = port + 1
        signal = signals.SOURCES[port][view.sources[port].word()]
        until(lambda: board.picture and board.raster and board.raster[0] == signal
              and board.inputs().get("active") == number and board.osd[3] == 0,
              f"moving HDMI {number} (check that make engines ran in Lumo TV Emulator)")
        require(signals.pattern_sampling(board.raster[1], signal.mode) == signal.sampling,
                "Motion obscured the native reference strips")
        lock = board.generation
        positions = set()
        pictures = []

        def sampled():
            require(board.generation == lock and board.raster and board.picture and board.osd[3] == 0,
                    "Moving picture interrupted or retuned")
            if pictures and board.picture == pictures[-1]:
                return False
            require(not pictures or board.picture > pictures[-1], "Source frame went backwards")
            positions.add(target(session, port))
            pictures.append(board.picture)
            return len(pictures) >= count

        until(sampled, "distinct native and displayed pictures", 6)
        wire = {}

        def timed():
            nonlocal wire
            wire = board.inputs()
            return "cadence" in wire

        until(timed, "receiver clock")
        cadence = wire["cadence"]
        expected = (cadence["edges"] + int(signal.mode.interlaced)) >> signal.mode.interlaced
        require(wire["active"] == number and wire["route"] == ("converter" if port == 4 else "main")
                and abs(cadence["hz"] - float(signal.hz)) < 0.01 and 0 <= expected - pictures[-1] <= 12,
                "Motion did not follow the selected receiver clock")
        require(len(positions) >= count // 2, "Receiver advanced without moving the picture")
        print(f"HDMI {number}   {signal.mode.resolution}   {signal.rate}   {signal.sampling}   "
              f"{len(pictures)} pictures checked across {pictures[-1] - pictures[0] + 1} source frames", flush=True)

    # Identical sources. Only the target itself distinguishes their pixels.
    for port in range(5):
        configure(port, 32)
    require(not board.raster, "Motion started behind Home")
    for port in (0, 1, 2, 3, 4, 0):
        select(session, until, port)
        watch(port, count=60 if port in (0, 4) else 12)

    for port in (0, 4):
        if port:
            select(session, until, port)
            watch(port)
        source = view.sources[port]
        lock = board.generation
        until(lambda: not any(board.osd), "banner to clear while the source moves", 5)
        previous = board.picture
        view.info.click()
        until(lambda: not session.job and any(board.osd) and board.picture > previous, "Info during motion")
        require(board.generation == lock, "Info interrupted the moving picture")
        source.motion.click()
        until(lambda: not board.picture and board.raster, "static chart")
        still = board.raster[1]
        show(0.22)
        require(board.raster[1] == still and board.generation == lock, "Disabling motion broke lock")
        source.motion.click()
        watch(port)
        require(board.generation == lock, "Enabling motion retuned the receiver")
        for name in ("volumeup", "volumedown"):
            previous = board.picture
            view.keys[name].click()
            until(lambda: not session.job and board.picture > previous, "volume during motion")
            require(board.generation == lock, "Phone control interrupted the source")

        for index, label in ((1, "Searching"), (0, "Unplugged")):
            old = len(board.log)
            source.mode.setCurrentIndex(index)
            until(lambda: f"LUMO HDMI-{port + 1} {label}" in board.log[old:] and not board.raster
                  and board.osd[3] == 255 and not board.inputs().get("active"), label)
            show(0.25)
            require(not board.picture and not board.inputs()["clock"][port], "Stale video after loss")
            configure(port, 16)
            watch(port)
            require(board.generation == lock + 1, "Unexpected picture during signal recovery")
            lock = board.generation
        for code in (5, 95):
            configure(port, code)
            watch(port)
        before = len(board.log)
        configure(port, 63)
        until(lambda: f"LUMO HDMI-{port + 1} Unsupported" in board.log[before:]
              and not board.raster and not board.picture and board.osd[3] == 255,
              "unsupported moving pattern to stay covered")
        configure(port, 95)
        watch(port)
        view.keys["home"].click()
        until(lambda: session.page == "Home" and not session.job and not board.raster
              and not board.inputs().get("active"), "Home during motion")
        show(0.3)
        require(not board.picture and board.osd[3] == 255, "Moving video under Home")
        if port == 0:
            require(board.osd == initial, "Changing signals left stale pixels on Home")

        # A moving source must also release the converter in standby.
        # The default wake screen retains the input highlight on both paths.
        home = board.osd
        select(session, until, port)
        watch(port)
        view.keys["power"].click()
        until(lambda: not session.job and session.page == "Asleep" and not board.raster
              and not board.inputs().get("active"), "standby during motion")
        show(0.25)
        check_standby(session)
        view.keys["power"].click()
        until(lambda: not session.job and session.page == "Home" and board.osd == home,
              "wake to the same input highlight")
        require(not board.raster and not board.inputs().get("active"), "Wake resumed video behind Home")

    for port in (0, 4, 1, 4, 0):
        select(session, until, port)
    watch(0)
    view.keys["back"].click()
    until(lambda: not session.job and session.page == "Home" and not board.raster, "Back during motion")
    require(board.osd == initial and not board.inputs().get("active") and "LUMO video error" not in board.log,
            "Converter did not release the last source")
