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


def gen_65816():
    shapes = ["", "a", "#$12", "#$1234", "$12", "$1234", "$123456", "$12,x", "$1234,x", "$123456,x", "$12,y",
              "$1234,y", "$123456,y", "($12)", "($1234)", "($12,x)", "($1234,x)", "($12),y", "[$12]", "[$1234]",
              "[$12],y", "$12,s", "($12,s),y", "a:$12", "f:$12", "z:$1234", "a:$12,x", "f:$12,x", "$01,$02",
              "#$01,#$02", "$10", "$7F", "$80", "$8000", "$FFF0", "x", "($123456)", "[$123456]"]
    mnems = """ORA AND EOR ADC STA LDA CMP SBC ASL ROL LSR ROR INC DEC BIT TSB TRB STZ LDX LDY STX STY CPX CPY
    JMP JML JSR JSL BRL PER PEA PEI MVN MVP BPL BMI BVC BVS BCC BCS BNE BEQ BRA REP SEP COP WDM BRK
    CLC CLD CLI CLV SEC SED SEI DEX DEY INX INY NOP PHA PHB PHD PHK PHP PHX PHY PLA PLB PLD PLP PLX PLY
    RTI RTL RTS STP TAX TAY TCD TCS TDC TSC TSX TXA TXS TXY TYA TYX WAI XBA XCE""".split()
    for m in mnems:
        for s in shapes:
            yield f"{m.lower()} {s}".strip()


SPC_ONE = ["a", "x", "y", "ya", "sp", "psw", "c", "#$12", "$12", "!$1234", "$1234", "$12+x", "$12+y", "!$1234+x",
           "!$1234+y", "(x)", "(x)+", "(y)", "[$12+x]", "[$12]+y", "[!$1234+x]", "$12.3", "$123.5", "/$123.5"]


def gen_spc700():
    zero = "nop clrp setp clrc setc ei di clrv ret reti notc sleep stop brk".split()
    one = """asl rol lsr ror dec inc push pop tset1 tclr1 decw incw jmp call pcall tcall set1 clr1 not1 mul xcn das daa
    bpl bmi bvc bvs bcc bcs bne beq bra""".split()
    two = "mov or and eor cmp adc sbc or1 and1 eor1 mov1 movw cmpw addw subw div cbne dbnz bbs bbc".split()
    targets = ["$10", "$7f", "$80", "$1000", "3", "16", "$ff"]
    for m in zero:
        yield m
    for m in one:
        for o in SPC_ONE + targets:
            yield f"{m} {o}"
    for m in two:
        for a in SPC_ONE:
            for b in SPC_ONE + targets[:3]:
                yield f"{m} {a},{b}"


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


PPC_SIMMS = ["0", "1", "-1", "0x7fff", "0x8000", "-0x8000", "-0x8001", "0xffff", "0x10000",
             "0x12345678@l", "0x12345678@h", "0x12348000@ha", "0x12348000@l"]
PPC_TARGETS = ["0x100", "-0x100", "0x0", "0x7ffc", "0x8000", "-0x8000", "-0x8004", "0x102"]
PPC_LONG_TARGETS = ["0x100", "-0x100", "0x0", "0x1fffffc", "0x2000000", "-0x2000000", "-0x2000004", "0x102"]
PPC_CONDS = "lt le eq ge gt nl ne ng so ns un nu".split()


