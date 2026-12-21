# SPDX-License-Identifier: GPL-2.0-or-later
"""Synthetic group 215 process trees for both supported shells. No device access."""
import io
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest

import m60_windows as windows

SCRIPT = Path(__file__).with_name("m60_observe.sh")
CASES = {
    "ui": ("ok", "restart", "missing", "duplicate", "switch_reset", "stopped", "ticks_reset",
           "missing_status", "app_changed", "bad_counter", "double_app"),
    "services": ("ok", "exec", "missing_manager", "extra_server", "parent", "replaced",
                 "optional_exit", "unexpected_owner", "optional_off", "unstable"),
}
GOOD = {"ok", "exec", "optional_off"}


def build_tree(directory, issue="ok"):
    def record(root, pid, name, ppid=1, start=4, cpu=1, state="S", switches=None):
        p = root / str(pid)
        p.mkdir(parents=True, exist_ok=True)
        # State, PPID, fields 5..13, utime, stime, fields 16..21, starttime.
        fields = [state, ppid, *([0] * 9), cpu, 0, *([0] * 6), start, 0, 0]
        (p / "stat").write_text(f"{pid} ({name}) " + " ".join(map(str, fields)) + "\n")
        if switches is not None:
            (p / "status").write_text(f"Name:\t{name}\nvoluntary_ctxt_switches:\t{switches}\n"
                                      "nonvoluntary_ctxt_switches:\t253\n")

    for i in range(4):
        root = directory / f"proc{i}"
        root.mkdir()
        (root / "stat").write_text(f"cpu 11 22 33 {1000 + i*2000} 0 0 0 0 90 99\n")
        (root / "uptime").write_text(f"{1000+5*i}.08 401.00\n")
        problem = issue if i else "ok"
        record(root, 1, "init", 0)
        record(root, 12, "sysapp MainThre", start=20 if problem == "app_changed" else 4)
        record(root, 17, "unrelated ) task")
        if problem == "double_app":
            record(root, 18, "sysapp MainThre")
        threads = root / "12/task"
        record(threads, 20, "APPBGThread", start=63 if problem == "restart" else 4,
               cpu=0 if problem == "ticks_reset" else 10 + 20*i,
               state="T" if problem == "stopped" else "S",
               switches=0 if problem == "switch_reset" else 35 + 125*i)
        if problem == "duplicate":
            record(threads, 31, "APPBGThread", switches=112)
        if problem != "missing":
            record(threads, 22, "UIUpdateThread", cpu=33 + i,
                   switches=None if problem == "missing_status" else
                   "unknown" if problem == "bad_counter" else 9 + 198*i)
        record(root, 60, "logwrapper", 1)
        record(root, 61, "amapp")
        owner = 60 if issue == "exec" else 61 if problem == "unexpected_owner" else 1
        record(root, 62, "lighttpd", owner)
        record(root, 63, "lighttpd")
        if problem == "extra_server":
            record(root, 64, "lighttpd")
        record(root, 65, "logwrapper", 62)
        if problem != "missing_manager":
            record(root, 66, "manage", 65, start=7 if problem == "replaced" else 4)
        record(root, 67, "logwrapper", 61, state="Z")
        if issue != "exec" and problem != "unstable":
            record(root, 68, "init_scpl.sh", 60, state="Z")
        record(root, 69, "unrelated", 1, state="Z")
        record(root, 70, "storaged-launch")
        record(root, 71, "storaged", 61 if problem == "parent" else 70)
        for pid, name in enumerate(("iperf", "iperf", "StartCirrent.sh", "RS232Server",
                                    "amazonHawaiiSer", "conjure", "cast_shell"), 72):
            if issue == "optional_off" and pid < 77 or problem == "optional_exit" and pid == 73:
                continue
            record(root, pid, name, cpu=10+i)


def isolated_script(*, delay=False):
    text = SCRIPT.read_text()
    text = text.replace("/proc/", "./proc$i/")
    text = text.replace("service_check() {", "service_check() {\n    i=0")
    # The ui loop already advances i. Advance just the services sample independently.
    text = text.replace("\n    /system/bin/toybox sleep 5\n    services",
                        "\n    /system/bin/toybox sleep 5\n    i=1\n    services")
    if not delay:
        text = text.replace("/system/bin/toybox sleep 5", ":")
    if "/proc/" in text or not delay and "toybox" in text:
        raise AssertionError("Failed to isolate the observer")
    return text


