# SPDX-License-Identifier: GPL-2.0-or-later
"""Check version selection and buffering without a network or FFmpeg."""

import unittest

from delivery import direct_play, payload


def edition(rate, *, signal="HDR10", audio="aac"):
    return {
        "Container": "mkv", "Bitrate": rate * 1_000_000, "SupportsDirectPlay": True,
        "MediaStreams": [{"Type": "Subtitle"}, {"Type": "Audio", "Codec": audio, "Channels": 2},
                         {"Type": "Video", "Codec": "hevc", "VideoRangeType": signal}],
    }


class DirectPlay(unittest.TestCase):
    def test_best_available_hdr_copy_regardless_of_order(self):
        small, large = edition(26), edition(62)
        for sources in [[large, small], [small, large]]:
            self.assertIs(direct_play(sources, 100, hdr=True), large)
            self.assertIs(direct_play(sources, 40, hdr=True), small)
            self.assertIsNone(direct_play(sources, 25, hdr=True))

    def test_keep_sdr_fallback_explicit(self):
        small = edition(26)
        self.assertIs(direct_play([small, edition(35, signal="SDR")], 40, hdr=True), small)
        self.assertIsNone(direct_play([small], 40, hdr=False))
        self.assertIsNone(direct_play([edition(35, signal="SDR")], 40, hdr=True))

    def test_direct_play_flag_does_not_imply_decodable_audio(self):
        sources = [edition(40), edition(25, audio="ac3")]
        self.assertIs(direct_play(sources, 40, hdr=True, audio="ac3"), sources[1])
        self.assertIsNone(direct_play(sources[:1], 40, hdr=True, audio="ac3"))

    def test_reject_missing_information_and_transcode_only_sources(self):
        for patch in [{"Bitrate": None}, {"Bitrate": 0}, {"SupportsDirectPlay": False}, {"MediaStreams": []}]:
            self.assertIsNone(direct_play([edition(25) | patch], 40, hdr=True))


class Payload(unittest.TestCase):
    def test_windows_are_one_second_without_double_counting_the_edge(self):
        packets = [(-1000, 500_000), (999_000, 750_000)]
        self.assertEqual(payload(packets, 8), (6, 0.5))

    def test_average_below_budget_can_still_require_a_buffer(self):
        # 24 Mbit total spread over 4 s, with a 16 Mbit opening burst.
        packets = [(4_000_000, 1_000_000), (0, 1_500_000), (0, 500_000)]
        self.assertEqual(payload(packets, 8), (16, 2))

    def test_longer_stream_accumulates_a_shortfall(self):
        packets = [(i * 1_000_000, 1_000_000) for i in range(8)]
        self.assertEqual(payload(packets, 4), (8, 9))
        self.assertEqual(payload(packets, 16), (8, 0.5))

    def test_reject_missing_data_and_invalid_budgets(self):
        for packets, rate in [([], 8), ([(0, 0)], 8), ([(0, 42)], 0)]:
            with self.assertRaises(ValueError):
                payload(packets, rate)


if __name__ == "__main__":
    unittest.main()
