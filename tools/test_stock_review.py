# SPDX-License-Identifier: GPL-2.0-or-later
"""Host-only checks for the stock userspace reports."""

import contextlib
import csv
import io
from pathlib import Path
import tempfile
import unittest

import stock_review as review


class SettingsTests(unittest.TestCase):
    def setUp(self):
        self.rows = list(review.read_rows(review.SAMPLE, review.SETTINGS))

    def test_active_pairs_and_different_visual_outcomes(self):
        report = review.settings_report(self.rows)
        self.assertIn("1852 -> 1077 ms (-41.8%)", report)
        self.assertIn("1728 -> 1093 ms (-36.7%)", report)
        first, fifth = report.split("HDMI-5")
        self.assertIn("Source visible", first)
        self.assertNotIn("HOLD", first)
        self.assertIn("HOLD", fifth)
        self.assertEqual(report, review.settings_report(reversed(self.rows)))

    def test_navigation_and_guest_idle_costs_are_separate(self):
        report = review.settings_report(self.rows, "video5 current")
        self.assertIn("386 -> 392 ms (one press each)", report)
        self.assertIn("379 -> 420 ms (one press each)", report)
        self.assertIn("Guest CPU time per 5 s idle window (9 windows per boot)", report)
        self.assertIn("10.93 -> 15.10 ms", report)
        self.assertIn("9.74 -> 18.44 ms", report)
        self.assertIn("23.95 -> 27.00 ms", report)

    def test_optional_measurements_require_comparable_samples(self):
        minimal = [{k: row[k] for k in review.SETTINGS} for row in self.rows]
        report = review.settings_report(minimal)
        self.assertIn("-41.8%", report)
        self.assertNotIn("Guest CPU", report)
        self.assertNotIn("Down to Audio", report)
        self.rows[1].update(down_ms="", idle_windows="4")
        report = review.settings_report(self.rows[:2])
        self.assertIn("Idle window counts differ", report)
        self.assertNotIn("UI mean", report)
        self.assertNotIn("Down to Audio", report)
        self.assertIn("Up to Picture", report)
        self.rows[0]["up_ms"] = "NaN"
        with self.assertRaises(ValueError):
            review.settings_report(self.rows[:2])

    def test_incomplete_pair_or_duplicate(self):
        for rows in ([], self.rows[:1], self.rows + self.rows[:1]):
            with self.assertRaises(ValueError):
                review.settings_report(rows)

    def test_comparisons_require_matched_conditions(self):
        for field in ("comparison", "port", "firmware", "signal", "connection", "services", "divisor",
                      "emulator", "harness"):
            with self.subTest(field=field), self.assertRaises(ValueError):
                review.settings_report([self.rows[0], {**self.rows[1], field: "99"}])

    def test_unknown_or_black_source_never_qualifies_as_visible(self):
        for index in (0, 1):
            for status in ("", "unknown", "unmeasured", "opaque black overlay", "no signal title"):
                rows = [dict(row) for row in self.rows[:2]]
                rows[index]["preview"] = status
                self.assertIn("HOLD", review.settings_report(rows))

    def test_show_the_connection_order_and_which_panel_lost_the_source(self):
        rows = [dict(row, connection="after selection") for row in self.rows[:2]]
        rows[1]["preview"] = "opaque black overlay"
        report = review.settings_report(rows)
        self.assertIn("HOLD", report)
        self.assertIn("after selection", report)
        self.assertIn("source chart -> opaque black overlay", report)
        rows[0]["preview"] = "unreviewed label"
        result = review.settings_report(rows)
        self.assertIn("unverified -> opaque black overlay", result)
        self.assertNotIn("unreviewed label", result)

    def test_other_pairs_keep_their_own_repeat_ranges_and_return_checks(self):
        for filename, spread, expected in (
            ("empty-settings.csv", "1692–1776 -> 893–937 ms", "No Signal title returned"),
            ("hdmi5-repeat.csv", "1719–2079 -> 1028–1148 ms", "Both versions showed a black overlay"),
        ):
            rows = review.read_rows(review.SAMPLE.with_name(filename), review.SETTINGS)
            with self.subTest(sample=filename):
                result = review.settings_report(rows)
                self.assertIn(spread, result)
                self.assertIn(expected, result)

    def test_compare_only_within_one_hdmi5_connection_order(self):
        path = review.SAMPLE.with_name("hdmi5-repeat.csv")
        rows = list(review.read_rows(path, review.SETTINGS))
        report = review.settings_report(rows)
        self.assertEqual(report.count("Both versions showed a black overlay."), 2)
        selected = review.settings_report(rows, "video5late current")
        self.assertIn("after HDMI-5 selection", selected)
        self.assertIn("1850 -> 1077 ms (-41.8%)", selected)
        self.assertIn("1227 -> 434 ms", selected)
        self.assertIn("HOLD", selected)
        self.assertNotIn("video5b current", selected)
        self.assertNotIn("video5return current", selected)
        revisit = review.settings_report(rows, "video5return current")
        self.assertIn("8 guest s after second HDMI-5 title", revisit)
        self.assertIn("1885 -> 1085 ms (-42.4%)", revisit)
        self.assertIn("1228 -> 487 ms", revisit)
        self.assertIn("Source visible before and after dismissal on both panels.", revisit)
        self.assertNotIn("HOLD", revisit)
        early = next(row for row in rows if row["variant"] == "stock" and row["connection"] == "after title")
        late = next(row for row in rows if row["variant"] == "short" and row["connection"] != "after title")
        with self.assertRaisesRegex(ValueError, "different connection"):
            review.settings_report([early, dict(late, comparison=early["comparison"])])

    def test_empty_source_is_separate(self):
        rows = [dict(row, signal="empty", preview="no signal title") for row in self.rows[:2]]
        result = review.settings_report(rows)
        self.assertIn("No Signal title returned", result)
        self.assertIn("No Signal median", result)
        self.assertNotIn("Clear menu median", result)
        self.assertNotIn("Source visible", result)

    def test_invalid_measurements_never_look_like_improvements(self):
        for field, value in (("first_ms", "-4"), ("first_ms", "NaN"), ("repeat_median_ms", "0"),
                             ("close_median_ms", "inf"), ("variant", "other"), ("port", "HDMI-6"),
                             ("second_ms", "1.5"), ("repeat_median_ms", "1814"), ("close_median_ms", "1000")):
            with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                review.settings_report([self.rows[0], {**self.rows[1], field: value}])

    def test_report_keeps_regressions(self):
        self.rows[1].update(second_ms="2778", third_ms="2779", repeat_median_ms="2778")
        self.assertIn("(+50.0%)", review.settings_report(self.rows[:2]))

    def test_separate_comparisons_and_ignore_timer(self):
        rows = [*self.rows, dict(self.rows[0], variant="timer"), dict(self.rows[0], comparison="unfinished")]
        result = review.settings_report(rows)
        self.assertIn("Skipped 1", result)
        single = review.settings_report(rows, "video1 current")
        self.assertIn("HDMI-1", single)
        self.assertNotIn("HDMI-5", single)
        with self.assertRaises(ValueError):
            review.settings_report(rows, "unfinished")
        with self.assertRaises(ValueError):
            review.settings_report(rows, "absent")

    def test_same_port_different_comparisons_stay_separate(self):
        rows = [dict(row, port="HDMI-1") for row in self.rows]
        result = review.settings_report(rows)
        self.assertEqual(result.count("Reopen median"), 2)
        self.assertEqual(result.count("HOLD"), 1)