def verify(case, issue, proc):
    if issue not in GOOD:
        if proc.returncode == 0 or "Incomplete sample." not in proc.stderr:
            raise AssertionError(f"Expected refusal for {issue}: {proc.stderr}")
        if case == "ui":
            try:
                windows.read_windows(io.StringIO(proc.stdout))
            except ValueError:
                return
            raise AssertionError("Partial observation accepted")
        if proc.stdout:
            raise AssertionError("An incomplete service sample must not report results")
        return
    # The M60-D1 ash writes blank prompt lines to stderr when reading -s.
    if proc.returncode or proc.stderr.strip():
        raise AssertionError(proc.stderr or "Unexpected shell error")
    if case == "ui":
        rows = windows.read_windows(io.StringIO(proc.stdout))
        if any(r.rates() != (1.0, 25.0, 0.05, 39.6) for r in rows):
            raise AssertionError("CPU or context switches were misattributed")
    else:
        expected = ("Manager server parent " + ("logwrapper." if issue == "exec" else "init."),
                    "Exited startup shell " + ("0." if issue == "exec" else "1."),
                    "Exited wrapper under app manager 1.", "Browser processes 1.",
                    "Cast shell processes 1.", "Diagnostics " + ("0." if issue == "optional_off" else "2."),
                    "optional processes " + ("0." if issue == "optional_off" else "5."))
        if not all(token in proc.stdout for token in expected):
            raise AssertionError(proc.stdout)


class ObserverTests(unittest.TestCase):
    def test_shell(self):
        for mode, cases in CASES.items():
            for issue in cases:
                with self.subTest(mode=mode, issue=issue), TemporaryDirectory() as work:
                    build_tree(Path(work), issue)
                    proc = subprocess.run(["/bin/sh", "-s", "--", mode], input=isolated_script(),
                                          text=True, cwd=work, timeout=5, capture_output=True)
                    verify(mode, issue, proc)

    def test_bad_arguments(self):
        with TemporaryDirectory() as work:
            for args in ([], ["extra"], ["ui", "services"]):
                with self.subTest(args=args):
                    proc = subprocess.run(["/bin/sh", "-s", "--", *args], input=isolated_script(),
                                          text=True, cwd=work, timeout=5, capture_output=True)
                    self.assertNotEqual(proc.returncode, 0)
                    self.assertIn("Choose ui or services", proc.stderr)
                    self.assertFalse(proc.stdout)

    def test_weighted_counts(self):
        rows = [windows.Window(i+1, 500, ticks, work, 100, 1, 200)
                for i, (ticks, work) in enumerate(((1800, 10), (2000, 10), (2200, 40)))]
        report = windows.report(rows)
        line = next(line for line in report.splitlines() if line.startswith("Total"))
        self.assertEqual(line.split()[:4], ["Total", "15.00", "1.000%", "20.00"])
        self.assertIn("Of 6,000 total ticks, 60 were background and 3 were UI.", report)
        self.assertIn("0.0167 percentage points", report)

    def test_distinguish_ui_from_background(self):
        exit_rows = [windows.Window(j, 500, 2000, 10, 75, ui, 200)
                     for j, ui in enumerate((10, 2, 0), 1)]
        back_rows = [windows.Window(j, 500, 2000, 20, 125, 1, 195) for j in (1, 2, 3)]
        result = windows.compare(exit_rows, back_rows).splitlines()
        self.assertEqual(result[2].split(), ["1", "-0.500", "-10.00", "+0.450", "+1.00"])
        self.assertEqual(result[4].split()[3], "-0.050")
        self.assertEqual(result[5].split()[3], "+0.150")
        self.assertEqual(windows.compare(back_rows, exit_rows).splitlines()[2].split()[3], "-0.450")
        with self.assertRaises(ValueError):
            windows.compare(exit_rows, back_rows[:1])
        with self.assertRaises(ValueError):
            windows.report(back_rows[::-1])

    def test_reject_unusable_windows(self):
        header = ",".join(windows.HEADER)
        lines = [f"{i},500,2000,20,125,1,195" for i in range(1,4)]
        variants = [[header], [header, *lines, lines[0]], ["unknown", *lines],
                    [header, *reversed(lines)], [header, *lines[:2]]]
        for wrong in ("2,500,2000", "2,500,500,20,125,1,195", "2,1,2000,20,125,1,195",
                      "2,500,2000,20,-3,1,195", "2,500,2000,503,125,1,195"):
            variants.append([header, lines[0], wrong, lines[2]])
        for data in variants:
            with self.subTest(data=data), self.assertRaises(ValueError):
                windows.read_windows(io.StringIO("\n".join(data)))


if __name__ == "__main__":
    unittest.main()
