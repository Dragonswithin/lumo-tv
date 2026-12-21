#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-or-later
"""Aggregate-only checks for the emulator idle report."""
import csv
import io
import unittest

import m60_manager_idle as idle


def example():
    return [[run, role, 40000, 4, 11, 2, 1, 1250, 100, 140, 128, 100, 88]
            for run, roles in idle.ROLES.items() for role in roles]


def parse(rows):
    stream = io.StringIO()
    writer = csv.writer(stream)
    writer.writerow(idle.HEADER)
    writer.writerows(rows)
    stream.seek(0)
    return idle.read(stream)


class ManagerIdle(unittest.TestCase):
    def test_bridge_is_charged_once_and_web_servers_are_separate(self):
        entries = example()
        entries[-1][7] = 9000
        rows = parse(reversed(entries))
        self.assertEqual(idle.summarize(rows["stock"]).cpu_us, 1250)
        result = idle.summarize(rows["lumo"])
        self.assertEqual(result.seconds, 10)
        self.assertEqual(result.cpu_us, 2500)
        self.assertEqual(result.voluntary, 200)
        self.assertEqual(result.pss_after_kib, 256)
        self.assertEqual(result.private_before_kib, 200)
        self.assertEqual((result.continuous, result.other), (4, 2))

    def test_partial_or_duplicate_group(self):
        rows = example()
        for i in range(len(rows)):
            with self.assertRaises(ValueError):
                parse(rows[:i] + rows[i+1:])
            with self.assertRaises(ValueError):
                parse(rows + [rows[i]])

    def test_invalid_measurements(self):
        for col, value in [(0, "tv"), (1, "unrelated"), (2, 40001), (3, 1), (4, 10),
                           (5, 0), (6, -1), (7, 40000001), (8, "1.5"), (9, 99), (10, 87),
                           (11, 141), (12, 129)]:
            rows = example()
            rows[0][col] = value
            with self.subTest(col=col), self.assertRaises(ValueError):
                parse(rows)
        rows = example()
        rows[-1][5] = 1
        with self.assertRaises(ValueError):
            parse(rows)

    def test_guest_example(self):
        with idle.EXAMPLE.open(encoding="ascii", newline="") as stream:
            rows = idle.read(stream)
        for run in idle.ROLES:
            total = idle.summarize(rows[run])
            self.assertGreater(total.pss_after_kib, 0)
            self.assertGreaterEqual(total.cpu_us, rows[run]["manager"].cpu_us)


if __name__ == "__main__":
    unittest.main()
