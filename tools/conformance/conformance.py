#!/usr/bin/env python3
"""Compare necroassembler's output with reference assemblers, instruction by instruction.

Runs inside the `necro-tools` Docker image (see tools/docker/Dockerfile):

    python3 tools/conformance/conformance.py --necro target/x86_64-unknown-linux-musl/release/necro z80

For each CPU a generator enumerates instruction forms (the cartesian product of mnemonics and
plausible operands, valid and invalid). Every line is assembled by necroassembler (`necro
--lines`) and by the reference assembler, and the results are compared:

  match       both produce the same bytes
  MISMATCH    both accept the line but the bytes differ          -> failure
  MISSING     the reference accepts it, necroassembler rejects it -> failure
  extra       necroassembler accepts it, the reference rejects it -> reported, allowed
              only when listed in ALLOWED_EXTRA (syntax extensions)
"""

import argparse
import itertools
import os
import re
import subprocess
import sys
import tempfile

# ---------------------------------------------------------------------------- generators


def gen_6502():
    imm, zp, ab = "#$12", "$12", "$1234"
    shapes = [
        "", "A", imm, zp, ab, f"{zp},X", f"{zp},Y", f"{ab},X", f"{ab},Y",
        f"({zp},X)", f"({zp}),Y", f"({ab})", "$10", "$7F",
    ]
    mnems = """ADC AND ASL BCC BCS BEQ BIT BMI BNE BPL BRK BVC BVS CLC CLD CLI CLV CMP CPX CPY DEC DEX DEY
    EOR INC INX INY JMP JSR LDA LDX LDY LSR NOP ORA PHA PHP PLA PLP ROL ROR RTI RTS SBC SEC SED SEI STA
    STX STY TAX TAY TSX TXA TXS TYA""".split()
    for m in mnems:
        for s in shapes:
            yield f"{m} {s}".strip()


Z80_R8 = ["a", "b", "c", "d", "e", "h", "l", "(hl)"]
Z80_IDX8 = ["ixh", "ixl", "iyh", "iyl", "(ix+5)", "(iy-3)", "(ix)"]
Z80_R16 = ["bc", "de", "hl", "sp", "af", "ix", "iy", "af'"]
Z80_MISC = ["i", "r", "(c)", "(bc)", "(de)", "(sp)", "(0x1234)", "(0x12)", "0x12", "0x1234", "f"]
Z80_COND = ["nz", "z", "nc", "po", "pe", "p", "m"]


def gen_z80():
    ops = Z80_R8 + Z80_IDX8 + Z80_R16 + Z80_MISC + Z80_COND
    zero = """nop halt di ei exx rlca rrca rla rra daa cpl scf ccf neg retn reti rrd rld ldi cpi ini outi
    ldd cpd ind outd ldir cpir inir otir lddr cpdr indr otdr ret""".split()
    for m in zero:
        yield m
    one = "push pop inc dec add adc sub sbc and xor or cp rlc rrc rl rr sla sra sll srl jp call ret rst im in djnz jr".split()
    for m in one:
        for o in ops:
            yield f"{m} {o}"
    for m in ["rst"]:
        for v in ["0", "8", "0x10", "0x18", "0x20", "0x28", "0x30", "0x38", "7"]:
            yield f"{m} {v}"
    for m in ["im"]:
        for v in ["0", "1", "2", "3"]:
            yield f"{m} {v}"
    for v in ["0x10", "0x7f"]:
        yield f"jr {v}"
        yield f"djnz {v}"
        for c in ["nz", "z", "nc", "c"]:
            yield f"jr {c},{v}"
    two = "ld ex add adc sbc sub and xor or cp jp call in out".split()
    for m in two:
        for a, b in itertools.product(ops, ops):
            yield f"{m} {a},{b}"
    for m in ["jp", "call"]:
        for c in Z80_COND + ["c"]:
            yield f"{m} {c},0x1234"
    for m in ["bit", "res", "set"]:
        for n in ["0", "3", "7", "8"]:
            for r in Z80_R8 + Z80_IDX8:
                yield f"{m} {n},{r}"
    # undocumented DDCB copies
    for m in ["rlc", "rrc", "rl", "rr", "sla", "sra", "sll", "srl"]:
        for r in ["b", "a"]:
            yield f"{m} (ix+5),{r}"
    for m in ["res", "set"]:
        yield f"{m} 3,(iy+2),c"


GB_R8 = ["a", "b", "c", "d", "e", "h", "l", "(hl)"]
GB_R16 = ["bc", "de", "hl", "sp", "af"]
GB_MISC = ["(c)", "(bc)", "(de)", "(hl+)", "(hl-)", "(hli)", "(hld)", "(0xff00+c)", "(0x1234)", "(0xff44)", "0x12",
           "0x1234", "sp+5", "sp-3", "(0x44)"]
GB_COND = ["nz", "z", "nc"]


