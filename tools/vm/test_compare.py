"""Unit tests for compare.py's parsing, loop folding and audio correlation: python tools/vm/test_compare.py"""

import contextlib
import io
import math
import os
import re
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


class GenesisAudio(unittest.TestCase):
    def test_a_recording_from_its_first_sound_with_its_constant_taken_away(self):
        # a constant 250 (MAME's silence), then a square about it
        x = [250] * 50 + [250 + 1000, 250 - 1000] * 20
        y = compare.from_first_sound(x)
        self.assertEqual(len(y), 40)
        self.assertEqual(y[:2], [1000, -1000])
        self.assertEqual(compare.from_first_sound([7] * 30), [])
        # a step to another constant first (BlastEm's), small beside the sound: not the sound
        x = [0] * 10 + [437] * 10 + [437 + 3000, 437 - 3000] * 20
        self.assertEqual(compare.from_first_sound(x)[:2], [3000, -3000])

    def test_blastems_raw_recording_at_48_khz_to_44_1(self):
        import array
        import tempfile
        frames = [(k, -k) for k in range(480)]   # 10 ms at 48 kHz, left k, right -k
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "a.raw")
            with open(p, "wb") as f:
                f.write(array.array("h", [v for fr in frames for v in fr]).tobytes())
            left = compare.raw_left(p)
            self.assertEqual(len(left), 441)
            self.assertEqual(left[:3], [0, 1, 2])
            self.assertEqual(left[-1], 440 * 48000 // 44100)
            self.assertEqual(len(compare.raw_left(p, seconds=0.005)), 220, "only as much as asked for")

    def test_the_two_references_audio_is_reported_and_never_fails(self):
        import random
        rng = random.Random(1)
        noise = [0] + [rng.choice([-8000, 8000]) for _ in range(4000)]     # one lag only
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            compare.report_genesis_audio([0] * 100 + noise, {"MAME": [251] * 30 + [251 + v // 2 for v in noise],
                                                             "BlastEm": []})
        text = out.getvalue()
        self.assertIn("MAME: 1.00 at lag 0", text)
        self.assertIn("level 0.50 of necro-vm's", text)
        self.assertIn("BlastEm: no audio", text)


class Genesis(unittest.TestCase):
    def test_mame_trace_with_six_digit_pcs(self):
        lines = ["1234", "000200: move.w  #$2700, sr", "1250 000204: nop", "junk"]
        self.assertEqual(compare.parse_genesis_mame_trace(lines), [(1234, 0x200), (1250, 0x204)])

    def test_blastem_trace_in_68000_clocks_at_each_instructions_end(self):
        # master clocks at the starts; the last instruction has no end and is dropped
        lines = ["> T 200 70", "T 204 182", "noise", "T 20A 294"]
        self.assertEqual(compare.parse_blastem_trace(lines), [(26, 0x200), (42, 0x204)])

    def test_blastem_cycles_wrap_at_32_bits(self):
        lines = ["T 200 2147483646", "T 202 -2147483641", "T 204 -2147483634"]
        start = 2147483646
        self.assertEqual(compare.parse_blastem_trace(lines),
                         [((start + 7) // 7, 0x200), ((start + 14) // 7, 0x202)])

    def test_words_swapped_and_compared(self):
        self.assertEqual(compare.swap_words(bytes([1, 2, 3, 4])), bytes([2, 1, 4, 3]))
        self.assertEqual(compare.word_differences(bytes([1, 2, 3, 4, 5, 6]), bytes([1, 2, 3, 0, 5, 6])), [2])

    def test_code_addresses_skip_data(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            with open(os.path.join(d, "a.s"), "w") as f:
                f.write("\n".join(["        dc.l    $00FFFE00, start", "start:  nop", "X equ 1",
                                    "        bra.s   start", ""]))
            listing = ["000000  00 FF FE 00 00 00 02 00  a.s:1", "000200  4E 71  a.s:2", "000202  60 FC  a.s:4 <- g.ghoul:7"]
            self.assertEqual(compare.code_addresses(listing, d), {0x200, 0x202})

    def test_a_ghoul_program_keeps_its_assembly_for_the_listing(self):
        self.assertEqual(compare.assembly_of("a/game.genesis.ghoul", "t"), ["--asm", os.path.join("t", "program.s")])
        self.assertEqual(compare.assembly_of("a/game.s", "t"), [])

    def test_blastem_script_has_a_breakpoint_a_pc_and_the_entry_once(self):
        template = "\n".join(["# comment", "@start", "S", "@each", "B {pc} {n}", "@entry", "E", "{clear}", "@stop",
                              "IF {limit}", "@save", "SAVE {out}", "@next", "N", "@end", "C", "@clear", "Z",
                              "@memory", "M {entry}", "{clear}", "F {frames}", ""])
        script = compare.blastem_script(template, [0x200, 0x204], 0x200, 1, 100, "o").splitlines()
        limit = compare.GENESIS_FRAME_MCLK - 100
        self.assertEqual(script, ["S", "B 200 0", "E", "Z", f"IF {limit}", "SAVE o", "N", "B 204 1",
                                  f"IF {limit}", "SAVE o", "N", "C"])
        self.assertEqual(compare.blastem_memory_script(template, 0x200, 3, "o").splitlines(), ["M 200", "Z", "F 3"])

    def test_rom_padded_to_a_power_of_two(self):
        self.assertEqual(len(compare.pad_rom(b"\0" * 1000)), 1 << 17)
        self.assertEqual(len(compare.pad_rom(b"\0" * ((1 << 17) + 1))), 1 << 18)
        self.assertEqual(compare.pad_rom(b"\0")[-1], 0xFF)

    def test_pictures_compare_colour_for_colour(self):
        black, red, mame_red = (0, 0, 0), (36, 0, 0), (52, 0, 0)
        ours = [[black, red, red, red], [black, black, red, black]]
        self.assertEqual(compare.compare_pictures(ours, [[black, mame_red, mame_red, mame_red],
                                                         [black, black, mame_red, black]])[0], 0)
        self.assertEqual(compare.compare_pictures(ours, [[black, mame_red, black, mame_red],
                                                         [black, black, mame_red, black]])[0], 1)
        # two of necro-vm's colours can't both be one of MAME's
        self.assertEqual(compare.compare_pictures([[red, red, black]], [[mame_red, mame_red, mame_red]])[0], 1)


class GenesisVerdicts(unittest.TestCase):
    def quiet(self, f, *args):
        with contextlib.redirect_stdout(io.StringIO()):
            return f(*args)

    def test_a_trace_difference_fails_a_test_program_only(self):
        self.assertTrue(self.quiet(compare.trace_ok, "MAME", "x.s", (True, None, None), True))
        self.assertFalse(self.quiet(compare.trace_ok, "MAME", "x.s", (False, 3, 0x200), True))
        self.assertTrue(self.quiet(compare.trace_ok, "MAME", "x.s", (False, 3, 0x200), False))

    def test_a_known_trace_difference_passes_where_its_entry_says(self):
        known = {("MAME", "known.s"): (40, 0x234, "why")}
        self.assertTrue(self.quiet(compare.trace_ok, "MAME", "known.s", (False, 40, 0x234), True, known))
        # later, at the same PC (a loop ran longer first), still the known difference
        self.assertTrue(self.quiet(compare.trace_ok, "MAME", "known.s", (False, 52, 0x234), True, known))

    def test_a_known_trace_difference_that_moves_fails(self):
        known = {("MAME", "known.s"): (40, 0x234, "why")}
        self.assertFalse(self.quiet(compare.trace_ok, "MAME", "known.s", (False, 39, 0x234), True, known))
        self.assertFalse(self.quiet(compare.trace_ok, "MAME", "known.s", (False, 40, 0x236), True, known))
        self.assertFalse(self.quiet(compare.trace_ok, "MAME", "known.s", (False, 40, None), True, known))
        # gone: the entry must go too
        self.assertFalse(self.quiet(compare.trace_ok, "MAME", "known.s", (True, 60, None), True, known))
        # an example's is only reported
        self.assertTrue(self.quiet(compare.trace_ok, "MAME", "known.s", (False, 39, 0x234), False, known))

    def test_traces_too_short_to_reach_a_known_difference_do_not_tell(self):
        known = {("MAME", "known.s"): (40, 0x234, "why")}
        # 30 or 40 entries compared (indices up to 39): the difference at 40 is not reached
        self.assertTrue(self.quiet(compare.trace_ok, "MAME", "known.s", (True, 30, None), True, known))
        self.assertTrue(self.quiet(compare.trace_ok, "MAME", "known.s", (True, 40, None), True, known))
        self.assertFalse(self.quiet(compare.trace_ok, "MAME", "known.s", (True, 41, None), True, known))

    def test_frames_default_per_target(self):
        base = ["--necro", "n", "--vm", "v", "x.s"]
        self.assertEqual(compare.parse_args(base).frames, 2)
        self.assertEqual(compare.parse_args(base + ["--target", "psx"]).frames, 2)
        self.assertEqual(compare.parse_args(base + ["--target", "genesis"]).frames, 8)
        self.assertEqual(compare.parse_args(base + ["--target", "genesis", "--frames", "3"]).frames, 3)
        self.assertEqual(compare.parse_args(base + ["--target", "nes"]).frames, compare.NES_FRAMES)
        self.assertEqual(compare.parse_args(base + ["--target", "sms"]).frames, 8)
        sms = ["--necro", "n", "--vm", "v", "--target", "sms", "tests/vm/sms/vdp_int.s"]
        self.assertEqual(compare.parse_args(sms).frames, 30)
        self.assertEqual(compare.parse_args(sms + ["--frames", "3"]).frames, 3)

    def test_every_known_trace_difference_has_an_index_and_a_pc(self):
        for (name, program), (at, pc, why) in compare.KNOWN_GENESIS_TRACE_DIFFERENCES.items():
            self.assertIn(name, ("MAME", "BlastEm"))
            self.assertTrue(program.endswith(".s") and at >= 0 and 0 <= pc < 1 << 24 and why)

    def test_every_known_memory_difference_names_a_program_its_words_and_why(self):
        mems = [m for m, _ in compare.GENESIS_MEMORIES]
        for known in (compare.KNOWN_GENESIS_MAME_DIFFERENCES, compare.KNOWN_GENESIS_BLASTEM_DIFFERENCES):
            for program, mem, ranges, count, why in known:
                self.assertTrue(os.path.exists(os.path.join(compare.ROOT, "tests", "vm", "genesis", program)), program)
                self.assertIn(mem, mems)
                self.assertTrue(ranges and all(s < e for s, e in ranges) and why, program)
                words = sum((e - s + 1) // 2 for s, e in ranges)
                self.assertTrue(0 < count <= words, f"{program}: {count} words in {words}")

    def test_the_verdict_says_where_the_traces_part(self):
        vm = [(n, pc) for n, pc in enumerate([0x200, 0x202, 0x204, 0x206])]
        other = [(n, pc) for n, pc in enumerate([0x200, 0x202, 0x300, 0x302])]
        self.assertEqual(self.quiet(compare.trace_verdict, vm, other), (False, 2, 0x204))
        self.assertEqual(self.quiet(compare.trace_verdict, vm, vm), (True, 4, None))
        self.assertEqual(self.quiet(compare.compare_traces, "BlastEm", vm, []), (False, 0, None))

    def test_known_words_take_their_count_and_leave_the_rest(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            left, ok = compare.known_words([0, 2, 8], [([(0x100, 0x104)], 2, "why")], 0x100, "said", "changed")
        self.assertEqual((left, ok), ([8], True))
        self.assertEqual(out.getvalue(), "said: 2 words: why\n")
        with contextlib.redirect_stdout(out):
            self.assertEqual(compare.known_words([0], [([(0x100, 0x104)], 2, "why")], 0x100, "said", "changed"),
                             ([], False))

    def test_the_first_instruction_start_from_necro_vms_trace(self):
        self.assertEqual(compare.vm_start(["# first instruction starts at cycle 23", "28 000200"]), 23)
        self.assertEqual(compare.vm_start(["28 000200"]), 0)
        self.assertEqual(compare.parse_vm_trace(["# first instruction starts at cycle 23", "28 000200"]),
                         [(28, 0x200)])

    def test_a_blastem_config_line_must_be_there_once(self):
        self.assertEqual(compare.replace_once("a b a", "b", "c"), "a c a")
        with self.assertRaises(SystemExit):
            compare.replace_once("a b b", "b", "c")
        with self.assertRaises(SystemExit):
            compare.replace_once("a", "b", "c")


class GenesisPicture(unittest.TestCase):
    def test_md_levels_as_md_view(self):
        self.assertEqual([compare.md_level(v) for v in (0, 1, 7)], [0, 36, 252])
        self.assertEqual([compare.md_level(v, 1) for v in (0, 7)], [0, 126])
        self.assertEqual([compare.md_level(v, 2) for v in (0, 7)], [126, 252])

    def test_frame_rows_read_bgr_and_the_shade(self):
        fb = bytearray(320 * 240 * 2)
        def put(x, y, p):
            fb[(y * 320 + x) * 2:(y * 320 + x) * 2 + 2] = p.to_bytes(2, "big")
        put(0, 0, 0b111_000_001)              # B 7, G 0, R 1, normal
        put(1, 0, 1 << 9 | 0b000_111_000)     # G 7, shadow
        put(0, 1, 2 << 9 | 0b000_000_111)     # R 7, highlight
        put(1, 1, 3 << 9 | 0b000_000_111)     # shade 3 reads as normal
        rows = compare.frame_rows(bytes(fb), 2, 2)
        self.assertEqual(rows, [[(36, 0, 252), (0, 126, 0)], [(252, 126, 126), (252, 0, 0)]])


class Amiga(unittest.TestCase):
    def test_vamiga_runs_whole_seconds_that_cover_the_frames(self):
        self.assertEqual(compare.amiga_seconds(1), 1)
        self.assertEqual(compare.amiga_seconds(98), 2)
        self.assertEqual(compare.amiga_seconds(99), 3)

    def test_fsuae_chip_lines_with_a_log_prefix(self):
        lines = ["lua: CHIP %d %s" % (base, " ".join(["1"] * 64)) for base in range(0, 0x80000, 64)]
        lines[1] = "lua: CHIP 64 " + " ".join(str(i) for i in range(64))
        chip = compare.parse_fsuae_chip(["noise"] + lines)
        self.assertEqual(len(chip), 0x80000)
        self.assertEqual(chip[64:68], bytes([0, 1, 2, 3]))
        self.assertEqual(chip[0], 1)
        self.assertIsNone(compare.parse_fsuae_chip(lines[:-1]), "a block missing")

    def test_the_instruction_an_interrupt_replaces_is_dropped(self):
        chip = bytearray(0x100)
        chip[0x6C:0x70] = (0x20100).to_bytes(4, "big")  # level 3
        vectors = compare.autovectors(chip)
        self.assertIn(0x20100, vectors)
        mame = [(0, 0x20000), (8, 0x20004), (12, 0x20100), (20, 0x20104)]
        self.assertEqual(compare.drop_replaced_68k(mame, vectors), [(0, 0x20000), (12, 0x20100), (20, 0x20104)])


class Nes(unittest.TestCase):
    def test_byte_differences_over_the_shorter(self):
        self.assertEqual(compare.byte_differences(b"\x00\x01\x02\x03", b"\x00\x09\x02\x07\x08"), [1, 3])

    def test_the_report_pairs_necro_vm_with_mame(self):
        a, b = bytes(range(32)), bytes(range(32))[:3] + b"\xff" * 29
        lines = compare.nes_report(a, b, compare.byte_differences(a, b), limit=10)
        self.assertEqual(len(lines), 2)
        self.assertTrue(lines[0].startswith("  0003 03/FF  0004 04/FF"))
        self.assertEqual(lines[1], "  000B 0B/FF  000C 0C/FF")

    def test_finished_means_a5_at_07ff(self):
        ram = bytearray(0x800)
        self.assertFalse(compare.nes_finished(ram))
        ram[0x7FF] = 0xA5
        self.assertTrue(compare.nes_finished(ram))
        self.assertFalse(compare.nes_finished(b"\xa5"))

    def test_ppm_as_necro_vm_writes_it(self):
        import tempfile
        with tempfile.TemporaryDirectory() as tmp:
            p = os.path.join(tmp, "f.ppm")
            open(p, "wb").write(b"P6 2 1 255\n" + bytes([1, 2, 3, 4, 5, 6]))
            self.assertEqual(compare.ppm_read(p), (2, 1, [[(1, 2, 3), (4, 5, 6)]]))
            open(p, "wb").write(b"P6\n# a comment\n1 2\n255\n" + bytes([7, 8, 9, 10, 11, 12]))
            self.assertEqual(compare.ppm_read(p), (1, 2, [[(7, 8, 9)], [(10, 11, 12)]]))

    def test_known_bytes_are_counted_in_bytes(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            left, ok = compare.known_words([0x300, 0x301, 0x400], [([(0x300, 0x310)], 2, "why")], 0, "said",
                                           "changed", unit="byte")
        self.assertEqual((left, ok), ([0x400], True))
        self.assertEqual(out.getvalue(), "said: 2 bytes: why\n")

    def test_every_known_nes_difference_names_a_program_and_ram(self):
        for program, ranges, count, why in compare.KNOWN_NES_MAME_DIFFERENCES + compare.KNOWN_NES_MESEN_DIFFERENCES:
            self.assertTrue(program.endswith(".s") and count > 0 and why)
            self.assertTrue(all(0 <= s < e <= 0x800 for s, e in ranges))
            self.assertLessEqual(count, sum(e - s for s, e in ranges))

    def test_the_reference_is_mame_unless_mesen_is_asked_for(self):
        base = ["--necro", "n", "--vm", "v", "--target", "nes", "p.s"]
        self.assertEqual(compare.parse_args(base).ref, "mame")
        self.assertEqual(compare.parse_args(base + ["--ref", "mesen"]).ref, "mesen")
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            compare.parse_args(base + ["--ref", "nestopia"])

    def test_the_mesen_script_has_its_placeholders_filled(self):
        with open(os.path.join(compare.HERE, "nes_mesen.lua")) as f:
            template = f.read()
        script = compare.mesen_script(template, 1200, "/w/mesen.bin", "/w/mesen.ppm")
        self.assertNotRegex(script, r"\{(FRAMES|OUT|PICTURE)\}")
        self.assertIn("frameCount < 1200", script)
        self.assertIn('io.open("/w/mesen.bin", "wb")', script)
        self.assertIn('if "/w/mesen.ppm" ~= ""', script)
        self.assertIn('if "" ~= ""', compare.mesen_script(template, 5, "o"))

    def test_the_mesen_command_runs_the_test_runner_with_a_timeout(self):
        cmd = compare.mesen_command("/w/s.lua", "/w/p.nes", 1200)
        self.assertEqual(cmd, ["mesen", "--testRunner", "--timeout=160", "/w/s.lua", "/w/p.nes"])


class Sms(unittest.TestCase):
    def quiet(self, f, *a):
        with contextlib.redirect_stdout(io.StringIO()):
            return f(*a)

    @staticmethod
    def rom(code):
        rom = bytearray(0x8000)
        rom[0x7FF0:0x7FF8] = b"TMR SEGA"
        rom[0x7FFF] = code << 4 | 0xC
        return bytes(rom)

    def test_the_header_gives_the_model_region_and_fm_as_necro_vm_reads_it(self):
        self.assertEqual(compare.sms_header_options(self.rom(3)), ("sms1", "japan", True))
        self.assertEqual(compare.sms_header_options(self.rom(4)), ("sms2", "export", False))
        self.assertEqual(compare.sms_header_options(self.rom(5)), ("gg", "japan", False))
        self.assertEqual(compare.sms_header_options(self.rom(7)), ("gg", "export", False))
        self.assertEqual(compare.sms_header_options(bytes(0x8000)), ("sms2", "export", False))

    def test_the_driver_for_each_machine(self):
        d = lambda *o: compare.sms_driver(*o)[0]
        self.assertEqual(d("sms1", "ntsc", "export", False), "sms1")
        self.assertEqual(d("sms1", "pal", "export", False), "sms1pal")
        self.assertEqual(d("sms2", "ntsc", "export", False), "sms")
        self.assertEqual(d("sms2", "pal", "export", False), "smspal")
        self.assertEqual(d("sms1", "ntsc", "japan", True), "smsj")
        self.assertEqual(d("gg", "ntsc", "export", False), "gamegear")
        self.assertEqual(d("gg", "ntsc", "japan", False), "gamegeaj")
        for driver in ("sms1", "sms1pal", "sms", "smspal", "smsj", "gamegear", "gamegeaj"):
            self.assertIn(driver, compare.SMS_BIOS)

    def test_machines_mame_lacks_get_the_nearest_and_a_note(self):
        self.assertEqual(compare.sms_driver("sms1", "ntsc", "japan", True)[1], [])
        driver, notes = compare.sms_driver("sms2", "ntsc", "japan", False)
        self.assertEqual(driver, "sms")
        self.assertIn("no Japanese Master System II", notes[0])
        driver, notes = compare.sms_driver("sms1", "ntsc", "japan", False)
        self.assertEqual(driver, "smsj")
        self.assertIn("always has its YM2413", notes[0])
        driver, notes = compare.sms_driver("sms2", "pal", "export", True)
        self.assertEqual(driver, "smspal")
        self.assertIn("no FM unit", notes[0])

    def test_known_entries_pick_runs_by_their_words(self):
        words = compare.sms_case_words("sms1", "pal", "export", False)
        self.assertEqual(words, {"sms1", "pal", "export", "nofm"})
        self.assertTrue(compare.sms_entry_applies("vdp_int.s", "vdp_int.s", words))
        self.assertTrue(compare.sms_entry_applies("vdp_int.s pal sms1", "vdp_int.s", words))
        self.assertFalse(compare.sms_entry_applies("vdp_int.s gg", "vdp_int.s", words))
        self.assertFalse(compare.sms_entry_applies("vdp_int.s", "ports.s", words))
        entries = [("ports.s japan", "ram", [(0xC000, 0xC002)], 1, "why"), ("ports.s", "vram", [(0, 2)], 1, "why")]
        self.assertEqual(compare.sms_known_memory(entries, "ports.s", words), [("vram", [(0, 2)], 1, "why")])

    def test_every_known_entry_names_a_program_its_bytes_and_why(self):
        mems = [m for m, _ in compare.SMS_MEMORIES]
        for known in (compare.SMS_KNOWN_MAME_DIFFERENCES, compare.SMS_KNOWN_BLASTEM_DIFFERENCES):
            for spec, mem, ranges, count, why in known:
                program, *words = spec.split()
                self.assertTrue(os.path.exists(os.path.join(compare.ROOT, "tests", "vm", "sms", program)) or
                                os.path.exists(os.path.join(compare.ROOT, "examples", "sms", program)), program)
                self.assertTrue(set(words) <= {"sms1", "sms2", "gg", "ntsc", "pal", "export", "japan", "fm", "nofm"})
                self.assertIn(mem, mems)
                self.assertTrue(ranges and all(s < e for s, e in ranges) and why, spec)
                self.assertTrue(0 < count <= sum(e - s for s, e in ranges), spec)
        for (name, spec), (at, pc, why) in compare.SMS_KNOWN_TRACE_DIFFERENCES.items():
            self.assertIn(name, ("MAME", "BlastEm"))
            self.assertTrue(spec.split()[0].endswith(".s") and at >= 0 and 0 <= pc < 1 << 16 and why)

    def test_mame_trace_with_four_digit_pcs(self):
        lines = ["172885 0000: ld   ($C002),sp", "172905", "0004: ld   ($C00A),hl", "junk"]
        self.assertEqual(compare.parse_sms_mame_trace(lines), [(172885, 0), (172905, 4)])

    def test_blastem_trace_in_t_states(self):
        lines = ["> T 0 1920", "T 4 2220", "T 7 2460"]
        self.assertEqual(compare.parse_blastem_trace(lines, 15), [(148, 0), (164, 4)])

    def test_the_start_state_against_mames(self):
        mame = compare.parse_start(["PC=0", "SP=DFF0", "junk"] + [f"{k}={v:X}" for k, v in compare.SMS_START.items()])
        self.assertEqual(compare.start_differences(mame), [])
        mame["R"], mame["VDP1"] = 0, 0xA0
        del mame["IM"]
        self.assertEqual(compare.start_differences(mame), ["R 4/0", "IM 0/missing", "VDP1 80/A0"])

    def test_the_start_is_the_stand_in_bioses_end(self):
        with open(os.path.join(compare.ROOT, "tests", "emulator", "support", "sms_bios.s"), encoding="utf-8") as f:
            bios = f.read()
        self.assertIn("SP $DFF0, AF $AB44", bios)
        self.assertIn("R 4", bios)
        regs = [int(v, 16) for v in re.findall(r"\.db \$([0-9A-F]{2}),CMD_REG", bios)]
        self.assertEqual(regs, [compare.SMS_START[f"VDP{k}"] for k in range(11)])

    def test_inputs_for_necro_vm_and_mame(self):
        self.assertEqual(compare.sms_vm_inputs("pause.s"), "2:2:1,5:2:0,7:2:1,10:2:0")
        self.assertIsNone(compare.sms_vm_inputs("start.s"))
        lua = compare.sms_lua_inputs("pad.s", "sms1")
        self.assertIn('{0, ":ctrl1:mspad:JOYPAD", "P1 Up", 1}', lua)
        self.assertIn('{0, ":ctrl1:mspad:JOYPAD", "P1 Button 1", 1}', lua)
        self.assertIn('{0, ":ctrl2:mspad:JOYPAD", "P2 Right", 1}', lua)
        self.assertIn('{0, ":RESET", "Reset Button", 1}', lua)
        self.assertIn('{0, ":PAUSE", "Pause", 0}', lua)
        gg = compare.sms_lua_inputs("pause.s", "gg")
        self.assertIn('{2, ":START", "Start", 1}', gg)
        self.assertNotIn("RESET", gg)
        self.assertNotIn("ctrl2", compare.sms_lua_inputs("pad.s", "gg"))
        self.assertNotIn(":RESET", compare.sms_lua_inputs("pad.s", "sms2"), "no Reset button on the Master System II")
        self.assertEqual(compare.sms_lua_inputs("start.s", "sms2"), "{}")
        self.assertEqual(compare.sms_vm_inputs("ports.s"), "0:0:1")

    def test_a_software_list_with_the_program_on_segas_mapper(self):
        import xml.etree.ElementTree as ET
        xml = compare.sms_softlist(b"\x01\x02", "gamegear", "gamegear_cart")
        root = ET.fromstring(xml.split("\n", 2)[2])
        self.assertEqual(root.get("name"), "gamegear")
        part = root.find("software/part")
        self.assertEqual((root.find("software").get("name"), part.get("interface")), ("necro", "gamegear_cart"))
        self.assertEqual(part.find("feature").get("value"), "rom")
        rom = part.find("dataarea/rom")
        self.assertEqual((rom.get("size"), rom.get("crc")), ("2", "b6cc4292"))
        self.assertEqual(part.findall("dataarea")[1].get("size"), "32768")

    def test_frame_rows_and_the_active_height(self):
        fb = bytearray(342 * 313 * 2)
        def put(x, y, p):
            fb[(y * 342 + x) * 2:(y * 342 + x) * 2 + 2] = p.to_bytes(2, "little")
        for y in range(192):
            put(13, y, 2 << 12)
        put(14, 1, 2 << 12 | 0xF0A)           # B 15, G 0, R 10
        self.assertEqual(compare.sms_active_lines(bytes(fb)), 192)
        self.assertEqual(compare.sms_frame_rows(bytes(fb), 13, 1, 2, 1), [[(0, 0, 0), (170, 0, 255)]])

    def test_the_picture_windows(self):
        self.assertEqual(compare.sms_picture_window("gg", 160, 144, 192), (61, 24, 0, 0, 160, 144))
        self.assertEqual(compare.sms_picture_window("sms1", 268, 224, 192), (13, 0, 2, 16, 256, 192))
        self.assertEqual(compare.sms_picture_window("sms2", 268, 224, 224), (13, 0, 2, 0, 256, 224))
        self.assertEqual(compare.sms_picture_window("sms2", 268, 224, 240), (13, 0, 2, 0, 256, 224))

    def test_the_blastem_config(self):
        cfg = "sms {\n\tsystem {\n\t\tmodel md1va3\n\t}\n}\n\tformat f32\n\tlowpass_cutoff 3390\n"
        out = compare.sms_blastem_config(cfg, "sms1")
        self.assertIn("\t\tmodel sms1\n", out)
        self.assertIn("format s16", out)
        self.assertIn("model md1va3", compare.sms_blastem_config(cfg, "gg"))

    def test_the_blastem_template_has_every_section(self):
        with open(os.path.join(compare.HERE, "sms_blastem.txt"), encoding="utf-8") as f:
            template = f.read()
        sec = compare.blastem_sections(template)
        for name in ("start", "each", "entry", "stop", "save", "next", "end", "clear", "memory"):
            self.assertIn(name, sec)
        script = compare.blastem_script(template, [0, 4], 0, 2, 0, "/o", compare.SMS_FRAME_MCLK["ntsc"])
        self.assertIn('printf "T 4 %d\\n" cycle', script)
        self.assertIn(f">= {2 * 228 * 262 * 15}", script)
        self.assertIn("set sp 0xDFF0", script.split("breakpoint")[0])
        self.assertIn("{run}", sec["memory"])
        self.assertNotIn("bindown", "\n".join(sum(sec.values(), [])))


if __name__ == "__main__":
    unittest.main()