class QuickTests(unittest.TestCase):
    def setUp(self):
        sample = review.SAMPLE.with_name("quick-audio.csv")
        self.rows = list(review.read_rows(sample, review.QUICK))

    def test_first_opening_regression_and_repeat_improvement(self):
        report = review.settings_report(self.rows, "empty rapid", quick=True)
        self.assertIn("2614 -> 2688 ms (+74 ms)", report)
        self.assertIn("1726 -> 1511 ms (-12.5%)", report)
        self.assertIn("No Signal title returned", report)
        self.assertNotIn("Clear menu median", report)

    def test_active_chart_and_empty_title_have_distinct_pairs(self):
        report = review.settings_report(reversed(self.rows), "active rapid", quick=True)
        self.assertIn("2856 -> 2208 ms (-648 ms)", report)
        self.assertIn("1828 -> 1510 ms (-17.4%)", report)
        self.assertIn("1793–1865 -> 1441–1525 ms", report)
        self.assertIn("Exit/Back/Exit/Back", report)
        self.assertIn("Source visible", report)
        self.assertNotIn("No Signal", report)
        self.assertEqual(review.settings_report(self.rows, quick=True).count("Four verified pairs"), 2)
        active = [row for row in self.rows if row["comparison"] == "active rapid"]
        for update in (dict(preview="no signal title"), dict(preview="opaque black overlay"),
                       dict(visible_returns="3"), dict(confirmed_pairs="3")):
            with self.assertRaises(ValueError):
                review.settings_report([dict(row, **update) for row in active], quick=True)

    def test_missed_confirmation_or_different_source_excludes_both(self):
        for field, value in (("confirmed_pairs", "3"), ("visible_returns", "3"), ("preview", "opaque black overlay"),
                             ("connection", "preconnected"), ("emulator", "other"), ("harness", "other"),
                             ("divisor", "8"),
                             ("dismissals", "Exit/Back/Exit/Back"), ("repeat_median_ms", "2")):
            with self.subTest(field=field), self.assertRaises(ValueError):
                review.settings_report([self.rows[0], {**self.rows[1], field: value}], quick=True)

    def test_unknown_keys_and_zero_divisor_rejected_for_both_arms(self):
        for changes in (dict(divisor="0"), dict(dismissals="Exit/Back/Exit"), dict(dismissals="Home/Back/Exit/Back")):
            with self.assertRaises(ValueError):
                review.settings_report([dict(row, **changes) for row in self.rows[:2]], quick=True)


