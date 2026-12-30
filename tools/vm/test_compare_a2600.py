"""Unit tests for compare_a2600.py (compare.py --target atari2600): python tools/vm/test_compare_a2600.py"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import compare_a2600  # noqa: E402
import compare  # noqa: E402


class Ram(unittest.TestCase):
    def test_finished_needs_a5_first(self):
        self.assertTrue(compare_a2600.a2600_finished(bytes([0xA5, 0])))
        self.assertFalse(compare_a2600.a2600_finished(bytes([0x00, 0xA5])))
        self.assertFalse(compare_a2600.a2600_finished(b""))

    def test_report_gives_addresses_and_both_values(self):
        vm, mame = bytes([0, 1, 2]), bytes([0, 9, 2])
        self.assertEqual(compare_a2600.a2600_report(vm, mame, [1]), ["  81 01/09"])

    def test_known_differences_name_programs_and_counts(self):
        for program, ranges, count, why in compare_a2600.KNOWN_A2600_MAME_DIFFERENCES:
            self.assertTrue(os.path.exists(os.path.join(compare.ROOT, "tests/vm/atari2600", program)), program)
            self.assertTrue(all(0 <= s < e <= 0x80 for s, e in ranges) and count > 0 and why)


class Align(unittest.TestCase):
    def test_finds_the_offset_of_a_cropped_frame(self):
        bg, fg = (0, 0, 0), (255, 255, 255)
        ours = [[fg if (x, y) in ((3, 4), (4, 5), (10, 7), (12, 9), (13, 9)) else bg for x in range(16)] for y in range(12)]
        # MAME's: 2 more pixels to the left, starting 3 lines later
        theirs = [[bg] * 2 + row + [bg] * 2 for row in ours[3:]] + [[bg] * 20] * 3
        a, b, dx, dy = compare_a2600.align(ours, theirs)
        self.assertEqual((dx, dy), (2, -3))
        self.assertEqual(a, b)


if __name__ == "__main__":
    unittest.main()
