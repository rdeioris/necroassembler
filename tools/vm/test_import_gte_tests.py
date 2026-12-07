"""Unit tests for import-gte-tests.py's parsing of ps1-tests' tests.c: python tools/vm/test_import_gte_tests.py"""

import importlib.util
import os
import struct
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("import_gte_tests", os.path.join(HERE, "import-gte-tests.py"))
gte = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gte)


def case(number, op, inputs, outputs, comment="GTE 1"):
    """One case laid out exactly as tests.c lays it out."""
    lines = ["{ // test %d" % number, '  .name = "test %d",' % number, "  .input = { // Input registers"]
    lines += ["    0x%08x, // r[%d]" % (v, k) for k, v in enumerate(inputs)]
    lines += ["  },", "  .opcode = 0x%08x, // %s" % (op, comment), "  .output = { // Expected output"]
    lines += ["    0x%08x, // r[%d]" % (v, k) for k, v in enumerate(outputs)]
    lines += ["  }", "},"]
    return "\n".join(lines)


def source(*cases, count=None):
    body = "\n".join(cases)
    n = len(cases) if count is None else count
    return "const struct test_t tests[] = {\n%s\n};\n\n\n#define TEST_COUNT %d\n" % (body, n)


IN = list(range(64))
OUT = [0xFFFF0000 | k for k in range(64)]


class Parsing(unittest.TestCase):
    def test_cases_in_order(self):
        text = source(case(1, 0xFFFFFFFF, IN, OUT, "No opcode"), case(2, 0x0009403F, OUT, IN, "GTE 63"))
        self.assertEqual(gte.parse(text), [(1, 0xFFFFFFFF, IN, OUT), (2, 0x0009403F, OUT, IN)])

    def test_windows_line_ends(self):
        text = source(case(1, 0x00014401, IN, OUT)).replace("\n", "\r\n")
        self.assertEqual(gte.parse(text), [(1, 0x00014401, IN, OUT)])

    def test_a_missing_register_is_an_error(self):
        with self.assertRaises(ValueError):
            gte.parse(source(case(1, 0x00014401, IN[:63], OUT)))

    def test_registers_out_of_order_are_an_error(self):
        text = source(case(1, 0x00014401, IN, OUT)).replace("// r[5]", "// r[6]", 1)
        with self.assertRaises(ValueError):
            gte.parse(text)

    def test_the_count_must_match(self):
        with self.assertRaises(ValueError):
            gte.parse(source(case(1, 0x00014401, IN, OUT), count=2))


class Encoding(unittest.TestCase):
    def test_layout(self):
        data = gte.encode([(1, 0x00014401, IN, OUT), (2, 0xFFFFFFFF, OUT, IN)])
        self.assertEqual(data[:4], b"GTE1")
        self.assertEqual(len(data), 8 + 2 * 129 * 4)
        words = struct.unpack("<%dI" % (len(data) // 4 - 1), data[4:])
        self.assertEqual(words[0], 2)
        self.assertEqual(words[1:4], (0x00014401, 0, 1))
        self.assertEqual(words[1 + 64 + 1], 0xFFFF0000)
        self.assertEqual(words[1 + 129], 0xFFFFFFFF)


if __name__ == "__main__":
    unittest.main()