def gen_ppc():
    gprs = ["r0", "r3", "r31", "sp", "5", "%r7", "r32", "f1", "cr1"]
    # integer arithmetic
    for m in ["addi", "addis", "addic", "addic.", "subfic", "mulli", "subi", "subis", "subic", "subic."]:
        for v in PPC_SIMMS:
            yield f"{m} r3,r4,{v}"
        yield f"{m} r3,r0,5"
        yield f"{m} r3,5"
    for m in ["li", "lis"]:
        for v in PPC_SIMMS:
            yield f"{m} r3,{v}"
    for o in ["8(r4)", "-8(r0)", "0x8000(r4)", "(r4)", "0x12345678@l(r4)"]:
        yield f"la r3,{o}"
    xo = ["add", "addc", "adde", "subf", "subfc", "subfe", "mullw", "divw", "divwu", "sub", "subc"]
    for m in xo:
        for s in ["", ".", "o", "o."]:
            yield f"{m}{s} r3,r4,r5"
        for r in gprs:
            yield f"{m} {r},r4,r5"
        yield f"{m} r3,r4"
    for m in ["neg", "addze", "addme", "subfze", "subfme"]:
        for s in ["", ".", "o", "o."]:
            yield f"{m}{s} r3,r4"
    for m in ["mulhw", "mulhwu"]:
        for s in ["", ".", "o"]:
            yield f"{m}{s} r3,r4,r5"
    # compares and traps
    for m, imm in [("cmpwi", True), ("cmplwi", True), ("cmpw", False), ("cmplw", False)]:
        last = ["0", "-1", "0x7fff", "0x8000", "0xffff", "-0x8000"] if imm else ["r5", "0"]
        for v in last:
            yield f"{m} r4,{v}"
            yield f"{m} cr7,r4,{v}"
            yield f"{m} 3,r4,{v}"
        yield f"{m} cr8,r4,{'5' if imm else 'r5'}"
    for m, last in [("cmpi", "5"), ("cmpli", "5"), ("cmp", "r5"), ("cmpl", "r5")]:
        yield f"{m} cr1,r4,{last}"
        yield f"{m} cr1,0,r4,{last}"
        yield f"{m} 1,1,r4,{last}"
        yield f"{m} r4,{last}"
    yield "trap"
    for t in "lt le eq ge gt nl ne ng llt lle lge lgt lnl lng u".split():
        yield f"tw{t} r3,r4"
        yield f"tw{t}i r3,5"
    for v in ["0", "31", "32"]:
        yield f"tw {v},r3,r4"
        yield f"twi {v},r3,-5"
    # logical, shifts, rotates
    for m in ["ori", "oris", "xori", "xoris", "andi.", "andis."]:
        for v in ["0", "0xffff", "0x10000", "-1", "0x12345678@h", "0x12345678@l"]:
            yield f"{m} r3,r4,{v}"
    yield "nop"
    for m in ["and", "andc", "or", "orc", "xor", "nor", "nand", "eqv", "slw", "srw", "sraw"]:
        for s in ["", ".", "o"]:
            yield f"{m}{s} r3,r4,r5"
    for v in ["0", "31", "32", "-1"]:
        yield f"srawi r3,r4,{v}"
        yield f"srawi. r3,r4,{v}"
    for m in ["cntlzw", "extsb", "extsh", "mr", "not"]:
        yield f"{m} r3,r4"
        yield f"{m}. r3,r4"
    yield "mr r3"
    for m in ["rlwinm", "rlwimi"]:
        for args in ["4,0,31", "0,16,31", "31,31,0", "32,0,31", "4,32,0", "0,0xffff", "0,0xff000000", "0,0xf000000f",
                     "0,0x0ff0f000", "0,0", "0,0xffffffff", "0,1"]:
            yield f"{m} r3,r4,{args}"
            yield f"{m}. r3,r4,{args}"
    for args in ["r5,0,31", "r5,16,31", "r5,0xffff", "r5,0x0f0f"]:
        yield f"rlwnm r3,r4,{args}"
        yield f"rlwnm. r3,r4,{args}"
    yield "rotlw r3,r4,r5"
    yield "rotlw. r3,r4,r5"
    for m in ["rotlwi", "rotrwi", "slwi", "srwi", "clrlwi", "clrrwi"]:
        for v in ["0", "1", "16", "31", "32"]:
            yield f"{m} r3,r4,{v}"
        yield f"{m}. r3,r4,4"
    for m in ["extlwi", "extrwi", "inslwi", "insrwi", "clrlslwi"]:
        for a, b in [("8", "0"), ("8", "16"), ("16", "16"), ("1", "31"), ("32", "0"), ("0", "4"), ("8", "28"), ("4", "8"), ("8", "4")]:
            yield f"{m} r3,r4,{a},{b}"
        yield f"{m}. r3,r4,8,8"
    # loads and stores
    mem = ["8(r4)", "-8(r4)", "0(r0)", "(r4)", "0x7fff(r4)", "0x8000(r4)", "-0x8000(r4)", "-0x8001(r4)",
           "0x12345678@l(r4)", "8(4)", "8(r3)", "8(r31)", "r4", "8"]
    for m in ["lwz", "lbz", "lhz", "lha", "stw", "stb", "sth", "lwzu", "lbzu", "lhzu", "lhau", "stwu", "stbu", "sthu",
              "lmw", "stmw"]:
        for o in mem:
            yield f"{m} r3,{o}"
        yield f"{m} r31,8(r4)"
    for m in ["lfs", "lfd", "stfs", "stfd", "lfsu", "lfdu", "stfsu", "stfdu"]:
        for o in ["8(r4)", "0(r0)", "8(r3)", "-4(r1)"]:
            yield f"{m} f3,{o}"
        yield f"{m} r3,8(r4)"
    for m in ["lwzx", "lbzx", "lhzx", "lhax", "stwx", "stbx", "sthx", "lwzux", "lbzux", "lhzux", "lhaux", "stwux", "stbux",
              "sthux", "lwarx", "stwcx.", "lwbrx", "stwbrx", "lhbrx", "sthbrx", "lswx", "stswx", "eciwx", "ecowx"]:
        for a, b in [("r3", "r4,r5"), ("r3", "r0,r5"), ("r3", "r3,r5"), ("r3", "r4,r3")]:
            yield f"{m} {a},{b}"
    for m in ["lfsx", "lfdx", "stfsx", "stfdx", "lfsux", "lfdux", "stfsux", "stfdux", "stfiwx"]:
        yield f"{m} f3,r4,r5"
        yield f"{m} f3,r0,r5"
    for m in ["lswi", "stswi"]:
        for v in ["1", "4", "31", "32", "0", "33"]:
            yield f"{m} r3,r4,{v}"
    # cache, system, special registers
    for m in ["dcbst", "dcbf", "dcbt", "dcbtst", "dcbi", "dcbz", "icbi", "dcbz_l"]:
        yield f"{m} r3,r4"
        yield f"{m} 0,r4"
    for m in ["sync", "eieio", "isync", "rfi", "sc", "tlbsync"]:
        yield m
    yield "tlbie r4"
    for m in ["mfcr", "mfmsr", "mtmsr", "mtcr"]:
        yield f"{m} r3"
    for v in ["0xff", "0x80", "0", "0x100"]:
        yield f"mtcrf {v},r3"
    yield "mcrxr cr1"
    for v in ["0", "15", "16"]:
        yield f"mfsr r3,{v}"
        yield f"mtsr {v},r3"
    yield "mfsrin r3,r4"
    yield "mtsrin r3,r4"
    for spr in ["1", "8", "9", "272", "287", "912", "1008", "1023", "1024"]:
        yield f"mfspr r3,{spr}"
        yield f"mtspr {spr},r3"
    for n in ["xer", "lr", "ctr", "dsisr", "dar", "dec", "sdr1", "srr0", "srr1", "sprg0", "sprg1", "sprg2", "sprg3", "ear",
              "tbl", "tbu", "pvr"]:
        yield f"mf{n} r3"
        yield f"mt{n} r3"
    for m in ["sprg", "ibatu", "ibatl", "dbatu", "dbatl"]:
        for v in ["0", "3", "4"]:
            yield f"mf{m} r3,{v}"
            yield f"mt{m} {v},r3"
    yield "mftb r3"
    yield "mftbu r3"
    yield "mftb r3,268"
    yield "mftb r3,269"
    # condition register
    yield "mcrf cr1,cr7"
    yield "mcrf 1,7"
    for m in ["crand", "crandc", "creqv", "crnand", "crnor", "cror", "crorc", "crxor"]:
        yield f"{m} 1,2,3"
        yield f"{m} 4*cr1+eq,4*cr7+so,lt"
        yield f"{m} 31,0,32"
    for m in ["crset", "crclr"]:
        yield f"{m} 4*cr2+gt"
    for m in ["crmove", "crnot"]:
        yield f"{m} 1,4*cr3+un"
    # branches
    for m in ["b", "bl"]:
        for t in PPC_LONG_TARGETS:
            yield f"{m} {t}"
    for m in ["ba", "bla"]:
        for t in ["0x100", "0x1fffffc", "0x2000000", "-0x2000000", "0x102"]:
            yield f"{m} {t}"
    for m in ["bc", "bcl"]:
        for bo in ["4", "12", "16", "20", "0", "1", "2", "6", "8", "18", "22", "28"]:
            yield f"{m} {bo},2,0x100"
        for t in PPC_TARGETS:
            yield f"{m} 12,4*cr1+gt,{t}"
    for m in ["bca", "bcla"]:
        yield f"{m} 12,2,0x100"
    for m in ["bclr", "bclrl", "bcctr", "bcctrl"]:
        for bo in ["4", "12", "16", "20", "0", "6"]:
            yield f"{m} {bo},2"
    for m in ["blr", "blrl", "bctr", "bctrl"]:
        yield m
    for c in PPC_CONDS:
        for t in PPC_TARGETS:
            yield f"b{c} {t}"
        yield f"b{c} cr1,0x100"
        yield f"b{c} 7,0x100"
        yield f"b{c}l 0x100"
        yield f"b{c}a 0x100"
        yield f"b{c}la 0x100"
        for h in ["+", "-"]:
            yield f"b{c}{h} 0x100"
            yield f"b{c}{h} -0x100"
            yield f"b{c}{h} cr2,0x0"
            yield f"b{c}lr{h}"
            yield f"b{c}ctr{h} cr1"
        for s in ["lr", "lrl", "ctr", "ctrl"]:
            yield f"b{c}{s}"
            yield f"b{c}{s} cr3"
    for m in ["bdnz", "bdz"]:
        for t in PPC_TARGETS:
            yield f"{m} {t}"
        for s in ["l", "a", "la"]:
            yield f"{m}{s} 0x100"
        for h in ["+", "-"]:
            yield f"{m}{h} 0x100"
            yield f"{m}{h} -0x100"
            yield f"{m}lr{h}"
        yield f"{m}lr"
        yield f"{m}lrl"
        yield f"{m}ctr"
    for m in ["bdnzt", "bdnzf", "bdzt", "bdzf", "bt", "bf"]:
        yield f"{m} 4*cr1+eq,0x100"
        yield f"{m} gt,-0x100"
        yield f"{m}l 2,0x100"
        yield f"{m}a 2,0x100"
        yield f"{m}+ 2,0x100"
        yield f"{m}- 2,0x100"
        yield f"{m}lr 2"
        yield f"{m}lrl 2"
        yield f"{m}ctr 2"
        yield f"{m}ctrl 2"
    # floating point
    for m in ["fadd", "fsub", "fdiv", "fadds", "fsubs", "fdivs"]:
        yield f"{m} f1,f2,f3"
        yield f"{m}. f1,f2,f3"
        yield f"{m} f1,r2,f3"
    for m in ["fmul", "fmuls"]:
        yield f"{m} f1,f2,f3"
        yield f"{m}. f1,f2,f3"
    for m in ["fmadd", "fmsub", "fnmadd", "fnmsub", "fmadds", "fmsubs", "fnmadds", "fnmsubs", "fsel"]:
        yield f"{m} f1,f2,f3,f4"
        yield f"{m}. f1,f2,f3,f4"
    for m in ["fres", "frsqrte", "frsp", "fctiw", "fctiwz", "fneg", "fmr", "fnabs", "fabs"]:
        yield f"{m} f1,f2"
        yield f"{m}. f1,f2"
    for m in ["fcmpu", "fcmpo"]:
        yield f"{m} cr1,f2,f3"
        yield f"{m} 7,f2,f3"
    yield "mffs f1"
    yield "mffs. f1"
    yield "mcrfs cr1,cr2"
    for m in ["mtfsb0", "mtfsb1"]:
        yield f"{m} 31"
        yield f"{m}. 4"
    yield "mtfsfi cr1,15"
    yield "mtfsfi. 7,0"
    yield "mtfsfi 1,16"
    yield "mtfsf 0xff,f1"
    yield "mtfsf. 0x0f,f1"
    # paired singles
    for m in ["ps_add", "ps_sub", "ps_div", "ps_merge00", "ps_merge01", "ps_merge10", "ps_merge11"]:
        yield f"{m} f1,f2,f3"
        yield f"{m}. f1,f2,f3"
    for m in ["ps_mul", "ps_muls0", "ps_muls1"]:
        yield f"{m} f1,f2,f3"
        yield f"{m}. f1,f2,f3"
    for m in ["ps_madd", "ps_msub", "ps_nmadd", "ps_nmsub", "ps_sel", "ps_sum0", "ps_sum1", "ps_madds0", "ps_madds1"]:
        yield f"{m} f1,f2,f3,f4"
        yield f"{m}. f1,f2,f3,f4"
    for m in ["ps_neg", "ps_mr", "ps_nabs", "ps_abs", "ps_res", "ps_rsqrte"]:
        yield f"{m} f1,f2"
        yield f"{m}. f1,f2"
    for m in ["ps_cmpu0", "ps_cmpo0", "ps_cmpu1", "ps_cmpo1"]:
        yield f"{m} cr1,f2,f3"
    for m in ["psq_l", "psq_lu", "psq_st", "psq_stu"]:
        for o in ["8(r3)", "-8(r3)", "0(r0)", "2047(r3)", "2048(r3)", "-2048(r3)"]:
            yield f"{m} f1,{o},0,0"
        yield f"{m} f1,8(r3),1,7"
        yield f"{m} f1,8(r3),2,0"
        yield f"{m} f1,8(r3),0,8"
    for m in ["psq_lx", "psq_stx", "psq_lux", "psq_stux"]:
        yield f"{m} f1,r3,r4,0,0"
        yield f"{m} f1,r3,r4,1,7"
        yield f"{m} f1,r0,r4,0,0"
    for bad in ["add r3,r4,r5,r6", "lwz r3", "add 32,r4,r5", "lwz r3,8(r4", "nop r3", "b+ 0x100", "blr r3"]:
        yield bad


