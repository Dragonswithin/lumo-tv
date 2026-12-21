# SPDX-License-Identifier: GPL-2.0-or-later
"""Use synthetic inputs for file builds. Neither sample contains vendor software."""
from dataclasses import replace
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import m60_files as files
import m60_results as results


def digest(data):
    return sha256(data).hexdigest()


class FileTests(unittest.TestCase):
    def setUp(self):
        work = TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.input = Path(work.name) / "input"
        self.output = Path(work.name) / "output"
        self.data = bytes([5]) * 608
        self.input.write_bytes(self.data)
        expected = bytearray(self.data)
        for k in (32, 44, 148, 292):
            expected[k] = 1
        self.expected = bytes(expected)
        self.change = replace(files.CHANGES["settings"],
                              original=digest(self.data), changed=digest(self.expected))

    def test_settings_only_changes_four_positions(self):
        files.prepare(self.input, self.output, self.change)
        self.assertEqual(self.input.read_bytes(), self.data)
        self.assertEqual(self.output.read_bytes(), self.expected)
        self.assertEqual(self.output.stat().st_mode & 0o077, 0)

    def test_wait_edits_only_the_approved_region(self):
        data = bytes([0]) * 515
        # Synthetic data differs everywhere in this span, unlike the real script.
        script = (b'      p=$!; sleep 5; wait "$p"\n'
                  b'      while test -d /proc/$p;do sleep 5; done\n')
        expected = data[:362] + script + data[439:]
        change = replace(files.CHANGES["storage"], original=digest(data),
                         changed=digest(expected), differences=77)
        self.assertEqual(files.transform(data, change), expected)
        self.assertEqual(files.CHANGES["storage"].differences, 55)

    def test_real_pins_reject_synthetic_and_truncated_files(self):
        for spec in files.CHANGES.values():
            for n in (0, spec.size - 1, spec.size, spec.size + 1):
                self.input.write_bytes(bytes(n))
                with self.subTest(size=n), self.assertRaises(ValueError):
                    files.prepare(self.input, self.output, spec)
                self.assertFalse(self.output.exists())

    def test_refuse_changed_digest_or_wrong_count(self):
        for spec in (replace(self.change, differences=3), replace(self.change, changed="0" * 64)):
            with self.assertRaises(ValueError):
                files.prepare(self.input, self.output, spec)
            self.assertFalse(self.output.exists())

    def test_refuse_to_overwrite_input_or_output(self):
        self.output.write_bytes(b"keep")
        for target in (self.input, self.output):
            with self.assertRaises(FileExistsError):
                files.prepare(self.input, target, self.change)
        self.assertEqual(self.input.read_bytes(), self.data)
        self.assertEqual(self.output.read_bytes(), b"keep")

    def test_input_link_and_output_link(self):
        self.output.symlink_to(self.input)
        with self.assertRaises(ValueError):
            files.read_file(self.output, len(self.data))
        with self.assertRaises(FileExistsError):
            files.prepare(self.input, self.output, self.change)
        self.assertEqual(self.input.read_bytes(), self.data)

    def test_refuse_special_file(self):
        os.mkfifo(self.output)
        with self.assertRaises(ValueError):
            files.read_file(self.output, len(self.data))

    def test_remove_only_incomplete_new_file(self):
        with patch.object(files.os, "fsync", side_effect=OSError("simulated error")):
            with self.assertRaises(OSError):
                files.prepare(self.input, self.output, self.change)
        self.assertFalse(self.output.exists())
        self.assertEqual(self.input.read_bytes(), self.data)

    def test_check_requires_the_requested_version(self):
        files.verify(self.data, self.change, "original")
        files.verify(self.expected, self.change, "changed")
        with self.assertRaises(ValueError):
            files.verify(self.expected, self.change, "original")


