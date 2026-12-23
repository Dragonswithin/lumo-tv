# SPDX-License-Identifier: GPL-2.0-or-later
"""lumo-color and the picture of a PC, in the lab of lab.py.

The program is built from the same source as for the TV, but for this PC, with
the compiler's checks for memory errors and with the library of parts/lab.c. That
library has its numbers from /lab/color and leaves a line in /lab/colors at each
start.

`Alone` talks to the program like the manager does (src/color.rs), and `alone`
runs the checks with it. `together` asks what a phone gets from the manager while
the program works, fails, hangs or is missing. home/tests/low_latency.rs has the
rules themselves. Here one example of each is enough.
"""
import os
import shutil
import signal
import socket
import subprocess
import threading
import time
from pathlib import Path

from lab_tv import OLD_KEY, until

PROGRAM = Path("/system/lumo/lumo-color")
NUMBERS, STARTS = Path("/lab/color"), Path("/lab/colors")
KNOWN = {"LD_LIBRARY_PATH": "/system/lib:/lib"}
GAME = "tv_settings/picture/more_picture/game_low_latency"
MODE = "tv_settings/picture/picture_mode"
UNKNOWN = 255
# A minute without a question, and what a busy PC may add to it.
IDLE = range(60, 75)


class Alone:
    """The program without a manager."""
    def __init__(self, numbers=None, program=PROGRAM, gone=False):
        NUMBERS.unlink(missing_ok=True)
        if numbers:
            NUMBERS.write_text(numbers)
        self.link, theirs = socket.socketpair()
        self.link.settimeout(5)
        if gone:
            self.link.close()
        self.began = time.monotonic()
        with theirs:
            self.process = subprocess.Popen([program], stdin=theirs, stdout=subprocess.DEVNULL,
                                            stderr=subprocess.DEVNULL, env=KNOWN)

    def ask(self, questions=b"?"):
        """The answers to all questions, or what has come until the end."""
        self.link.sendall(questions)
        answer = b""
        while len(answer) < 2 * len(questions) and (more := self.link.recv(100)):
            answer += more
        return tuple(answer)

    def ended(self, limit=5):
        try:
            return self.process.wait(limit)
        except subprocess.TimeoutExpired:
            return None


def alone(check):
    """Returns a check for the end, because the program waits a minute for a question."""
    lazy = Path("/lab/lazy")
    shutil.copy(PROGRAM, lazy)
    idle = Alone("0 5 5", lazy)
    idle.ask()
    program = Alone("0 5 5")
    for numbers, answer in [
        # The TV's own modes, and two of the owner's.
        ("0 5 0", (0, 5)), ("11 0 5", (11, 0)), ("5 6 5", (5, 5)), ("6 13 2", (6, 2)),
        # What the TV does not know, and what it does not say.
        ("12 5 5", (UNKNOWN, 5)), ("-1 5 5", (UNKNOWN, 5)), ("0 -1 5", (0, UNKNOWN)), ("0 7 -1", (0, UNKNOWN)),
        # Numbers that no TV should have. One byte cannot hold the last two.
        ("0 7 8", (0, UNKNOWN)), ("256 5 5", (UNKNOWN, 5)), ("0 7 261", (0, UNKNOWN)),
    ]:
        NUMBERS.write_text(numbers)
        seen = program.ask()
        check(f"the numbers {numbers}", seen == answer, seen)
    NUMBERS.write_text("3 5 5")
    check("several questions at once", program.ask(b"???") == (3, 5) * 3)
    check("the TV's library leaves no file behind", not list(Path("/tmp").glob("VCtrlClient*")))
    program.link.close()
    check("it ends with its manager's connection", program.ended() == 0)
    failed = Alone()
    check("it ends if the TV's library does not start", failed.ended() == 2)
    stuck = Alone("stuck")
    stuck.link.settimeout(0.5)
    try:
        seen = stuck.ask()
    except TimeoutError:
        seen = "nothing"
    check("a library that hangs gives no answer", seen == "nothing", seen)
    stuck.process.kill()
    stuck.ended()
    late = Alone("stuck", gone=True)
    check("it does not outlive a manager that has ended before it", late.ended() == 1)
    late.process.kill()

    def later():
        code = idle.ended(IDLE.stop)
        took = time.monotonic() - idle.began
        check("nobody has asked it for a minute", code == 0 and took >= IDLE.start, (code, took))
    return later