X86_R8 = ["al", "bl", "ah", "cl"]
X86_R16 = ["ax", "bx", "sp", "si", "dx"]
X86_SREG = ["es", "cs", "ds"]
X86_MEM = ["[bx]", "[bp]", "[si]", "[di]", "[bx+si]", "[bp+di+4]", "[bx+300]", "[si-2]", "[1234h]", "[es:bx]",
           "[bp+si-129]", "[cs:1234h]", "[di+0x7f]", "[bx+0x80]", "[bx+si+0]", "[si+bx]", "[ss:bp+2]"]
X86_SIZED = ["byte [bx]", "word [bx]", "byte [1234h]", "word [bp+2]", "byte [es:di]", "word es:[di]"]
X86_BAD_MEM = ["[ax]", "[bx+bp]", "[si+di]", "[bx-si]", "[cx]"]
X86_IMM = ["0", "1", "5", "-1", "0x7f", "0x80", "-128", "-129", "0xff", "0x100", "0xffff", "1000", "-32768", "0x10000"]
X86_TARGETS = ["0x10", "-0x10", "0x81", "0x82", "-0x7e", "-0x7f", "0x1000", "$"]


def gen_8086():
    out = []
    dsts = X86_R8 + X86_R16 + X86_MEM + X86_SIZED + X86_BAD_MEM + X86_SREG
    srcs = X86_R8 + X86_R16 + X86_MEM[:6] + X86_SIZED + X86_SREG + X86_IMM
    for m in ["add", "or", "adc", "sbb", "and", "sub", "xor", "cmp", "mov", "test", "xchg"]:
        for d in dsts:
            for s in srcs:
                out.append(f"{m} {d}, {s}")
    for m in ["rol", "ror", "rcl", "rcr", "shl", "sal", "shr", "sar"]:
        for d in X86_R8 + X86_R16 + X86_MEM[:4] + X86_SIZED:
            for s in ["1", "cl", "2", "al"]:
                out.append(f"{m} {d}, {s}")
    for m in ["not", "neg", "mul", "imul", "div", "idiv", "inc", "dec", "push", "pop"]:
        for d in X86_R8 + X86_R16 + X86_MEM + X86_SIZED + X86_SREG + ["ss", "5", "1000"]:
            out.append(f"{m} {d}")
    for m in ["lea", "lds", "les"]:
        for d in X86_R16 + ["al"]:
            for s in X86_MEM + ["bx", "word [bx]", "dword [bx]", "5"]:
                out.append(f"{m} {d}, {s}")
    jcc = ("jo jno jb jc jnae jnb jnc jae je jz jne jnz jbe jna ja jnbe js jns jp jpe jnp jpo jl jnge jge jnl "
           "jle jng jg jnle loop loope loopz loopne loopnz jcxz").split()
    for m in jcc:
        for t in X86_TARGETS + ["short 0x10", "near 0x10"]:
            out.append(f"{m} {t}")
    for m in ["jmp", "call"]:
        for t in X86_TARGETS + ["short 0x10", "near 0x10", "short 0x1000", "1234h:5678h", "far 1234h:5678h", "ax",
                                "si", "al", "[bx]", "word [bx]", "far [bx]", "far [1234h]", "[es:bx+si]", "near [bx]",
                                "dword [bx]"]:
            out.append(f"{m} {t}")
    for m in ["ret", "retn", "retf"]:
        out += [m, f"{m} 4", f"{m} 0xffff", f"{m} ax"]
    for v in ["0", "3", "0x21", "255", "256", "-1", "al"]:
        out.append(f"int {v}")
    for m in ["aam", "aad"]:
        out += [m, f"{m} 10", f"{m} 16", f"{m} 0x100"]
    for a in ["al", "ax", "bl"]:
        for p in ["dx", "0x60", "0xff", "0x100", "cx"]:
            out += [f"in {a}, {p}", f"out {p}, {a}"]
    simple = ("nop hlt cmc clc stc cli sti cld std pushf popf sahf lahf cbw cwd daa das aaa aas xlat xlatb wait "
              "fwait int3 into iret movsb movsw cmpsb cmpsw stosb stosw lodsb lodsw scasb scasw").split()
    out += simple + [f"{m} ax" for m in simple[:6]]
    for p in ["rep", "repe", "repz", "repne", "repnz", "lock", "es", "cs", "ss", "ds"]:
        out += [p, f"{p} movsb", f"{p} lodsw", f"{p} scasb"]
    out += ["lock xchg [bx], ax", "lock add word [bx], 5", "rep stosw"]
    return out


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