class SamplerTests(unittest.TestCase):
    """Only the process paths and delay change. Never consult a real process table."""

    @staticmethod
    def fixture(folder, sleep_ids=(), problem=None):
        script = (Path(__file__).parent / "m60_sleep.sh").read_text(encoding="utf-8")
        script = script.replace("/proc/", "./fake/$sample/").replace("/system/bin/toybox sleep 3", ":")
        if "/proc/" in script or "sleep 3;" in script:
            raise RuntimeError("Fixture does not isolate the sampler")
        for i in range(6):
            here = folder / "fake" / str(i)
            here.mkdir(parents=True)
            (here / "uptime").write_text(f"{8 + 3 * i}.08 0.00\n")
            (here / "stat").write_text(f"cpu 1 2 3 {1000 + 1200 * i} 0 0 0 0 0 0\n")

            def process(pid, name, ppid, birth, children=0, state="S"):
                path = here / str(pid)
                path.mkdir()
                row = [pid, f"({name})", state, ppid, *([0] * 9), 7, 11,
                       children, 4, *([0] * 4), birth, 0]
                (path / "stat").write_text(" ".join(map(str, row)) + "\n")

            issue = problem if i == 2 else None
            process(20, "sleep", 88, 444)  # unrelated supervisor
            process(23, "app with spaces", 66, 101)
            process(30, "storaged-launch", 1, 55, 1 + i if sleep_ids else 1)
            if issue != "missing":
                process(99, "storaged", 2 if issue == "parent" else 30,
                        222 if issue == "restart" else 66, state="Z" if issue == "zombie" else "S")
            if issue == "duplicate":
                process(98, "storaged", 30, 33)
            if sleep_ids:
                # Reuse the PID to check that start ticks distinguish two children.
                process(42, "sleep", 30, sleep_ids[i])
        return script

    def run_case(self, **kwargs):
        with TemporaryDirectory() as tmp:
            script = self.fixture(Path(tmp), **kwargs)
            return subprocess.run(["/bin/sh", "-s"], cwd=tmp, input=script, text=True,
                                  capture_output=True, timeout=5)

    def test_polling_and_reused_pid(self):
        result = self.run_case(sleep_ids=(70, 70, 80, 90, 90, 100))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Distinct launcher sleep children 4", result.stdout)
        self.assertIn("Exited child CPU ticks           5", result.stdout)
        self.assertIn("Elapsed hundredths of a second  1500", result.stdout)
        self.assertIn("Total CPU ticks on four cores    6000", result.stdout)

    def test_waiting_excludes_other_parents(self):
        result = self.run_case()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Distinct launcher sleep children 0", result.stdout)
        self.assertIn("Exited child CPU ticks           0", result.stdout)

    def test_reject_ambiguous_process_tree(self):
        for issue in ("missing", "parent", "restart", "duplicate", "zombie"):
            with self.subTest(issue=issue):
                result = self.run_case(problem=issue)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("Incomplete sample", result.stderr)
                self.assertFalse(result.stdout)