def gen_gbz80():
    ops = GB_R8 + GB_R16 + GB_MISC + GB_COND
    zero = "nop halt di ei rlca rrca rla rra daa cpl scf ccf reti ret stop".split()
    for m in zero:
        yield m
    one = "push pop inc dec add adc sub sbc and xor or cp rlc rrc rl rr sla sra swap srl jp call ret rst jr".split()
    for m in one:
        for o in ops:
            yield f"{m} {o}"
    for v in ["0", "8", "0x10", "0x38", "7"]:
        yield f"rst {v}"
    for v in ["0x10", "0x7f"]:
        yield f"jr {v}"
        for c in ["nz", "z", "nc", "c"]:
            yield f"jr {c},{v}"
    two = "ld add adc sbc sub and xor or cp jp call ldh ldi ldd".split()
    for m in two:
        for a, b in itertools.product(ops, ops):
            yield f"{m} {a},{b}"
    for m in ["jp", "call"]:
        for c in GB_COND + ["c"]:
            yield f"{m} {c},0x1234"
    for m in ["bit", "res", "set"]:
        for n in ["0", "3", "7", "8"]:
            for r in GB_R8:
                yield f"{m} {n},{r}"
    yield "ldh (0x44),a"
    yield "ldh a,(0x44)"
    yield "ld hl,sp+5"


# ---------------------------------------------------------------------------- reference assemblers

LD65_CFG = """MEMORY { M: start = 0, size = $10000, file = %O; }
SEGMENTS { CODE: load = M, type = rw; }
"""


M68K_EA = ["d0", "d7", "a0", "a7", "(a0)", "(a1)+", "-(a2)", "0x10(a3)", "-2(a4)", "(8,a5)", "4(a0,d1.w)",
           "4(a0,a2.l)", "-1(a6,d7.l)", "0x1000", "0xfff0", "(0x1000).l", "0x12340", "0xffff8000", "0x20(pc)",
           "0x20(pc,d0.w)", "#1", "#8", "#0x7f", "#0x1234", "#0x12345678"]
M68K_SIZES = ["", ".b", ".w", ".l"]
M68K_CC = "t f hi ls cc hs cs lo ne eq vc vs pl mi ge lt gt le".split()


def gen_m68k():
    for m in "nop rts rte rtr reset trapv illegal".split():
        yield m
    two = """move add sub cmp and or eor adda suba cmpa movea addq subq addi subi cmpi andi ori eori addx subx
    abcd sbcd cmpm lea chk mulu muls divu divs btst bchg bclr bset movep exg""".split()
    for m in two:
        for sz in M68K_SIZES:
            for a in M68K_EA:
                for b in M68K_EA:
                    yield f"{m}{sz} {a},{b}"
    one = "clr neg negx not tst nbcd tas pea jmp jsr swap ext unlk asl asr lsl lsr rol ror roxl roxr".split()
    one += ["s" + c for c in M68K_CC]
    for m in one:
        for sz in M68K_SIZES:
            for a in M68K_EA:
                yield f"{m}{sz} {a}"
    for m in "asl asr lsl lsr rol ror roxl roxr".split():
        for sz in M68K_SIZES:
            for a in ["#1", "#8", "#0", "#9", "d1", "d7"]:
                yield f"{m}{sz} {a},d2"
    for sz in ["", ".w", ".l", ".b"]:
        for lst in ["d0", "a3", "d0-d3/a0", "a0-a6", "d0/d2/d4", "d0-d7/a0-a7", "d1-d1"]:
            for ea in M68K_EA:
                yield f"movem{sz} {lst},{ea}"
                yield f"movem{sz} {ea},{lst}"
    targets = ["0x2", "0x4", "0x10", "0x80", "0x82", "0x1000", "-0x7e", "-0x80", "-0x7ffe", "0x8000"]
    for m in ["bra", "bsr"] + ["b" + c for c in M68K_CC]:
        for sz in ["", ".s", ".b", ".w", ".l"]:
            for t in targets:
                # unsized branches to short-range targets are short here and word in GNU as
                # (for label+offset operands): tested by the unit tests instead
                if sz == "" and t not in ("0x2", "0x1000", "-0x7ffe", "0x8000"):
                    continue
                yield f"{m}{sz} {t}"
    for m in ["dbra"] + ["db" + c for c in M68K_CC]:
        for sz in ["", ".w"]:
            for t in targets:
                yield f"{m}{sz} d3,{t}"
    for src in ["d0", "(a0)", "#0x1f", "#0x2700", "a0", "sr", "ccr", "usp"]:
        for dst in ["sr", "ccr", "usp", "d1", "(a1)", "a1"]:
            for sz in M68K_SIZES:
                yield f"move{sz} {src},{dst}"
    for m in ["ori", "andi", "eori", "or", "and", "eor", "addi", "subi"]:
        for sz in M68K_SIZES:
            for v in ["#0x1f", "#0x2700", "#0x12345"]:
                for dst in ["ccr", "sr"]:
                    yield f"{m}{sz} {v},{dst}"
    for v in ["#0", "#15", "#16", "#-1"]:
        yield f"trap {v}"
    for v in ["#0x2700", "#0", "#0x10000"]:
        yield f"stop {v}"
    for v in ["#-8", "#0", "#0x7fff", "#0x8000", "#-0x8000"]:
        yield f"link a6,{v}"
        yield f"link.w a6,{v}"
    for v in ["#-128", "#127", "#128", "#255", "#-129"]:
        for d in ["d0", "a0", "(a0)"]:
            yield f"moveq {v},{d}"
            yield f"move.l {v},{d}"