def ref_ca65_816(lines, tmp):
    """ca65 with .setcpu "65816", one line per file, in parallel."""
    import concurrent.futures
    cfg = os.path.join(tmp, "ld.cfg")
    with open(cfg, "w") as f:
        f.write(LD65_CFG)

    def one(i):
        src, obj, binf = (os.path.join(tmp, f"w{i}.{e}") for e in ("s", "o", "bin"))
        with open(src, "w") as f:
            f.write(f'.setcpu "65816"\n.org 0\n{lines[i]}\n')
        if subprocess.run(["ca65", "-o", obj, src], capture_output=True).returncode != 0:
            return None
        if subprocess.run(["ld65", "-C", cfg, "-o", binf, obj], capture_output=True).returncode != 0:
            return None
        return open(binf, "rb").read()

    with concurrent.futures.ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        return list(pool.map(one, range(len(lines))))


WLA_HEADER = """.MEMORYMAP
DEFAULTSLOT 0
SLOT 0 $0000 $10000
.ENDME
.ROMBANKSIZE $10000
.ROMBANKS 1
.BANK 0 SLOT 0
.ORG 0
"""
SPC_BRANCH = re.compile(r"^((?:b\w+|cbne|dbnz)\s+(?:.*,)?)(\$[0-9a-f]+|\d+)$")