class ResultsTests(unittest.TestCase):
    def setUp(self):
        source = results.review.SAMPLE.with_name("m60-tv.json")
        self.data = json.loads(source.read_text(encoding="utf-8"))

    def test_remote_completion_excludes_camera_and_warm_up(self):
        data = json.loads(results.controller.SAMPLE.read_text())
        report = results.controller.report(data)
        for text in ("164.7", "26.5", "151.3", "29.2", "305.0", "178.2", "44.8", "12 replies", "camera"):
            self.assertIn(text, report)
        for row in data["input_reads"]:
            row[0] = 9999
        self.assertEqual(report, results.controller.report(data))

    def test_controller_requires_matched_series_and_valid_windows(self):
        data = json.loads(results.controller.SAMPLE.read_text())
        for bad in (dict(input="HDMI-1"), dict(camera_used=True), dict(acks=11),
                    dict(matching_status_replies=11), dict(input_reads=data["input_reads"][:2]),
                    dict(keys=data["keys"][::-1]),
                    dict(status=dict(data["status"], fresh=data["status"]["fresh"][:5])),
                    dict(response=dict(data["response"], prompt=[[1, 2]] * 8)),
                    dict(web=dict(data["web"], before=[float("nan")] * 6))):
            with self.subTest(bad=next(iter(bad))), self.assertRaises(ValueError):
                results.controller.report(dict(data, **bad))
        for fields in (dict(exit_after_ms=10), dict(menu_two_ticks_ms=[120, 30]), dict(menu_ticks=1),
                       dict(prior_ticks=False), dict(menu_ms=float("inf"))):
            with self.subTest(field=next(iter(fields))), self.assertRaises(ValueError):
                results.controller.report(dict(data, keys=[dict(data["keys"][0], **fields), *data["keys"][1:]]))

    def test_followup_keeps_tv_checks_separate(self):
        folder=results.review.SAMPLE.parent
        data=json.loads((folder/"m60-tv-followup.json").read_text())
        report=results.followup(data,folder)
        for result in ("Repeat", "Five files matched", "154.4 ms", "69.2 ms", "385.0 ms", "1091.2 ms"):
            self.assertIn(result,report)
        with self.assertRaises(ValueError):
            results.followup(dict(data,later_checks=dict(data["later_checks"],opening_time_ms=300)),folder)
        for bad in (dict(status=[]),dict(units="s"),dict(status=[[10,2,3,4,5]]*3),
                    dict(input=[[[100,2,10]]*4]*3),dict(status=[[float("nan"),2,3,4,5]]*3)):
            with self.assertRaises(ValueError):
                results.request_times(dict(data["controller"],**bad))
        for value in ("15.87s","15.86s","15.83s","0.111%","0.127%","0.032%","15.40s","2 exited records"):
            self.assertIn(value,report)
        for bad in (dict(signal="empty"),dict(timer="experimental"),
                    dict(dismissals=data["dismissals"][::-1]),
                    dict(dismissals=[dict(v,row="Picture") for v in data["dismissals"]]),
                    dict(dismissals=[dict(v,picture_returned=None) for v in data["dismissals"]]),
                    dict(services=dict(data["services"],stable_identities=False)),
                    dict(services=dict(data["services"],optional_cpu_ticks=False)),
                    dict(storage=dict(data["storage"],centiseconds=450)),
                    dict(storage=dict(data["storage"],distinct_sleeps=1))):
            with self.assertRaises(ValueError):
                results.followup(dict(data,**bad),folder)

    def test_timed_opening_is_independent_of_earlier_attempts(self):
        raw = results.review.SAMPLE.with_name("m60-tv-menu.json")
        data = json.loads(raw.read_text(encoding="ascii"))
        report = results.timed_opening(data)
        for text in ("540 to 596 ms", "573 to 630 ms", "34, 34, 34", "55.2 ms", "33.4 ms"):
            self.assertIn(text, report)
        data["sensor_ns"].pop()
        with self.assertRaises(ValueError):
            results.timed_opening(data)

    def test_saved_results(self):
        report = results.hardware(self.data)
        for result in ("3/3 openings", "3/3 after Exit, Back, Exit", "4 -> 0", "6 -> 0"):
            self.assertIn(result, report)

    def test_count_only_simultaneous_crossings(self):
        self.data["settings"]["after_restart"][1]["halfway_frames"][0] += 1
        self.assertIn("2/3 openings", results.hardware(self.data))

    def test_exit_counts_visible_dismissals_separately(self):
        report = results.hardware(self.data)
        self.assertIn("0/2 presses closed Settings", report)
        self.assertIn("1/1 closed Settings in a separate check", report)
        self.data["remote"]["corrected"]["closed"] = [False]
        self.assertIn("0/1 closed Settings", results.hardware(self.data))

    def test_missing_exit_observation_or_different_key(self):
        for trial in ({"key": "4/0"}, {"closed": []}, {"closed": [None]}, {"closed": [1]}):
            with self.subTest(trial=trial), self.assertRaises(ValueError):
                with patch.dict(self.data["remote"]["corrected"], trial):
                    results.hardware(self.data)
        self.data["remote"]["previous"]["acknowledged"] = 1
        with self.assertRaises(ValueError):
            results.hardware(self.data)

    def test_different_service_or_sampling_interval_rejected(self):
        for key, value in (("seconds", 12), ("one_pair", False), ("reads", 5), ("with_sleep", 7)):
            with self.subTest(key=key), self.assertRaises(ValueError):
                with patch.dict(self.data["storage"]["waiting"], {key: value}):
                    results.hardware(self.data)

    def test_different_input_rejected(self):
        self.data["input"] = "HDMI-1"
        with self.assertRaises(ValueError):
            results.hardware(self.data)


if __name__ == "__main__":
    unittest.main()