class ControlsTests(unittest.TestCase):
    def setUp(self):
        sample = review.SAMPLE.with_name("controls.csv")
        self.rows = list(review.read_rows(sample, review.CONTROLS))
        self.index = {row["variant"]: row for row in self.rows}

    def test_one_independent_comparison_per_change(self):
        report = review.controls_report(reversed(self.rows))
        self.assertEqual(report, review.controls_report(self.rows))
        self.assertIn("Matching menu frames", report)
        self.assertIn("13 inputs and three video returns", report)
        self.assertRegex(report, r"Control\s+69/1\s+88/0\s+10\s+init\s+2")
        self.assertRegex(report, r"Storage launcher\s+70/0\s+90/0\s+0\s+init\s+2")
        for name in ("panel", "wait", "startup"):
            subset = review.controls_report(self.rows, name)
            self.assertIn("Control", subset)
            self.assertIn(review.CHANGES[name], subset)
            for other in set(review.CHANGES) - {name}:
                self.assertNotIn(review.CHANGES[other], subset)

    def test_launcher_comparison_keeps_the_starting_system_and_direct_reads_separate(self):
        fields = dict(baseline="Settings installed", direct_reads="493", direct_missed="1",
                      absent_reads="0", duplicate_reads="0", daemon_identities="1", launcher_identities="1")
        stock = dict(self.index["stock"], **fields)
        wait = dict(self.index["wait"], **fields)
        report = review.controls_report([stock, wait])
        self.assertIn("Settings installed", report)
        self.assertIn("stock 493/1", report)
        self.assertNotIn("One storage child", review.controls_report(self.rows))
        for bad in (dict(wait, baseline="original"), dict(wait, baseline=""),
                    self.index["wait"], dict(self.index["wait"], baseline=fields["baseline"]),
                    {k: v for k, v in wait.items() if k != "direct_reads"}):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                review.controls_report([stock, bad])

    def test_controls_after_both_installs(self):
        path = review.SAMPLE.with_name("storage-controls.csv")
        waiting = next(row for row in review.read_rows(path, review.CONTROLS) if row["variant"] == "wait")
        reference = dict(waiting, baseline=review.INSTALLED, variant="stock")
        experiment = dict(reference, variant="period")
        for arm, label in review.CONTROL_EXPERIMENTS.items():
            trial = dict(experiment, variant=arm)
            self.assertIn(label, review.controls_report([reference, trial]))
            with self.assertRaises(ValueError):
                review.controls_report([self.index["stock"], dict(self.index["stock"], variant=arm)])
        for failure in (dict(experiment, variant="wait"), dict(experiment, variant="panel"),
                        dict(experiment, sleep_children="1", sleep_samples="3"),
                        dict(experiment, child_ticks="5"), dict(experiment, owner="logwrapper"),
                        dict(experiment, baseline="Older run"),
                        {k:v for k,v in experiment.items() if k not in review.SUPERVISION}):
            with self.subTest(failure=failure), self.assertRaises(ValueError):
                review.controls_report([reference, failure])
        changed = dict(reference, variant="startup", owner="logwrapper", exited="1")
        self.assertIn("SmartCast startup", review.controls_report([changed, reference]))

    def test_verified_settings_baseline_has_its_own_control_and_candidate(self):
        path = review.SAMPLE.with_name("storage-controls.csv")
        pair = list(review.read_rows(path, review.CONTROLS))
        self.assertEqual([row["variant"] for row in pair], ["stock", "wait"])
        report = review.controls_report(pair, "wait")
        self.assertIn("One-step Settings and prior System menu edits", report)
        self.assertIn("stock 493/1, wait 473/0", report)
        self.assertRegex(report, r"Control\s+68/0\s+88/0\s+10\s+init\s+2")
        self.assertRegex(report, r"Storage launcher\s+61/0\s+84/0\s+0\s+init\s+2")
        for index in (0, 1):
            mixed = pair.copy()
            mixed[index] = self.index[pair[index]["variant"]]
            with self.subTest(index=index), self.assertRaises(ValueError):
                review.controls_report(mixed, "wait")

    def test_missing_or_replaced_storage_child_fails_even_if_final_frames_match(self):
        fields = dict(direct_reads="493", direct_missed="1", absent_reads="0", duplicate_reads="0",
                      daemon_identities="1", launcher_identities="1")
        pair = [dict(self.index[k], **fields) for k in ("stock", "wait")]
        for key, value in (("absent_reads", "1"), ("duplicate_reads", "1"), ("daemon_identities", "2"),
                           ("launcher_identities", "2"), ("direct_missed", "-1"), ("direct_reads", "1")):
            for index in (0, 1):
                rows = pair[:]
                rows[index] = dict(pair[index], **{key: value})
                with self.subTest(key=key, index=index), self.assertRaises(ValueError):
                    review.controls_report(rows)

    def test_require_one_reference_and_distinct_validated_trials(self):
        for rows in ([], [self.index["stock"]], [self.index["panel"]], self.rows * 2,
                     [*self.rows, dict(self.index["panel"], variant="timer")]):
            with self.assertRaises(ValueError):
                review.controls_report(rows)
        with self.assertRaises(ValueError):
            review.controls_report([self.index["stock"], self.index["panel"]], "wait")

    def test_reject_incomplete_input_or_supervision_checks(self):
        for field, bad in (
            ("port", "HDMI-5"), ("connection", "startup"), ("harness", "different"), ("keys", "12"),
            ("menu_frames", "a" * 64), ("volume", "3/4/4/5/4"), ("volume", "3/4/4m/5/3"), ("returns", "2"),
            ("watchdog", "no"), ("stable_services", ""), ("startup_reads", "1"), ("samples", "49"),
            ("seconds", "119.999"), ("max_gap", "8"), ("max_gap", "0.01"),
            ("owner", "logwrapper"), ("exited", "1"),
            ("sleep_children", "0"), ("sleep_samples", "999"), ("launcher_ms", "-1"), ("child_ticks", ""),
        ):
            with self.subTest(field=field), self.assertRaises(ValueError):
                review.controls_report([self.index["stock"], dict(self.index["panel"], **{field: bad})])

    def test_wait_and_startup_have_different_expected_effects(self):
        for variant, changes in (("wait", dict(child_ticks="1")), ("startup", dict(exited="2")),
                                 ("wait", dict(sleep_children="1", sleep_samples="2")),
                                 ("startup", dict(owner="init"))):
            with self.subTest(variant=variant, changes=changes), self.assertRaises(ValueError):
                review.controls_report([self.index["stock"], dict(self.index[variant], **changes)])