def ref_wla_spc700(lines, tmp):
    """wla-spc700 and wlalink, one line per file, in parallel. WLA takes a number given to a
    branch as the displacement, so the target becomes relative to a label on the line."""
    import concurrent.futures

    def one(i):
        src, obj, lnk, binf = (os.path.join(tmp, f"s{i}.{e}") for e in ("s", "o", "lnk", "bin"))
        line = SPC_BRANCH.sub(lambda m: f"{m.group(1)}__l+({m.group(2)})", lines[i])
        with open(src, "w") as f:
            f.write(WLA_HEADER + "__l:\n" + line + "\n")
        with open(lnk, "w") as f:
            f.write(f"[objects]\n{obj}\n")
        if subprocess.run(["wla-spc700", "-o", obj, src], capture_output=True).returncode != 0:
            return None
        if subprocess.run(["wlalink", "-b", lnk, binf], capture_output=True).returncode != 0:
            return None
        return open(binf, "rb").read()

    with concurrent.futures.ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        return list(pool.map(one, range(len(lines))))


def ref_nasm(lines, tmp, chunk=400):
    """Bytes come from the listing. NASM stops at the first lines with errors, so those are
    dropped and the rest assembled again."""
    out = [None] * len(lines)
    for start in range(0, len(lines), chunk):
        todo = list(range(start, min(start + chunk, len(lines))))
        while todo:
            src, lst, binf = (os.path.join(tmp, n) for n in ("n.asm", "n.lst", "n.bin"))
            where = {}
            text = ["bits 16", "cpu 8086"]
            for k, i in enumerate(todo):
                # necro puts every line at 0: a numeric branch target becomes relative to the line
                text.append(f"__l{k}:")
                text.append(re.sub(r"^((?:j\w+|loop\w*|call)\s+(?:short\s+|near\s+)?)(-?(?:0x[0-9a-f]+|\d+))$",
                                   lambda m: f"{m.group(1)}__l{k}+({m.group(2)})", lines[i]))
                where[len(text)] = i
            with open(src, "w") as f:
                f.write("\n".join(text) + "\n")
            r = subprocess.run(["nasm", "-f", "bin", "-w-all", "-l", lst, "-o", binf, src], capture_output=True, text=True)
            if r.returncode != 0:
                bad = {where[int(m.group(1))] for m in re.finditer(r"^[^:]+:(\d+): error", r.stderr, re.M) if int(m.group(1)) in where}
                if not bad:  # an error not tied to a line: try them one by one
                    if len(todo) == 1:
                        break
                    for i in todo:
                        out[i] = ref_nasm([lines[i]], tmp)[0]
                    break
                todo = [i for i in todo if i not in bad]
                continue
            got = {}
            for row in open(lst, errors="replace"):
                m = re.match(r"^\s*(\d+)\s+[0-9A-F]{8}\s+([0-9A-F]+)", row)
                if m and int(m.group(1)) in where:
                    got[where[int(m.group(1))]] = got.get(where[int(m.group(1))], b"") + bytes.fromhex(m.group(2))
            for i in todo:
                out[i] = got.get(i, b"")
            break
    return out


