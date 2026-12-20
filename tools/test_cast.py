# SPDX-License-Identifier: GPL-2.0-or-later
"""Check form validation with synthetic records, without a sender or receiver."""

from pathlib import Path
import tomllib
import unittest

from check_cast import RECEIVER, SENDER, blockers


class CastReport(unittest.TestCase):
    def setUp(self):
        sender = dict.fromkeys(SENDER, True)
        sender.update(version="test", format="test", result="pass", evidence="synthetic test")
        self.report = dict.fromkeys(RECEIVER, True)
        self.report.update(model="M60-D1", environment="physical", build_id="a", supported_receiver="test",
                           sender=[dict(sender, app="One"), dict(sender, app="Two")])

    def test_blank_template_blocks_release(self):
        path = Path(__file__).with_name("cast-report.toml")
        with path.open("rb") as stream:
            blank = tomllib.load(stream)
        self.assertTrue(list(blockers(blank, "a")))
        self.assertTrue(set(RECEIVER) <= blank.keys())
        self.assertTrue(set(SENDER) <= blank["sender"][0].keys())

    def test_build_and_physical_receiver_are_required(self):
        self.assertEqual(list(blockers(self.report, "a")), [])
        self.assertTrue(list(blockers(self.report, "b")))
        for key, value in dict(environment="emulator", supported_receiver="", built_in=1,
                               independent_of_lumo_remote_and_jellyfin=False).items():
            self.assertTrue(list(blockers({**self.report, key: value}, "a")))

    def test_sender_identity_and_completeness(self):
        for sender in ([], [{}], None, [1]):
            self.assertTrue(list(blockers(dict(self.report, sender=sender), "a")))
        self.report["sender"][1]["app"] = " ONE "
        self.assertTrue(list(blockers(self.report, "a")))

    def test_no_skipped_or_failed_controls(self):
        for field in SENDER:
            with self.subTest(field=field):
                self.report["sender"][1][field] = False
                self.assertTrue(list(blockers(self.report, "a")))
                self.report["sender"][1][field] = True

    def test_failed_result_or_missing_evidence_blocks_release(self):
        for field, value in [("result", "fail"), ("result", True), ("result", ""), ("evidence", " ")]:
            with self.subTest(field=field, value=value):
                sender = self.report["sender"][1]
                prior, sender[field] = sender[field], value
                self.assertTrue(list(blockers(self.report, "a")))
                sender[field] = prior


if __name__ == "__main__":
    unittest.main()