class SessionTests(unittest.TestCase):
    def setUp(self):
        path = review.SAMPLE.with_name("storage-sessions.csv")
        self.rows = list(review.read_rows(path, review.SESSIONS))

    def test_matched_sessions_in_either_order(self):
        result = review.sessions_report(self.rows)
        self.assertEqual(result, review.sessions_report(reversed(self.rows)))
        self.assertIn("saved once, read twice", result)
        self.assertIn("Standby confirmed in the emulator", result)
        for row in self.rows:
            self.assertIn(f"{row['session_reads']}/{row['session_missed']}", result)
            self.assertIn(" / ".join(row[k] for k in ("press", "request", "off")), result)

    def test_require_a_distinct_qualified_pair(self):
        for bad in ([], self.rows[:1], self.rows*2, self.rows[1:]*2):
            with self.assertRaises(ValueError):
                review.sessions_report(bad)
        for key in review.SESSION_SETUP:
            with self.subTest(key=key), self.assertRaises(ValueError):
                review.sessions_report([self.rows[0], dict(self.rows[1], **{key: "different"})])

    def test_reject_lost_worker_failed_read_or_unrequested_shutdown(self):
        for field, value in (("writes", "0"), ("writes", "2"), ("matches", "1"), ("closed", "1"),
                             ("workers", "0/1/0/1/0"), ("workers", "0/1/0/2/2"), ("offline", "no"),
                             ("session_reads", "4"), ("session_missed", "-1"), ("healthy", "no"),
                             ("watchdog_requests", "1"), ("power_cycles", "2"), ("launcher_identities", "2"),
                             ("absent_reads", "1"), ("duplicate_reads", "1"), ("daemon_identities", "2"),
                             *[(key, "0") for key in review.SESSION_EVENTS]):
            for index in range(2):
                pair = self.rows.copy()
                pair[index] = dict(pair[index], **{field: value})
                with self.subTest(field=field, index=index, value=value), self.assertRaises(ValueError):
                    review.sessions_report(pair)
        for first, second in zip(review.SESSION_EVENTS, review.SESSION_EVENTS[1:]):
            with self.subTest(first=first, second=second), self.assertRaises(ValueError):
                review.sessions_report([self.rows[0], dict(self.rows[1], **{second: self.rows[1][first]})])