def gen_sh2():
    regs = ["r0", "r1", "r15", "sp", "r16", "pc", "gbr"]
    two = ["mov", "add", "addc", "addv", "cmp/eq", "cmp/hs", "cmp/ge", "cmp/hi", "cmp/gt", "cmp/str", "div1", "div0s",
           "dmuls.l", "dmulu.l", "exts.b", "exts.w", "extu.b", "extu.w", "mul.l", "muls.w", "mulu.w", "muls", "mulu",
           "neg", "negc", "sub", "subc", "subv", "and", "not", "or", "tst", "xor", "swap.b", "swap.w", "xtrct"]
    for m in two:
        for a, b in [("r1", "r2"), ("r15", "r0"), ("r0", "r15"), ("sp", "r3")]:
            yield f"{m} {a},{b}"
        yield f"{m} r1"
        yield f"{m} @r1,r2"
    imms = ["0", "1", "-1", "127", "-128", "255", "256", "-129", "0x7f"]
    for m in ["mov", "add"]:
        for v in imms:
            yield f"{m} #{v},r3"
        yield f"{m} #1,@r3"
    for m in ["cmp/eq", "and", "or", "tst", "xor"]:
        for v in imms:
            yield f"{m} #{v},r0"
        yield f"{m} #1,r1"
    for m in ["and.b", "or.b", "tst.b", "xor.b"]:
        for v in ["0", "255", "256", "-1"]:
            yield f"{m} #{v},@(r0,gbr)"
        yield f"{m} #1,@(r1,gbr)"
    for v in ["0", "255", "256", "-1"]:
        yield f"trapa #{v}"
    for s in ["b", "w", "l"]:
        yield f"mov.{s} r1,@r2"
        yield f"mov.{s} @r1,r2"
        yield f"mov.{s} r1,@-r2"
        yield f"mov.{s} @r1+,r2"
        yield f"mov.{s} r1,@(r0,r2)"
        yield f"mov.{s} @(r0,r1),r2"
        yield f"mov.{s} r1,@r2+"
        yield f"mov.{s} @-r1,r2"
        for d in ["0", "1", "2", "4", "6", "15", "30", "60", "64", "-4", "255", "510", "1020", "1024"]:
            yield f"mov.{s} r0,@({d},r2)"
            yield f"mov.{s} @({d},r2),r0"
            yield f"mov.{s} r1,@({d},r2)"
            yield f"mov.{s} @({d},r1),r2"
            yield f"mov.{s} r0,@({d},gbr)"
            yield f"mov.{s} @({d},gbr),r0"
        yield f"mov.{s} r1,@(4,gbr)"
        yield f"mov.{s} @(r0,gbr),r1"
    one = ["movt", "cmp/pz", "cmp/pl", "dt", "rotl", "rotr", "rotcl", "rotcr", "shal", "shar", "shll", "shlr", "shll2",
           "shlr2", "shll8", "shlr8", "shll16", "shlr16", "braf", "bsrf"]
    for m in one:
        for r in ["r0", "r7", "r15"]:
            yield f"{m} {r}"
        yield f"{m} r1,r2"
        yield f"{m} @r1"
    for m in ["jmp", "jsr", "tas.b"]:
        yield f"{m} @r3"
        yield f"{m} r3"
    for m in ["mac.l", "mac.w", "mac"]:
        yield f"{m} @r1+,@r2+"
        yield f"{m} @r1,@r2"
    for m in ["div0u", "rts", "clrmac", "clrt", "sett", "nop", "rte", "sleep"]:
        yield m
        yield f"{m} r1"
    for c in ["sr", "gbr", "vbr"]:
        yield f"ldc r3,{c}"
        yield f"ldc.l @r3+,{c}"
        yield f"stc {c},r3"
        yield f"stc.l {c},@-r3"
    for c in ["mach", "macl", "pr"]:
        yield f"lds r3,{c}"
        yield f"lds.l @r3+,{c}"
        yield f"sts {c},r3"
        yield f"sts.l {c},@-r3"
    yield "ldc r3,mach"
    yield "sts sr,r3"
    # branches (targets relative to the line)
    for m in ["bf", "bt", "bf/s", "bt/s"]:
        for t in ["0x0", "0x4", "0x2", "0x3", "0x102", "0x104", "-0xfc", "-0xfe", "0x200"]:
            yield f"{m} {t}"
    for m in ["bra", "bsr"]:
        for t in ["0x4", "0x0", "0x1002", "0x1004", "-0xffc", "-0xffe", "0x3"]:
            yield f"{m} {t}"
    # PC-relative loads
    for m in ["mov.l", "mova"]:
        reg = "r0" if m == "mova" else "r5"
        for t in ["0x4", "0x8", "0x6", "0x400", "0x404", "0x0", "0x2"]:
            yield f"{m} {t},{reg}"
        for d in ["4", "8", "1020", "1024", "6"]:
            yield f"{m} @({d},pc),{reg}"
    for t in ["0x4", "0x6", "0x202", "0x204", "0x5", "0x0"]:
        yield f"mov.w {t},r5"
    for d in ["4", "6", "510", "512"]:
        yield f"mov.w @({d},pc),r5"
    yield "mova 0x8,r1"
    yield "mov.b 0x8,r1"


