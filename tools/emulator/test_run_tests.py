"""Unit tests for run_tests.py's header handling: python tools/emulator/test_run_tests.py"""

import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import run_tests  # noqa: E402


class BiosModes(unittest.TestCase):
    def test_modes(self):
        self.assertEqual(run_tests.bios_modes({}), ["own"])
        self.assertEqual(run_tests.bios_modes({"bios": "openbios"}), ["openbios"])
        self.assertEqual(run_tests.bios_modes({"bios": "both"}), ["own", "openbios"])
        self.assertEqual(run_tests.bios_modes({"bios": "sh2 bios.s saturn/bios.bin"}), ["own"])

    def test_an_unknown_word_is_an_error_not_a_crash(self):
        with self.assertRaises(ValueError) as e:
            run_tests.bios_modes({"bios": "openbois"})
        self.assertIn("openbois", str(e.exception))


if __name__ == "__main__":
    unittest.main()