class RollbackTests(unittest.TestCase):
    def setUp(self):
        sample = review.SAMPLE.with_name("rollback.csv")
        self.rows = list(review.read_rows(sample, review.ROLLBACK))

    def test_normal_and_interrupted_per_candidate(self):
        result = review.rollback_report(reversed(self.rows))
        self.assertEqual(result.count("pass"), 8)
        self.assertNotIn("HOLD", result)
        self.assertIn("Physical recovery remains unverified", result)
        one = review.rollback_report(self.rows, "panel")
        self.assertIn("4 / 608", one)
        self.assertNotIn("Storage launcher", one)

    def test_missing_case_or_failed_step_never_looks_like_success(self):
        self.assertIn("HOLD", review.rollback_report(self.rows[1:], "panel"))
        for key in ("kept_saved_services", "restored_system", "restored_card"):
            for value in ("", "no"):
                rows = [{**self.rows[0], key: value}, *self.rows[1:]]
                self.assertIn("HOLD", review.rollback_report(rows, "panel"))
                self.assertNotIn("HOLD", review.rollback_report(rows, "wait"))

    def test_combination_size_mismatch_and_ambiguous_record_rejected(self):
        for changes in (dict(candidate="panel+wait"), dict(candidate="other"), dict(file_bytes="600"),
                        dict(changed_positions="0"), dict(changed_positions="701"), dict(condition="interrupt"),
                        dict(restored_card="unknown")):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                review.rollback_report([{**self.rows[0], **changes}, *self.rows[1:]])
        with self.assertRaises(ValueError):
            review.rollback_report([])