def ref_gnu_as(lines, tmp, march, chunk=500, tool="z80-unknown-coff", fix=None, header="", align=0):
    """Assembles in chunks; a chunk that crashes GNU as is split until single lines remain.

    With `align`, every line starts at a multiple of that many bytes, like necro's line at
    address 0 (for PC-relative forms that depend on the address, as SH's mov.l)."""
    # A quote (af') can make GNU as misnumber the lines after it, so such lines go alone.
    out = [None] * len(lines)
    plain = [i for i, l in enumerate(lines) if "'" not in l]
    quoted = [i for i, l in enumerate(lines) if "'" in l]
    cfg = (march, tool, fix or fix_branch, header, align)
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
    march, tool, fix, header, align = cfg
    src = os.path.join(tmp, "all.s")
    obj = os.path.join(tmp, "all.o")
    binf = os.path.join(tmp, "all.bin")
    with open(src, "w") as f:
        f.write(header)
        for i, line in enumerate(lines):
            # branch targets are written relative to the line's own label so that per-line and
            # whole-file assembly agree
            if align:
                # the line ends at E{i}; the padding after it is not part of it
                f.write(f".balign {align}\nL{i}: {fix(line, f'L{i}')}\nE{i}:\n")
            else:
                f.write(f"L{i}: {fix(line, f'L{i}')}\n")
        f.write(f".balign {align or 1}\nL{len(lines)}:\n")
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
    addr, end = {}, {}
    for line in nm.splitlines():
        parts = line.split()
        if len(parts) == 3 and parts[2][:1] in "LE" and parts[2][1:].isdigit():
            (addr if parts[2][0] == "L" else end)[int(parts[2][1:])] = int(parts[0], 16)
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
            out.append(data[addr[i]:end.get(i, addr[nxt])])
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


PPC_TARGET = re.compile(r"^(b\w*?)([+-]?)(\s+(?:[^,]+,)*)\s*(-?0x[0-9a-f]+)$", re.I)


def fix_ppc(line, label):
    """Branch operands are target addresses for necro (each line sits at 0); `a` forms are absolute."""
    m = PPC_TARGET.match(line)
    if m and not m.group(1).endswith("a"):
        return f"{m.group(1)}{m.group(2)}{m.group(3)}{label}+{m.group(4)}"
    return line


