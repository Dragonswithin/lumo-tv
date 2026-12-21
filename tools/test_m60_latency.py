# SPDX-License-Identifier: GPL-2.0-or-later
"""Saved and synthetic checks of the independent camera and PC clocks."""
from copy import deepcopy
import json
from pathlib import Path
import unittest

import m60_latency as lab
import m60_menu_pair as pair


def capture(frames=(23, 23, 23, 23, 23)):
    """The PC asks for Menu exactly 450 ms after the first sensor sample."""
    result = {"clock": "REALTIME", "sensor_ns": [round(i*1e9/30) for i in range(105)],
              "progress": [[float(i >= hit) for hit in frames] for i in range(105)]}
    for group, start in (("before", -2100), ("after", 3150)):
        result[group] = []
        for delay, offset in ((7, 17), (16, 7), (14, 15), (11, 12)):
            result[group].append([v*lab.MS for v in (start-delay, start+450, start+offset)])
            start += 80
    return result


class TestMenuPair(unittest.TestCase):
    def setUp(self):
        self.data = json.loads(pair.SAMPLE.read_bytes())

    def test_matching_real_captures(self):
        result = pair.compare(self.data)
        for run, estimate, frame in zip(self.data["runs"], (result.fresh, result.connected), (28, 19)):
            raw = run["capture"]
            self.assertEqual(estimate.crossings, (frame,) * 5)
            self.assertTrue(all(max(row) < .35 for row in raw["progress"][:frame]))
            self.assertTrue(all(.50 <= x < .65 for x in raw["progress"][frame]))
            self.assertTrue(all(min(row) >= .65 for row in raw["progress"][frame + 1:]))
            probes = raw["before"] + raw["after"]
            first = max(phone - end for _, phone, end in probes) - lab.SLACK
            last = min(phone - start for start, phone, _ in probes) + lab.SLACK
            for i, interval in ((frame, estimate.halfway_ms), (frame - 1, estimate.previous_ms)):
                stamp = raw["sensor_ns"][i]
                self.assertEqual(interval, ((stamp - last) / lab.MS, (stamp - first) / lab.MS))
        for bounds, expected in ((result.sample_difference, (236.855992, 336.066599)),
                                 (result.transition_difference, (203.43068, 369.283474))):
            for actual, wanted in zip(bounds, expected):
                self.assertAlmostEqual(actual, wanted)
        text = pair.report(self.data)
        for span in ("120 to 168 ms", "404 to 457 ms", "236 to 337 ms", "203 to 370 ms"):
            self.assertIn(span, text)
        self.data["runs"].reverse()
        self.assertEqual(result, pair.compare(self.data))

    def test_intervals_are_signed_and_can_overlap(self):
        before = pair.compare(self.data)
        for run in self.data["runs"]:
            run["client"] = "fresh" if run["client"] == "connected" else "connected"
        self.assertEqual(pair.compare(self.data).sample_difference, tuple(-x for x in before.sample_difference[::-1]))
        same = pair.Pair(before.fresh, before.fresh)
        self.assertLess(same.transition_difference[0], 0)
        self.assertGreater(same.transition_difference[1], 0)

    def test_pair_viewer_matches_both_captures(self):
        path = pair.SAMPLE.parents[1] / "docs/changes/menu-comparison.html"
        page = path.read_text(encoding="utf-8")
        marker = '<script type="application/json" id="pair">'
        self.assertEqual(page.count(marker), 1)
        self.assertEqual(json.loads(page.split(marker, 1)[1].split("</script>", 1)[0]), self.data)
        self.assertIn('data-cut="50" aria-pressed="true"', page)
        self.assertIn('id="between"', page)
        self.assertIn("236–337 ms", page)
        self.assertIn("203–370 ms", page)
        self.assertIn("default-src 'none'", page)
        self.assertNotIn("<script src=", page)

    def test_incomplete_pairs_are_rejected(self):
        for change in (dict(client="fresh"), dict(crop_xy=[236, 114]), dict(menu_ack=False), dict(exit_ack=False),
                       dict(preflight_frames=104), dict(preflight_frames=105.0),
                       dict(open_delta=8), dict(return_delta=16.52),
                       dict(return_delta=10), dict(return_delta=float("nan")), dict(open_delta=12, return_delta=6),
                       dict(capture=self.data["runs"][0]["capture"]), dict(extra="unreviewed")):
            with self.subTest(field=next(iter(change))), self.assertRaises(ValueError):
                raw = deepcopy(self.data)
                raw["runs"][1].update(change)
                pair.compare(raw)
        for change in (dict(signal="1080p60"), dict(runs=[]), dict(settings="original")):
            with self.assertRaises(ValueError):
                pair.compare(dict(self.data, **change))