def process(**changes):
    base = dict(group="TV, interface", process="menu", count="1", matched_all_samples="1",
                self_ticks="80", reaped_child_ticks="20", pss_before_kib="20",
                private_before_kib="9", pss_after_kib="25", private_after_kib="11")
    return {**base, **changes}


class RuntimeTests(unittest.TestCase):
    def test_resident_coverage_and_optional_subset(self):
        rows = list(review.read_rows(review.SAMPLE.with_name("m60-residents.csv"), review.RUNTIME))
        optional = list(review.read_rows(review.SAMPLE.with_name("m60-costs.csv"), review.RUNTIME))
        subset = [r for r in rows if r["group"] == "Resident services"]
        self.assertEqual(subset, optional)
        self.assertEqual(sum(int(r["count"]) for r in subset), 7)
        self.assertEqual(sum(int(r["self_ticks"]) for r in subset), 45)
        self.assertEqual(sum(int(r["private_after_kib"]) for r in subset), 2668)
        self.assertEqual(sum(int(r["self_ticks"]) for r in rows if r["self_ticks"]), 5763)
        self.assertEqual(sum(int(r["reaped_child_ticks"]) for r in rows if r["reaped_child_ticks"]), 314)
        report = review.runtime_report(rows, 242597)
        self.assertIn("66/67 identities matched", report)
        self.assertIn("220,309 KiB (+80 KiB)", report)
        self.assertIn("184,824 KiB (+80 KiB)", report)
        self.assertEqual([r["process"] for r in rows if not r["self_ticks"]], ["Changing child"])

    def test_only_self_ticks_determine_rank_and_pss_is_not_private_plus_pss(self):
        other = process(group="Background", self_ticks="20", reaped_child_ticks="100")
        report = review.runtime_report([other, process()], 4000)
        self.assertIn("2/2 identities", report)
        self.assertIn("50 KiB (+10 KiB)", report)
        self.assertIn("22 KiB (+4 KiB)", report)
        self.assertIn("2.000%    0.500%", report)
        self.assertLess(report.index("TV, interface"), report.index("Background"))

    def test_changed_identity_is_not_zero(self):
        missing = process(group="Replacement", matched_all_samples="0", self_ticks="", reaped_child_ticks="")
        report = review.runtime_report([missing, process(self_ticks="0")], 400)
        self.assertIn("1/2 identities", report)
        self.assertIn("0.000%", report)
        self.assertIn("-         -", report)
        self.assertLess(report.index("TV, interface"), report.index("Replacement"))

    def test_bad_or_missing_denominator_and_duplicate(self):
        for rows, ticks in (([process()], 0), ([process()], -1), ([process()], 10),
                            ([process(), process()], 4000), ([], 4000)):
            with self.assertRaises(ValueError):
                review.runtime_report(rows, ticks)

    def test_only_direct_cpu_is_limited_by_the_interval(self):
        with self.assertRaises(ValueError):
            review.runtime_report([process(), process(process="other")], 150)
        result = review.runtime_report([process(reaped_child_ticks="120")], 100)
        self.assertIn("120.000%", result)

    def test_invalid_samples(self):
        for changes in (dict(matched_all_samples="0"), dict(matched_all_samples="2"),
                        dict(self_ticks=""), dict(reaped_child_ticks=""), dict(count="0"),
                        dict(pss_after_kib="-3"), dict(private_after_kib="3.1"),
                        dict(process="embedded\nline"), dict(process="\033[33m")):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                review.runtime_report([process(**changes)], 4000)