SH2_TARGET = re.compile(r"^(b[a-z/]*\s+|mov\.[wl]\s+|mova\s+)(-?0x[0-9a-f]+)(,r\d+)?$", re.I)


def fix_sh2(line, label):
    """Branch and PC-relative operands are target addresses for necro (each line sits at 0)."""
    m = SH2_TARGET.match(line)
    if m:
        return f"{m.group(1)}{label}+{m.group(2)}{m.group(3) or ''}"
    return line


def fix_m68k(line, label):
    """Branch and PC-relative operands are target addresses for necro (each line sits at 0)."""
    m = M68K_BRANCH.match(line)
    if m:
        return f"{m.group(1)}{label}+{m.group(2)}"
    return M68K_PCREL.sub(lambda m: f"{label}+{m.group(1)}{m.group(2)}", line)


# ---------------------------------------------------------------------------- comparison

CPUS = {
    "spc700": (gen_spc700, ref_wla_spc700, "spc700"),
    "65816": (gen_65816, ref_ca65_816, "65816"),
    "8086": (gen_8086, lambda lines, tmp: ref_nasm(lines, tmp), "8086"),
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
    "ppc": (gen_ppc, lambda lines, tmp: ref_gnu_as(lines, tmp, "-mgekko -mregnames -mbig", tool="powerpc-linux-gnu",
                                                    fix=fix_ppc), "ppc"),
    "sh2": (gen_sh2, lambda lines, tmp: ref_gnu_as(lines, tmp, "--isa=sh2 -big", tool="sh-elf", fix=fix_sh2, align=4), "sh2"),
}

# Forms necroassembler accepts on purpose although the reference rejects them.
ALLOWED_EXTRA = {
    "spc700": [
        r"\$[0-9a-f]{3,}(?!\.)",  # a plain address above $FF can only be absolute: no ! needed
        r"^(jmp|call|tset1|tclr1) [^!]",  # and these only have absolute forms
    ],
    "65816": [r"^(cop|wdm|brk) (#|\()"],  # a signature byte written as an immediate
    "8086": [
        r"^(push|pop) \[",  # memory is always a word: no size needed
        r"^l[de]s \w+, (word|dword) ",  # the size of the pointer, when given
        r"^(loop\w*|jcxz) short ",  # these only have a short form
        r"^(jmp|call) far \w+:\w+$",  # explicit far on a direct far jump
    ],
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
    "ppc": [
        r"^mftbu? ",  # the 750 has mftb, but GNU as -mgekko only knows it for other CPUs
    ],
    "sh2": [r"^mac @"],  # MAC.W without its size, as in the Hitachi manual
    "gbz80": [
        r"^jp \(hl\)$",  # Z80 spelling
        r"^ld (a,\(c\)|\(c\),a)$",  # short for ldh
        r"^ldh (a,\(0x[0-9a-f]{1,2}\)|\(0x[0-9a-f]{1,2}\),a)$",  # ldh with the low byte only (old syntax)
    ],
}

# Forms the reference accepts but that are almost certainly typos; necroassembler rejects them.
ALLOWED_STRICTER = {
    "8086": [
        r"^pop cs$",  # 0F is the two-byte prefix from the 80286 on
        r"^lea \w+, -?\w+$",  # NASM reads a bare number as an address
    ],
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
    "ppc": [
        # GNU as takes any register name for any register operand (`add f1,r4,r5`)
        r"^(add|sub|mul|div)\w* (f|cr)\d",
        r"^(lf|stf)\w* r\d",
        r"^f\w+ f\d+,r\d",
        r"^blr r\d",
    ],
    "thumb": [
        r"^(ldr|str)[bh] r\d+, \[(sp|pc)",  # GNU as turns these into word transfers
        r"^b\w* 0x3$",  # odd branch targets
    ],
    "gbz80": [r"^ld \((hl)\),\((c|0x[0-9a-f]+)\)$", r"^ld \(0x[0-9a-f]+\),\((hl|bc|de|sp)\)$"],
    "sh2": [
        r"#-129,",  # GNU as truncates out-of-range immediates
        r"@\(-\d+,gbr\)",  # and wraps negative displacements
        r"^b[ft](/s)? ",  # and turns far conditional branches into a longer sequence
        r"^(b\S*|mov\.w) -?0x[0-9a-f]*[13579bdf](,r\d+)?$",  # odd targets: GNU as drops bit 0
    ],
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
    ap.add_argument("--rejected", action="store_true", help="also list lines both assemblers reject")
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
        if args.rejected:
            for line in cats["both reject"]:
                print(f"  rejected {line}")
        for k in ["MISMATCH", "MISSING", "extra"] + (["stricter"] if args.verbose else []):
            for item in cats[k][: args.show]:
                line, *data = item
                print(f"  {k:8} {line:28} " + "  ".join(d.hex(" ") for d in data))
        if cats["MISMATCH"] or cats["MISSING"] or cats["extra"]:
            failed = True
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