class TestMenuLatency(unittest.TestCase):
    def test_physical_menu_timing(self):
        path = Path(__file__).resolve().parents[1]/"examples"/"m60-tv-menu.json"
        sample = json.loads(path.read_text(encoding="ascii"))
        timing = lab.estimate(sample)
        self.assertEqual(len(sample["progress"]), 105)
        self.assertEqual(timing.crossings, (34,)*5)
        for threshold in (.35, .50, .65):
            self.assertEqual(lab.crossings(sample["progress"], threshold), (34,)*5)
        # Independently check the extrema across both batches in integer ns.
        probes = sample["before"] + sample["after"]
        first = max(phone-end for start, phone, end in probes)-3_000_000
        last = min(phone-start for start, phone, end in probes)+3_000_000
        self.assertEqual((first,last), (504302564,559465749))
        for n, result in ((33, timing.previous_ms), (34, timing.halfway_ms)):
            t = sample["sensor_ns"][n]
            self.assertEqual(result, ((t-last)/1e6,(t-first)/1e6))
        self.assertTrue(all(max(v) < .35 for v in sample["progress"][:34]))
        self.assertTrue(all(min(v) >= .65 for v in sample["progress"][34:]))
        self.assertIn("573 to 630 ms", timing.describe())
        self.assertIn("540 to 596 ms", timing.describe())
        self.assertAlmostEqual(timing.uncertainty_ms, 55.163185)
        self.assertAlmostEqual(timing.largest_gap_ms, 33.558516)

    def test_interval(self):
        measured = lab.estimate(capture())
        self.assertEqual(measured.crossings, (23,) * 5)
        self.assertEqual(measured.uncertainty_ms, 20)
        self.assertAlmostEqual(measured.halfway_ms[0], 306.666667)
        self.assertAlmostEqual(measured.halfway_ms[1], 326.666667)
        self.assertIn("306 to 327 ms", measured.describe())
        self.assertLess(measured.previous_ms[1], measured.halfway_ms[0])

    def test_offline_viewer_matches_the_observation(self):
        root = Path(__file__).resolve().parents[1]
        page = (root/"docs/changes/menu-timing.html").read_text(encoding="utf-8")
        marker = '<script type="application/json" id="measurement">'
        self.assertEqual(page.count(marker), 1)
        observed = json.loads(page.split(marker, 1)[1].split("</script>", 1)[0])
        self.assertEqual(observed, json.loads((root/"examples/m60-tv-menu.json").read_bytes()))
        self.assertIn("573–630 ms", page)
        self.assertIn('data-frame="34" aria-pressed="true"', page)
        self.assertIn("default-src 'none'", page)
        self.assertNotIn("<script src=", page)

    def test_uses_last_strip(self):
        measured = lab.estimate(capture((19, 20, 22, 23, 23)))
        self.assertEqual(measured.halfway_ms, lab.estimate(capture()).halfway_ms)
        self.assertLess(min(measured.crossings), max(measured.crossings))

    def test_transport_asymmetry(self):
        sample = capture()
        # Asymmetric delivery affects the range, never replace it by half the round trip.
        for row in sample["before"]+sample["after"]:
            row[2] += 35*lab.MS
        first, last = lab.estimate(sample).halfway_ms
        self.assertLess(first, 317)
        self.assertGreater(last, 350)

    def test_rejections(self):
        original = capture()
        changes = [
            ("unknown clock", lambda r: r.update(clock="UNKNOWN")),
            ("extra metadata", lambda r: r.update(more=[])),
            ("paused", lambda r: r["after"].clear()),
            ("missing bracket", lambda r: r["before"][0].pop()),
            ("overlap", lambda r: r["before"].reverse()),
            ("wrong direction", lambda r: r["after"][0].__setitem__(1, -5)),
            ("slow", lambda r: r["after"][-1].__setitem__(2, 21*lab.SECOND)),
            ("clock jump", lambda r: [row.__setitem__(1, row[1]+100*lab.MS) for row in r["after"]]),
            ("clock unbounded", lambda r: r.update(before=[
                [x*lab.MS, (x+600)*lab.MS, (x+300)*lab.MS] for x in (-2000, -1500, -1000)])),
            ("duplicate time", lambda r: r["sensor_ns"].__setitem__(5, r["sensor_ns"][4])),
            ("gap", lambda r: r["sensor_ns"].__setitem__(8, r["sensor_ns"][7]+50*lab.MS)),
            ("too short", lambda r: r["sensor_ns"].pop()),
            ("no sensor", lambda r: r.update(sensor_ns=None)),
            ("bad first", lambda r: r["sensor_ns"].__setitem__(0, True)),
            ("no change", lambda r: r.update(progress=[[0]*5]*105)),
            ("uncertain", lambda r: r["progress"].__setitem__(slice(23,29), [[.56]*5]*6)),
            ("invalid value", lambda r: r["progress"][53].__setitem__(2, float("nan"))),
            ("short row", lambda r: r["progress"][70].pop()),
            ("wrong strips", lambda r: r["progress"].pop()),
            ("reversal", lambda r: r["progress"].__setitem__(40, [0]*5)),
            ("early movement", lambda r: r["progress"][5].__setitem__(1, .32)),
            ("pre-existing", lambda r: r.update(progress=capture((13,)*5)["progress"])),
            ("last frame", lambda r: r.update(progress=capture((102,)*5)["progress"])),
        ]
        for label, action in changes:
            with self.subTest(label=label):
                sample = deepcopy(original)
                action(sample)
                with self.assertRaises(ValueError):
                    lab.estimate(sample)


if __name__ == "__main__":
    unittest.main()