ARM_CONDS = ["eq", "ne", "cs", "hs", "cc", "lo", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le", "al"]
ARM_IMMS = ["#0", "#1", "#255", "#256", "#0x3fc", "#0xff000000", "#0xf000000f", "#0x102", "#-1", "#-256", "#0x12345678",
            "#0xfffffffe", "#4"]
ARM_OP2 = ARM_IMMS + ["r2", "pc", "r2, lsl #0", "r2, lsl #1", "r2, lsl #31", "r2, lsl #32", "r2, lsr #1", "r2, lsr #32",
                      "r2, asr #32", "r2, asr #33", "r2, ror #1", "r2, ror #31", "r2, ror #0", "r2, rrx", "r2, lsl r3",
                      "r2, asr r3", "r2, ror lr", "r2, asl #3"]


def gen_arm():
    dp = "and eor sub rsb add adc sbc rsc orr bic".split()
    for m in dp + ["mov", "mvn", "tst", "teq", "cmp", "cmn"]:
        for s in ["", "s"]:
            for o in ARM_OP2:
                if m in ("mov", "mvn"):
                    yield f"{m}{s} r0, {o}"
                elif m in ("tst", "teq", "cmp", "cmn"):
                    if s == "":
                        yield f"{m} r1, {o}"
                else:
                    yield f"{m}{s} r0, r1, {o}"
                    yield f"{m}{s} r12, {o}"
        for c in ARM_CONDS:
            yield f"{m}{c} r7, r8, r9" if m in dp else f"{m}{c} r7, r9"
            yield f"{m}{c}s r7, r8, r9" if m in dp else f"{m}{c}s r7, r9"
    for rd in ["r0", "sp", "lr", "pc"]:
        yield f"mov {rd}, r1"
        yield f"add {rd}, sp, #8"
    for m in ["mul", "muls", "muleq", "muleqs"]:
        yield f"{m} r0, r1, r2"
        yield f"{m} r0, r1"
    for m in ["mla", "mlas", "mlane"]:
        yield f"{m} r0, r1, r2, r3"
    for m in ["umull", "umlal", "smull", "smlal"]:
        for sfx in ["", "s", "eq", "eqs"]:
            yield f"{m}{sfx} r0, r1, r2, r3"
    addrs = ["[r1]", "[r1, #4]", "[r1, #-4]", "[r1, #4095]", "[r1, #4096]", "[r1, #255]", "[r1, #256]", "[r1, #-255]",
             "[r1, #4]!", "[r1], #4", "[r1], #-4", "[r1, r2]", "[r1, -r2]", "[r1, +r2]", "[r1, r2, lsl #2]",
             "[r1, -r2, asr #31]!", "[r1], r2", "[r1], -r2", "[r1], r2, lsl #3", "[r1, r2]!", "[r1, r2, ror r3]",
             "[pc, #8]", "[r1, r2, rrx]", "0x100", "-0x100", "0x2000"]
    for base in ["ldr", "str"]:
        for sfx in ["", "b", "t", "bt", "h", "sb", "sh"]:
            for a in addrs:
                yield f"{base}{sfx} r0, {a}"
            yield f"{base}eq{sfx} r7, [r1, #8]"
    for base in ["ldm", "stm"]:
        for mode in ["ia", "ib", "da", "db", "fd", "ed", "fa", "ea"]:
            for rn in ["r1", "r1!", "sp!"]:
                for lst in ["{r0}", "{r0-r3}", "{r0, r2, lr}", "{r0-r15}", "{r4-r11, pc}^", "{r1}"]:
                    yield f"{base}{mode} {rn}, {lst}"
            yield f"{base}eq{mode} r2, {{r3}}"
    for m in ["push", "pop", "pushne", "popne"]:
        for lst in ["{r0}", "{lr}", "{pc}", "{r4-r11, lr}", "{r0-r3}", "{r0, r12}"]:
            yield f"{m} {lst}"
    for m in ["b", "bl"]:
        for c in [""] + ARM_CONDS:
            for t in ["0x100", "-0x100", "0x0", "0x1fffff8", "-0x2000000", "0x2000000", "0x102"]:
                yield f"{m}{c} {t}"
    for r in ["r0", "r9", "lr", "pc"]:
        for c in ["", "eq", "al"]:
            yield f"bx{c} {r}"
    for v in ["0", "0x123456", "0xffffff", "0x1000000", "#0x10"]:
        yield f"swi {v}"
        yield f"swine {v}"
    for m in ["swp", "swpb", "swpeq", "swpeqb"]:
        yield f"{m} r0, r1, [r2]"
    for p in ["cpsr", "spsr"]:
        yield f"mrs r0, {p}"
        yield f"mrsne r0, {p}"
        for f in ["", "_all", "_flg", "_ctl", "_c", "_f", "_fc", "_cf", "_fsxc", "_x", "_s"]:
            for src in ["r0", "#0xf0000000", "#0x1f", "#0x101"]:
                yield f"msr {p}{f}, {src}"
    for m in ["nop", "noteq"]:
        yield m
    for t in ["0x100", "-0x100", "0x8", "0x0", "0x1004", "0x10000"]:
        yield f"adr r0, {t}"
    for m in ["lsl", "lsr", "asr", "ror"]:
        for s in ["", "s"]:
            yield f"{m}{s} r0, r1, #2"
            yield f"{m}{s} r0, r1, r2"
    yield "rrx r0, r1"
    yield "neg r0, r1"


MIPS_IMMS = ["0", "1", "-1", "0x7fff", "0x8000", "-0x8000", "-0x8001", "0xffff", "0x10000", "0x12340000", "0x12345678",
             "0xffffffff", "%lo(0x12348000)", "%hi(0x12348000)"]
MIPS_TARGETS = ["0x100", "-0x100", "0x0", "0x1fffc", "0x20000", "-0x20000", "-0x20004", "0x102"]


def gen_mips():
    regs = ["$0", "$2", "$31", "$sp", "$t9", "$s8", "$32", "$x"]
    for m in "add addu sub subu and or xor nor slt sltu".split():
        for a, b in [("$2", "$3"), ("$31", "$0"), ("$sp", "$t9")]:
            yield f"{m} {a},{b},$4"
        yield f"{m} $2,$3"
        for v in MIPS_IMMS:
            yield f"{m} $2,$3,{v}"
        yield f"{m} $2,5"
    for m in "addi addiu slti sltiu andi ori xori".split():
        for v in MIPS_IMMS:
            yield f"{m} $2,$3,{v}"
        yield f"{m} $2,5"
        yield f"{m} $2,$3,$4"
    for m in "sll srl sra".split():
        for v in ["0", "1", "31", "32", "-1"]:
            yield f"{m} $2,$3,{v}"
        yield f"{m} $2,4"
        yield f"{m} $2,$3,$4"
    for m in "sllv srlv srav".split():
        yield f"{m} $2,$3,$4"
        yield f"{m} $2,$4"
    for m in ["rol", "ror"]:
        for v in ["$4", "0", "1", "4", "31"]:
            yield f"{m} $2,$3,{v}"
    for r in regs:
        yield f"jr {r}"
        yield f"jalr {r}"
        yield f"jalr $2,{r}"
        yield f"mfhi {r}"
        yield f"mtlo {r}"
    for m in ["j", "jal"]:
        for t in ["0x100", "0x0", "0x102", "0x0ffffffc", "$3"]:
            yield f"{m} {t}"
    yield "jal $2,$3"
    for m in ["syscall", "break"]:
        for v in ["", " 5", " 0x3ff", " 0x400", " 0xfffff", " 0x100000", " 1,2"]:
            yield f"{m}{v}"
    for m in ["mult", "multu"]:
        yield f"{m} $2,$3"
    for m in ["div", "divu"]:
        yield f"{m} $0,$2,$3"
        yield f"{m} $2,$3,$4"
    for m in ["rem", "remu"]:
        yield f"{m} $2,$3,$4"
    yield "mul $2,$3,$4"
    for m in ["beq", "bne"]:
        for o in ["$3", "$0", "0", "5", "0x12345"]:
            for t in MIPS_TARGETS:
                yield f"{m} $2,{o},{t}"
    for m in "bltz bgez bltzal bgezal blez bgtz beqz bnez".split():
        for t in MIPS_TARGETS:
            yield f"{m} $2,{t}"
    for m in ["b", "bal"]:
        for t in MIPS_TARGETS:
            yield f"{m} {t}"
    for m in "blt ble bgt bge bltu bleu bgtu bgeu".split():
        for a, b in [("$2", "$3"), ("$2", "$0"), ("$0", "$3")]:
            yield f"{m} {a},{b},0x100"
        for v in ["0", "5", "-1", "0x7fff", "0x8000", "-0x8000", "0x12345", "0xffffffff"]:
            yield f"{m} $2,{v},0x100"
    for m in "seq sne sgt sle sge sgtu sleu sgeu".split():
        yield f"{m} $2,$3,$4"
    for v in ["0", "0xffff", "0x10000", "-1", "%hi(0x12348000)", "%lo(0x12348000)"]:
        yield f"lui $2,{v}"
    for m in ["li", "la"]:
        for v in MIPS_IMMS[:-2] + ["0xffff8000", "-0x80000000"]:
            yield f"{m} $2,{v}"
    for o in ["8($3)", "($3)", "0x12345($3)", "-4($2)", "0x8000($2)"]:
        yield f"la $2,{o}"
    yield "move $2,$3"
    for m in ["neg", "negu", "not", "abs"]:
        yield f"{m} $2,$3"
        yield f"{m} $2,$2"
        yield f"{m} $2"
    mem = "lb lh lwl lw lbu lhu lwr sb sh swl sw".split()
    addrs = ["0($3)", "($3)", "-4($3)", "0x7fff($3)", "0x8000($3)", "-0x8000($3)", "-0x8001($3)", "0x12345678",
             "0x1000", "0x12345678($3)", "%lo(0x12348000)($3)", "($32)"]
    for m in mem:
        for a in addrs:
            yield f"{m} $2,{a}"
        yield f"{m} $0,0x12345678"
    for m in ["lwc2", "swc2"]:
        for a in addrs[:3] + ["0x12345678"]:
            yield f"{m} $5,{a}"
    for m in ["ulw", "usw"]:
        for a in ["4($3)", "($3)", "0x7ffc($3)"]:
            yield f"{m} $2,{a}"
    for m in ["mfc0", "mtc0", "mfc2", "mtc2", "cfc2", "ctc2"]:
        for c in ["$12", "$0", "$31", "$32"]:
            yield f"{m} $2,{c}"
    for v in ["0x180001", "0", "0x1ffffff", "0x2000000"]:
        yield f"cop2 {v}"
    for m in ["rfe", "nop", "syscall"]:
        yield m
    for bad in ["addu $2,$3,$4,$5", "lw $2", "jr 5", "add $33,$2,$3", "lw $2,4($3", "nop $2"]:
        yield bad


def gen_thumb():
    lo = ["r0", "r7"]
    hi = ["r8", "sp", "lr", "pc"]
    for m in ["lsl", "lsr", "asr"]:
        for n in ["#0", "#1", "#31", "#32"]:
            yield f"{m} r0, r1, {n}"
            yield f"{m} r2, {n}"
        yield f"{m} r0, r1"
        yield f"{m} r8, r1, #1"
    for m in ["add", "sub"]:
        for rd in lo + hi:
            for rs in lo + hi:
                yield f"{m} {rd}, {rs}"
                for rn in lo:
                    yield f"{m} {rd}, {rs}, {rn}"
                for v in ["#0", "#7", "#8", "#255", "#256", "#-1", "#4", "#508", "#1020", "#1024", "#6", "#-8"]:
                    yield f"{m} {rd}, {rs}, {v}"
            for v in ["#0", "#7", "#8", "#255", "#256", "#-1", "#4", "#508", "#512", "#6", "#-8"]:
                yield f"{m} {rd}, {v}"
    for m in ["mov", "cmp"]:
        for rd in lo + hi:
            for rs in lo + hi:
                yield f"{m} {rd}, {rs}"
            for v in ["#0", "#255", "#256", "#-1"]:
                yield f"{m} {rd}, {v}"
    for m in "and eor adc sbc ror tst neg cmn orr mul bic mvn".split():
        yield f"{m} r0, r7"
        yield f"{m} r3, r8"
        yield f"{m} r1, r1, r2"
        yield f"{m} r1, r2, r1"
    for r in lo + hi:
        yield f"bx {r}"
    for m in ["ldr", "str", "ldrb", "strb", "ldrh", "strh", "ldsb", "ldsh", "ldrsb", "ldrsh"]:
        for a in ["[r1, r2]", "[r1, #0]", "[r1]", "[r1, #4]", "[r1, #31]", "[r1, #62]", "[r1, #124]", "[r1, #128]",
                  "[r1, #2]", "[r1, #3]", "[sp, #8]", "[sp, #1020]", "[sp, #1024]", "[pc, #8]", "[pc, #1020]", "[r8, #4]",
                  "[r1, r8]", "[r1, -r2]", "[r1, #-4]"]:
            yield f"{m} r0, {a}"
        yield f"{m} r8, [r1, #4]"
    for m in ["push", "pop"]:
        for lst in ["{r0}", "{r0-r7}", "{r4, lr}", "{r4, pc}", "{lr}", "{pc}", "{r8}", "{r0, r2}"]:
            yield f"{m} {lst}"
    for m in ["ldmia", "stmia"]:
        for rb in ["r0!", "r7!", "r0", "r8!"]:
            for lst in ["{r1}", "{r1-r7}", "{r0, r2}", "{r8}"]:
                yield f"{m} {rb}, {lst}"
    for c in [""] + ARM_CONDS:
        for t in ["0x100", "-0x100", "0x0", "0x2", "0xfe", "0x102", "-0xfc", "-0x102", "0x800", "0x802", "-0x7fc", "0x3"]:
            yield f"b{c} {t}"
    for t in ["0x100", "-0x100", "0x0", "0x3ffffe", "0x400002", "-0x3ffffc", "0x3"]:
        yield f"bl {t}"
    for v in ["0", "255", "256", "#5"]:
        yield f"swi {v}"
    yield "nop"


def ref_ca65(lines, tmp):
    cfg = os.path.join(tmp, "ld.cfg")
    with open(cfg, "w") as f:
        f.write(LD65_CFG)
    out = []
    for i, line in enumerate(lines):
        src = os.path.join(tmp, f"l{i}.s")
        obj = os.path.join(tmp, f"l{i}.o")
        binf = os.path.join(tmp, f"l{i}.bin")
        with open(src, "w") as f:
            f.write(f'.setcpu "6502"\n.org 0\n{line}\n')
        r = subprocess.run(["ca65", "-o", obj, src], capture_output=True, text=True)
        if r.returncode != 0:
            out.append(None)
            continue
        r = subprocess.run(["ld65", "-C", cfg, "-o", binf, obj], capture_output=True, text=True)
        if r.returncode != 0:
            out.append(None)
            continue
        out.append(open(binf, "rb").read())
    return out


def ref_gnu_as(lines, tmp, march, chunk=500, tool="z80-unknown-coff", fix=None, header=""):
    """Assembles in chunks; a chunk that crashes GNU as is split until single lines remain."""
    # A quote (af') can make GNU as misnumber the lines after it, so such lines go alone.
    out = [None] * len(lines)
    plain = [i for i, l in enumerate(lines) if "'" not in l]
    quoted = [i for i, l in enumerate(lines) if "'" in l]
    cfg = (march, tool, fix or fix_branch, header)
    for start in range(0, len(plain), chunk):
        idx = plain[start:start + chunk]
        for i, r in zip(idx, _gnu_as_chunk([lines[i] for i in idx], tmp, cfg)):
            out[i] = r
    for i in quoted:
        out[i] = _gnu_as_chunk([lines[i]], tmp, cfg)[0]
    return out


def _gnu_as_chunk(lines, tmp, cfg):
    try:
        return _gnu_as_once(lines, tmp, cfg)
    except RuntimeError:
        if len(lines) == 1:
            return [None]
        mid = len(lines) // 2
        return _gnu_as_chunk(lines[:mid], tmp, cfg) + _gnu_as_chunk(lines[mid:], tmp, cfg)


def _gnu_as_once(lines, tmp, cfg):
    """One file, one label per line; addresses from the symbol table, errors from stderr."""
    march, tool, fix, header = cfg
    src = os.path.join(tmp, "all.s")
    obj = os.path.join(tmp, "all.o")
    binf = os.path.join(tmp, "all.bin")
    with open(src, "w") as f:
        f.write(header)
        for i, line in enumerate(lines):
            # branch targets are written relative to the line's own label so that per-line and
            # whole-file assembly agree
            f.write(f"L{i}: {fix(line, f'L{i}')}\n")
        f.write(f"L{len(lines)}:\n")
    if os.path.exists(obj):
        os.remove(obj)
    flags = ["-Z", f"-march={march}"] if tool.startswith("z80") else march.split()
    r = subprocess.run([f"{tool}-as", *flags, "-o", obj, src], capture_output=True, text=True)
    if "Internal error" in r.stderr or not os.path.exists(obj):
        raise RuntimeError(r.stderr[-300:])
    bad = set()
    for m in re.finditer(r"all\.s:(\d+): Error", r.stderr):
        bad.add(int(m.group(1)) - 1)
    subprocess.run([f"{tool}-objcopy", "-j", ".text", "-O", "binary", obj, binf], check=True)
    data = open(binf, "rb").read()
    nm = subprocess.run([f"{tool}-nm", obj], capture_output=True, text=True).stdout
    addr = {}
    for line in nm.splitlines():
        parts = line.split()
        if len(parts) == 3 and parts[2].startswith("L"):
            addr[int(parts[2][1:])] = int(parts[0], 16)
    # relocations mark operands GNU as took as (undefined) symbols, e.g. `ld a,nz`
    relocs = []
    dump = subprocess.run([f"{tool}-objdump", "-r", obj], capture_output=True, text=True).stdout
    for line in dump.splitlines():
        m = re.match(r"^([0-9a-f]{8})\s+\S+\s+(\S+)", line)
        if m:
            relocs.append(int(m.group(1), 16))
    out = []
    present = sorted(addr)
    for i in range(len(lines)):
        nxt = next((j for j in present if j > i), None)
        has_reloc = i in addr and nxt is not None and any(addr[i] <= r < addr[nxt] for r in relocs)
        # a missing label means the reference mis-parsed the line (e.g. a stray quote)
        if i in bad or has_reloc or i not in addr or nxt != i + 1:
            out.append(None)
        else:
            out.append(data[addr[i]:addr[nxt]])
    return out


def _rgbasm_one(args):
    i, line, tmp = args
    src = os.path.join(tmp, f"g{i}.s")
    obj = os.path.join(tmp, f"g{i}.o")
    binf = os.path.join(tmp, f"g{i}.gb")
    # rgbasm: [mem] instead of (mem), $hex instead of 0x
    rgb = re.sub(r"\(([^()]*)\)", r"[\1]", line).replace("0x", "$")
    with open(src, "w") as f:
        f.write(f'SECTION "t", ROM0[$0]\n{rgb}\n')
    r = subprocess.run(["rgbasm", "-o", obj, src], capture_output=True, text=True)
    if r.returncode != 0:
        return None
    r = subprocess.run(["rgblink", "-x", "-o", binf, obj], capture_output=True, text=True)
    if r.returncode != 0:
        return None
    return open(binf, "rb").read()


def ref_rgbasm(lines, tmp):
    from multiprocessing import Pool

    with Pool(os.cpu_count()) as pool:
        return pool.map(_rgbasm_one, [(i, l, tmp) for i, l in enumerate(lines)], chunksize=64)


BRANCH = re.compile(r"^(jr|djnz)\s+((?:nz|z|nc|c),)?(0x[0-9a-f]+)$", re.I)


def fix_branch(line, label):
    m = BRANCH.match(line)
    if not m:
        return line
    return f"{m.group(1)} {m.group(2) or ''}{label}+{m.group(3)}"


M68K_BRANCH = re.compile(r"^(b\w+(?:\.\w)?\s+|db\w+(?:\.\w)?\s+d\d,)(-?0x[0-9a-f]+)$", re.I)
M68K_PCREL = re.compile(r"(-?0x[0-9a-f]+)(\(pc)", re.I)


ARM_TARGET = re.compile(r"^(b\w*|bl\w*|adr\w*\s+r\d+,|ldr\w*\s+r\d+,)\s*(-?0x[0-9a-f]+)$", re.I)


def fix_arm(line, label):
    """Branch and PC-relative operands are target addresses for necro (each line sits at 0)."""
    m = ARM_TARGET.match(line)
    if m:
        return f"{m.group(1)} {label}+{m.group(2)}"
    return line


MIPS_TARGET = re.compile(r"^(b\w*\s+(?:[^,]+,){0,2})\s*(-?0x[0-9a-f]+)$", re.I)


def fix_mips(line, label):
    """Branch operands are target addresses for necro (each line sits at 0)."""
    m = MIPS_TARGET.match(line)
    if m and not line.startswith("break"):
        return f"{m.group(1)}{label}+{m.group(2)}"
    return line


def fix_m68k(line, label):
    """Branch and PC-relative operands are target addresses for necro (each line sits at 0)."""
    m = M68K_BRANCH.match(line)
    if m:
        return f"{m.group(1)}{label}+{m.group(2)}"
    return M68K_PCREL.sub(lambda m: f"{label}+{m.group(1)}{m.group(2)}", line)


# ---------------------------------------------------------------------------- comparison

CPUS = {
    "6502": (gen_6502, lambda lines, tmp: ref_ca65(lines, tmp), "6502"),
    "z80": (gen_z80, lambda lines, tmp: ref_gnu_as(lines, tmp, "z80+xyhl+sli+xdcb"), "z80"),
    "gbz80": (gen_gbz80, lambda lines, tmp: ref_rgbasm(lines, tmp), "lr35902"),
    "m68k": (gen_m68k, lambda lines, tmp: ref_gnu_as(lines, tmp, "-m68000 --register-prefix-optional", tool="m68k-linux-gnu",
                                                       fix=fix_m68k), "68000"),
    "arm": (gen_arm, lambda lines, tmp: ref_gnu_as(lines, tmp, "-mcpu=arm7tdmi", tool="arm-none-eabi", fix=fix_arm,
                                                    header=".arm\n.syntax divided\n"), "arm"),
    "mips": (gen_mips, lambda lines, tmp: ref_gnu_as(lines, tmp, "-march=r3000 -EL -mabi=32 -mno-shared -call_nonpic -O0",
                                                      tool="mips-linux-gnu", fix=fix_mips, header=".set noreorder\n"), "mips"),
    "thumb": (gen_thumb, lambda lines, tmp: ref_gnu_as(lines, tmp, "-mcpu=arm7tdmi", tool="arm-none-eabi", fix=fix_arm,
                                                        header=".thumb\n.syntax divided\n"), "thumb"),
}

# Forms necroassembler accepts on purpose although the reference rejects them.
ALLOWED_EXTRA = {
    "6502": [r"^\w+$"],  # e.g. ASL with no operand (accumulator)
    "z80": [
        r"^(sub|and|xor|or|cp) a,",  # explicit accumulator
        r"^(add|adc|sbc) [^,]+$",  # implicit accumulator (sjasmplus, pasmo)
        r"^jp (hl|ix|iy)$",
        r"^in \(c\)$",
        r"^in f,\(c\)$",  # undocumented
    ],
    "m68k": [
        r"^[as]bcd\.b ",  # explicit size (vasm, Devpac)
        r"^exg\.l ",
        r"^movep(\.[wl])? .*\(a\d\)(,|$)",  # (An) as 0(An)
        r"^(s|db)(hs|lo)[ .]",  # Motorola condition aliases GNU as lacks for Scc/DBcc
        r"^(as|ls|ro|rox)[lr](\.[bwl])? d\d$",  # shift a data register by 1 (vasm, Devpac)
    ],
    "arm": [
        r"^bx",  # GNU as attaches an R_ARM_V4BX relocation to every BX on ARMv4T
        r"^str\w* r\d+, -?0x",  # PC-relative stores, like the loads
    ],
    "mips": [
        r"^s[lr][la]v \$\w+,\$\w+$",  # two-operand variable shifts, like the other shifts
        r"^(add|sub|and|or|xor|slt)u? \$\w+,\$\w+,%(hi|lo)\(",  # %hi/%lo pick the immediate form
    ],
    "gbz80": [
        r"^jp \(hl\)$",  # Z80 spelling
        r"^ld (a,\(c\)|\(c\),a)$",  # short for ldh
        r"^ldh (a,\(0x[0-9a-f]{1,2}\)|\(0x[0-9a-f]{1,2}\),a)$",  # ldh with the low byte only (old syntax)
    ],
}

# Forms the reference accepts but that are almost certainly typos; necroassembler rejects them.
ALLOWED_STRICTER = {
    # GNU as treats (n) as a plain number and (c) as c in these positions
    "z80": [r"^ld \((hl|ix[^)]*|iy[^)]*)\),\((c|0x[0-9a-f]+)\)$", r"^ld \(0x[0-9a-f]+\),\((hl|bc|de|sp)\)$"],
    "m68k": [
        r"^(add|sub)q?\.b #[^,]+,a\d$",  # no byte operations on address registers
        r"^b(tst|chg|clr|set)\.b [^,]+,d\d$",  # bit operations on Dn are .L
        r"^b(tst|chg|clr|set)\.l [^,]+,[^d]",  # and on memory .B
    ],
    "mips": [
        r"^divu? \$[1-9]\w*,\$\w+,\$\w+$",  # three-operand division (GNU as macro with checks)
        r"^remu? ",
    ],
    "thumb": [
        r"^(ldr|str)[bh] r\d+, \[(sp|pc)",  # GNU as turns these into word transfers
        r"^b\w* 0x3$",  # odd branch targets
    ],
    "gbz80": [r"^ld \((hl)\),\((c|0x[0-9a-f]+)\)$", r"^ld \(0x[0-9a-f]+\),\((hl|bc|de|sp)\)$"],
}


def run_necro(necro, target, lines, tmp):
    src = os.path.join(tmp, "necro.s")
    with open(src, "w") as f:
        for line in lines:
            f.write(line + "\n")
    r = subprocess.run([necro, "-t", target, "--lines", src], capture_output=True, text=True, check=True)
    out, errors = [], []
    for line in r.stdout.splitlines():
        if line.startswith("ERR"):
            out.append(None)
            errors.append(line[4:])
        else:
            out.append(bytes.fromhex(line.replace(" ", "")))
            errors.append(None)
    assert len(out) == len(lines), (len(out), len(lines))
    return out, errors


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--necro", required=True)
    ap.add_argument("--show", type=int, default=40, help="how many failures to print per category")
    ap.add_argument("--verbose", action="store_true", help="also list lines rejected as stricter than the reference")
    ap.add_argument("cpus", nargs="*", default=list(CPUS))
    args = ap.parse_args()
    failed = False
    for cpu in args.cpus:
        gen, ref, target = CPUS[cpu]
        lines = list(dict.fromkeys(gen()))
        with tempfile.TemporaryDirectory() as tmp:
            ours, errors = run_necro(args.necro, target, lines, tmp)
            theirs = ref(lines, tmp)
        cats = {"match": [], "MISMATCH": [], "MISSING": [], "extra": [], "stricter": [], "both reject": []}
        for line, a, b, e in zip(lines, ours, theirs, errors):
            if a is None and b is None:
                cats["both reject"].append(line)
            elif a is None and any(re.search(p, line, re.I) for p in ALLOWED_STRICTER.get(cpu, [])):
                cats["stricter"].append((line, b))
            elif a is None and "out of range" in e:
                # the reference silently truncates values that do not fit
                cats["stricter"].append((line, b))
            elif a is None:
                cats["MISSING"].append((line, b))
            elif b is None:
                if any(re.search(p, line, re.I) for p in ALLOWED_EXTRA.get(cpu, [])):
                    cats["match"].append(line)
                else:
                    cats["extra"].append((line, a))
            elif a == b:
                cats["match"].append(line)
            else:
                cats["MISMATCH"].append((line, a, b))
        print(f"== {cpu}: {len(lines)} lines: " + ", ".join(f"{k} {len(v)}" for k, v in cats.items()))
        for k in ["MISMATCH", "MISSING", "extra"] + (["stricter"] if args.verbose else []):
            for item in cats[k][: args.show]:
                line, *data = item
                print(f"  {k:8} {line:28} " + "  ".join(d.hex(" ") for d in data))
        if cats["MISMATCH"] or cats["MISSING"] or cats["extra"]:
            failed = True
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