class CommandTests(unittest.TestCase):
    def run_tool(self, *args):
        stdout, stderr = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
            code = review.main(list(args))
        return code, stdout.getvalue(), stderr.getvalue()

    def test_single_change_reports_use_the_bundled_evidence(self):
        code, report, error = self.run_tool("rollback", "--candidate", "startup")
        self.assertEqual((code, error), (0, ""))
        self.assertIn("86 / 1,097", report)
        self.assertNotIn("Storage launcher", report)
        code, report, error = self.run_tool("quick", "--comparison", "empty rapid")
        self.assertEqual((code, error), (0, ""))
        self.assertIn("+74 ms", report)
        code, report, error = self.run_tool("controls", "--candidate", "wait")
        self.assertEqual((code, error), (0, ""))
        self.assertIn("Storage launcher", report)
        self.assertNotIn("SmartCast startup", report)
        code, report, error = self.run_tool("sessions")
        self.assertEqual((code, error), (0, ""))
        self.assertIn("closed both sessions", report)

    def test_synthetic_process_example(self):
        path = review.SAMPLE.with_name("processes.csv")
        code, report, error = self.run_tool("runtime", str(path), "--total-ticks", "4000")
        self.assertEqual((code, error), (0, ""))
        self.assertIn("4/5 identities", report)
        self.assertIn("462 KiB (+16 KiB)", report)
        self.assertIn("254 KiB (+10 KiB)", report)
        self.assertRegex(report, r"128\s+-2\s+80\s+worker")
        self.assertLess(report.index("menu (1)"), report.index("worker (2)"))
        self.assertIn("-         -", report)

    def test_read_only_csv_with_quoted_label(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "summary.csv"
            with path.open("w", encoding="utf-8", newline="") as stream:
                writer = csv.DictWriter(stream, fieldnames=review.RUNTIME)
                writer.writeheader()
                writer.writerow(process())
            original = path.read_bytes()
            code, report, error = self.run_tool("runtime", str(path), "--total-ticks", "4000")
            self.assertEqual((code, error), (0, ""))
            self.assertIn("TV, interface", report)
            self.assertEqual(path.read_bytes(), original)
            self.assertEqual(list(path.parent.iterdir()), [path])

    def test_reordered_columns_and_extra_counters(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "summary.csv"
            columns = ["bg_calls", *reversed(review.SETTINGS)]
            with path.open("w", encoding="utf-8", newline="") as stream:
                writer = csv.DictWriter(stream, fieldnames=columns)
                writer.writeheader()
                writer.writerows({k: row[k] for k in review.SETTINGS}
                                 for row in review.read_rows(review.SAMPLE, review.SETTINGS))
            code, result, _ = self.run_tool("settings", str(path), "--comparison", "video5 current")
            self.assertEqual(code, 0)
            self.assertIn("HOLD", result)
            self.assertNotIn("HDMI-1", result)
            path.write_text(",".join([*columns, "port"]) + "\n")
            with self.assertRaises(ValueError):
                list(review.read_rows(path, review.SETTINGS))

    def test_no_partial_output_on_invalid_input(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "input.csv"
            for data in ("unrecognized\n", ",".join(review.SETTINGS) + "\n",
                         review.SAMPLE.read_text() + "extra,columns\n", '"open quote\n'):
                path.write_text(data)
                code, report, error = self.run_tool("settings", str(path))
                self.assertEqual((code, report), (2, ""))
                self.assertIn("Cannot review measurements", error)
            self.assertEqual(self.run_tool("settings", directory)[0], 2)


if __name__ == "__main__":
    unittest.main()