def together(lab):
    tv, web, check = lab.tv, lab.web, lab.check
    path = "/menu_native/dynamic/" + GAME

    def row():
        """Whether a phone may change the setting, and its number for a change."""
        item = web.ask("GET", path, key=OLD_KEY)[1]["ITEMS"][0]
        check("the setting is always there", item.get("HIDDEN") != "TRUE", item)
        return item.get("ENABLED") != "FALSE", item["HASHVAL"]

    def change(value):
        """The outcome, and what has reached the TV."""
        before = len(tv.told(GAME))
        wish = {"REQUEST": "MODIFY", "HASHVAL": row()[1], "VALUE": value}
        word = web.ask("PUT", path, wish, OLD_KEY)[1]["STATUS"]["RESULT"]
        return word, [change["VALUE"] for change in tv.told(GAME)[before:]]

    def starts():
        return len(STARTS.read_text().splitlines()) if STARTS.exists() else 0
    refused, taken = ("READ_ONLY_ERROR", []), ("SUCCESS", ["Off"])
    tv.values |= {GAME: "On", "tv_settings/system/menu_language": "English"}
    NUMBERS.write_text("0 5 5")
    lab.start()
    check("nobody needs the program before the first question", not lab.running("lumo-color"))
    before = starts()
    check("a PC on HDMI-1 keeps it on", (row()[0], change("Off")) == (False, refused))
    check("and can turn it on", change("On") == ("SUCCESS", ["On"]))
    NUMBERS.write_text("0 7 5")
    check("the same in a mode that was made from Computer", (row()[0], change("Off")) == (False, refused))
    NUMBERS.write_text("0 7 0")
    check("but not in one that was made from another", (row()[0], change("Off")) == (True, taken))
    NUMBERS.write_text("11 5 5")
    check("and not for a picture with less color", (row()[0], change("Off")) == (True, taken))
    NUMBERS.write_text("0 5 5")
    tv.select("hdmi5")
    check("HDMI-5 is always free", (row()[0], change("Off")) == (True, taken))
    tv.select("hdmi1")
    check("one program has answered all of this", starts() == before + 1, starts())
    tv.changes.clear()
    # The TV names the new mode. After a while it has its own value for the setting.
    tv.tell(MODE, 7)
    tv.values[GAME] = "Off"
    check("a new picture mode cannot break the picture", until(lambda: tv.told(GAME), 5))
    tv.values[GAME] = "On"
    time.sleep(4)
    written = tv.told(GAME)
    check("one change is enough", written == [{"TYPE": "T_LIST_V1", "VALUE": "On"}], written)
    tv.changes.clear()
    # Someone turns it off in the TV's own menu. The TV only names the key.
    tv.tell("ir_command", {"IR": "0x100009", "KEY": {"CODESET": 3, "CODE": 7, "ACTION": 0}})
    tv.values[GAME] = "Off"
    check("the TV's own menu cannot break it either", until(lambda: tv.told(GAME), 5))
    tv.changes.clear()
    tv.select("hdmi5")
    tv.values[GAME] = "Off"
    tv.tell(MODE, 5)
    time.sleep(5)
    check("and HDMI-5 stays as it is", not tv.told(GAME), tv.changes)
    tv.select("hdmi1")
    tv.values[GAME] = "On"
    for process in lab.running("lumo-color"):
        os.kill(process, signal.SIGKILL)
    check("a program that has ended starts again", (row()[0], starts()) == (False, before + 2), starts())
    lab.child.kill()
    check("a killed manager takes it along", until(lambda: not lab.running("lumo-color")))
    lab.start()
    away = PROGRAM.rename("/system/lumo/away")
    check("without the program the TV works as before", (row()[0], change("Off")) == (True, taken))
    away.rename(PROGRAM)
    NUMBERS.write_text("stuck")
    lab.start()
    before = starts()
    _, _, first = web.ask("GET", path, key=OLD_KEY)
    alive = tv.ping(21)
    check("nobody waits long for a program that hangs", first < 5 and until(alive, 5), first)
    check("it does not stay", until(lambda: not lab.running("lumo-color"), 5))
    _, _, second = web.ask("GET", path, key=OLD_KEY)
    check("nobody waits for it twice", second < 2 and starts() == before + 1, (second, starts()))
    check("and the setting stays free", change("Off") == taken)
    lab.start()

    def nobody_answers():
        try:
            web.ask("GET", path, key=OLD_KEY)
        except (OSError, IndexError):
            pass
    waiting = threading.Thread(target=nobody_answers)
    waiting.start()
    until(lambda: lab.running("lumo-color"))
    lab.child.kill()
    check("a killed manager takes it along even now", until(lambda: not lab.running("lumo-color"), 2))
    # The web server's end of the connection closes with the lab's next start.
    lab.stop()
    waiting.join()
    check("no file is left behind", not list(Path("/tmp").glob("VCtrlClient*")))
    NUMBERS.unlink()
