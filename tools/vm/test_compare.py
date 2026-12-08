"""Unit tests for compare.py's parsing, loop folding and audio correlation: python tools/vm/test_compare.py"""

import math
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import compare  # noqa: E402


class Parsing(unittest.TestCase):
    def test_mame_trace_with_cycle_prefixes(self):
        lines = ["1234", "80010000: addiu     $t0,$zero,$5", "1240 80010004: nop", "junk", "8001000C: j $80010000"]
        self.assertEqual(compare.parse_mame_trace(lines), [(1234, 0x80010000), (1240, 0x80010004), (None, 0x8001000C)])

    def test_vm_trace(self):
        self.assertEqual(compare.parse_vm_trace(["17 80010000", "", "25 80010004"]), [(17, 0x80010000), (25, 0x80010004)])


class Alignment(unittest.TestCase):
    def test_mame_misses_the_entry(self):
        vm = [(17, 0x80010000), (25, 0x80010004), (26, 0x80010008)]
        self.assertEqual(compare.align(vm, [(3085, 0x80010004), (3086, 0x80010008)]), vm[1:])

    def test_traces_that_start_together_are_kept(self):
        vm = [(17, 0x80010000), (25, 0x80010004)]
        self.assertEqual(compare.align(vm, [(3084, 0x80010000), (3085, 0x80010004)]), vm)


    def test_nothing_is_dropped_when_mame_does_not_start_with_the_second(self):
        vm = [(17, 0x80010000), (25, 0x80010004)]
        self.assertEqual(compare.align(vm, [(3085, 0x80010008), (3086, 0x8001000C)]), vm)


class Exceptions(unittest.TestCase):
    def test_an_instruction_an_exception_replaces_is_dropped(self):
        mame = [(1, 0x8001007C), (2, 0x80010080), (3, 0x8001007C), (4, 0x80000080), (5, 0x80000084)]
        self.assertEqual(compare.drop_replaced(mame), mame[:2] + mame[3:])

    def test_the_rom_vector_too(self):
        mame = [(1, 0x8001001C), (2, 0x80010020), (3, 0xBFC00180)]
        self.assertEqual(compare.drop_replaced(mame), [mame[0], mame[2]])


    def test_a_vector_first_is_kept(self):
        mame = [(1, 0x80000080), (2, 0x80000084)]
        self.assertEqual(compare.drop_replaced(mame), mame)

    def test_a_vector_last_drops_only_the_one_before(self):
        mame = [(1, 0x80010000), (2, 0x80010004), (3, 0x80000080)]
        self.assertEqual(compare.drop_replaced(mame), [mame[0], mame[2]])


class Folding(unittest.TestCase):
    def test_a_repeated_block_is_kept_once(self):
        pcs = [1, 2, 3, 2, 3, 2, 3, 4]
        self.assertEqual(compare.collapse(pcs), [1, 2, 3, 4])

    def test_a_one_instruction_loop(self):
        self.assertEqual(compare.collapse([5, 9, 9, 9, 9, 6]), [5, 9, 6])

    def test_loops_of_different_lengths_match_after_folding(self):
        mame = [1, 2, 3] + [4, 5] * 100 + [6]
        ours = [1, 2, 3] + [4, 5] * 97 + [6]
        self.assertEqual(compare.collapse(mame), compare.collapse(ours))

    def test_long_blocks_are_not_folded(self):
        pcs = list(range(10)) * 2
        self.assertEqual(compare.collapse(pcs), pcs)


class FirstDifference(unittest.TestCase):
    def test_reports_the_index(self):
        self.assertEqual(compare.first_difference([1, 2, 3], [1, 2, 4]), 2)
        self.assertIsNone(compare.first_difference([1, 2], [1, 2, 3]))

    def test_a_trace_that_ends_partway_round_a_loop(self):
        ended = [1, 4, 5, 6, 4, 5]    # [4, 5, 6] folded, then 4, 5 again
        went_on = [1, 4, 5, 6, 7, 8]
        k = compare.first_difference(ended, went_on)
        self.assertEqual(k, 4)
        self.assertTrue(compare.ends_mid_loop(ended, k))
        self.assertFalse(compare.ends_mid_loop(went_on, k))

    def test_a_different_path_is_not_a_loop(self):
        self.assertFalse(compare.ends_mid_loop([1, 2, 3, 9], 3))

    def test_a_tail_longer_than_a_block_is_not_a_loop(self):
        pcs = list(range(9)) * 2
        self.assertFalse(compare.ends_mid_loop(pcs, 9))

    def test_a_tail_that_does_not_start_the_block_is_not_a_loop(self):
        self.assertFalse(compare.ends_mid_loop([1, 4, 5, 6, 5, 4], 4))


class Drift(unittest.TestCase):
    def test_an_empty_trace(self):
        self.assertEqual(compare.drift([], [(1, 0x80010004)]), ["no cycles to compare: necro-vm's trace is empty"])


class Correlation(unittest.TestCase):
    # a sine with a period of 100 samples; lags are kept under half of it, where an inverted copy
    # would match again
    SINE = [round(10000 * math.sin(2 * math.pi * k / 100)) for k in range(1000)]

    def test_the_same_wave(self):
        c, lag = compare.correlation(self.SINE, self.SINE, max_lag=40)
        self.assertAlmostEqual(c, 1.0)
        self.assertEqual(lag, 0)

    def test_a_shifted_wave_at_its_shift(self):
        late = [0] * 12 + self.SINE[:-12]
        c, lag = compare.correlation(self.SINE, late, max_lag=40)
        self.assertAlmostEqual(c, 1.0)
        self.assertEqual(lag, 12)
        c, lag = compare.correlation(late, self.SINE, max_lag=40)
        self.assertAlmostEqual(c, 1.0)
        self.assertEqual(lag, -12)

    def test_an_inverted_wave(self):
        c, lag = compare.correlation(self.SINE, [-x for x in self.SINE], max_lag=40)
        self.assertAlmostEqual(c, -1.0)
        self.assertEqual(lag, 0)

    def test_silence_correlates_with_nothing(self):
        self.assertEqual(compare.correlation([0] * 100, self.SINE[:100]), (0.0, 0))


if __name__ == "__main__":
    unittest.main()
