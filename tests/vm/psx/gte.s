# necro-vm test: the GTE. Every command, with each sf/lm and every MVMVA matrix, vector and
# translation, runs on fixed edge cases (saturation at each limit, MAC overflow both ways, the
# divide's overflow, SZ3 = 0, MVMVA's far-colour quirk, a function that is no command) and on
# inputs from a seeded xorshift generator. Each case writes all 64 registers, runs its command and
# stores all 64 registers (FLAG last) at OUT, 256 bytes a case, which compare.py checks against
# MAME. The results worked out by hand in the unit tests are checked here too.

        .include "check.inc"

OUT     = 0x80100000            # 256 bytes a case
SEED    = 0x2545F491
# Command numbers, indexes into `commands`: function + SF + LM, or MVMVA + cv + 4*v + 16*mx + SF + LM
SF      = 64
LM      = 128
MVMVA   = 256
RTPS    = 0x01
NCLIP   = 0x06
OP      = 0x0C
DPCS    = 0x10
NCDS    = 0x13
SQR     = 0x28
AVSZ4   = 0x2E
RTPT    = 0x30
GPF     = 0x3D
GPL     = 0x3E

start:  mfc0    $t0, $12                # SR bit 30: COP2 usable
        lui     $t1, 0x4000
        or      $t0, $t0, $t1
        mtc0    $t0, $12
        la      $s0, OUT

        # RTPS: V0 = (100, -50, 1000) on screen at (260, 70), IR0 = 800h
        la      $a0, p_point
        jal     fixed
        li      $a1, RTPS+SF
        lw      $t0, -256+4*14($s0)
        nop
        expect  $t0, 0x00460104, 1
        lw      $t0, -256+4*8($s0)
        nop
        expect  $t0, 0x800, 2
        lw      $t0, -256+4*63($s0)
        nop
        expect  $t0, 0, 3

        # RTPS: H >= 2 * SZ3, the divide overflows, SX2 is limited to 3FFh
        la      $a0, p_far
        jal     fixed
        li      $a1, RTPS+SF
        lw      $t0, -256+4*14($s0)
        nop
        expect  $t0, 0x007803FF, 4
        lw      $t0, -256+4*63($s0)
        nop
        expect  $t0, 0x80024000, 5

        # RTPS with lm: SZ3 = 0 (from z < 0), no IR3 flag for MAC3 = -100
        la      $a0, p_behind
        jal     fixed
        li      $a1, RTPS+SF+LM
        lw      $t0, -256+4*63($s0)
        nop
        expect  $t0, 0x80060000, 6

        # RTPT: three points, depth cueing from the last
        la      $a0, p_three
        jal     fixed
        li      $a1, RTPT+SF
        lw      $t0, -256+4*12($s0)
        nop
        expect  $t0, 0x00460104, 7
        lw      $t0, -256+4*13($s0)
        nop
        expect  $t0, 0x00AA00D2, 8
        lw      $t0, -256+4*14($s0)
        nop
        expect  $t0, 0x00780023, 9
        lw      $t0, -256+4*8($s0)
        nop
        expect  $t0, 0x600, 10

        # NCLIP: a counter-clockwise triangle
        la      $a0, p_triangle
        jal     fixed
        li      $a1, NCLIP
        lw      $t0, -256+4*24($s0)
        nop
        expect  $t0, 100, 11

        # MVMVA rt*v0+fc: the far colour and the first column are lost
        la      $a0, p_far_colour
        jal     fixed
        li      $a1, MVMVA+SF+2
        lw      $t0, -256+4*25($s0)
        nop
        expect  $t0, 0, 12
        lw      $t0, -256+4*26($s0)
        nop
        expect  $t0, 200, 13
        lw      $t0, -256+4*27($s0)
        nop
        expect  $t0, 300, 14

        # ... and the lost part still sets MAC1's and IR1's flags
        la      $a0, p_far_colour_big
        jal     fixed
        li      $a1, MVMVA+SF+2
        lw      $t0, -256+4*63($s0)
        nop
        expect  $t0, 0xC1000000, 15

        # DPCS: halfway from RGBC to the far colour
        la      $a0, p_cue
        jal     fixed
        li      $a1, DPCS+SF
        lw      $t0, -256+4*22($s0)
        nop
        expect  $t0, 0x078040BF, 16

        # function 2 is no command: FLAG is cleared, nothing else changes (00h and 1Ah are RTPS and
        # DCPL: the random cases cover them)
        la      $a0, p_flag
        jal     fixed
        li      $a1, 2
        lw      $t0, -256+4*63($s0)
        nop
        expect  $t0, 0, 17

        # edge cases checked against MAME only
        la      $a0, p_mac_plus             # MAC1 past +43 bits
        jal     fixed
        li      $a1, MVMVA+SF
        la      $a0, p_mac_minus            # MAC1 past -43 bits
        jal     fixed
        li      $a1, MVMVA
        la      $a0, p_gpl_overflow         # GPL sf=1: MAC SHL 12 overflows inside
        jal     fixed
        li      $a1, GPL+SF
        la      $a0, p_avsz_plus            # MAC0 past +31 bits, OTZ limited to FFFFh
        jal     fixed
        li      $a1, AVSZ4
        la      $a0, p_avsz_minus           # MAC0 past -31 bits, OTZ limited to 0
        jal     fixed
        li      $a1, AVSZ4
        la      $a0, p_squares              # IR1-3 at both limits
        jal     fixed
        li      $a1, SQR
        la      $a0, p_squares
        jal     fixed
        li      $a1, OP+LM
        la      $a0, p_colours              # the colour FIFO at both limits
        jal     fixed
        li      $a1, GPF+SF
        la      $a0, p_screen_edge          # SX2/SY2 at -400h, IR0 at 1000h
        jal     fixed
        li      $a1, RTPS+SF
        la      $a0, p_deep                 # SZ3 limited to FFFFh, IR0 to 0
        jal     fixed
        li      $a1, RTPS
        la      $a0, p_three                # depth cueing with lm: IR limited as if lm=0
        jal     fixed
        li      $a1, NCDS+SF+LM

        # every command number on random registers
        li      $s7, SEED
        move    $s1, $zero
1:      la      $s2, inputs
        li      $s3, 64
2:      sll     $t0, $s7, 13            # xorshift32
        xor     $s7, $s7, $t0
        srl     $t0, $s7, 17
        xor     $s7, $s7, $t0
        sll     $t0, $s7, 5
        xor     $s7, $s7, $t0
        sw      $s7, 0($s2)
        addiu   $s3, $s3, -1
        bnez    $s3, 2b
        addiu   $s2, $s2, 4
        la      $a0, inputs
        jal     run_case
        move    $a1, $s1
        addiu   $s1, $s1, 1
        slti    $t0, $s1, 512
        bnez    $t0, 1b
        nop

        pass
        report_here

# Runs command number $a1 on `base` changed by the (register, value) pairs at $a0, ended by -1.
fixed:  move    $t8, $ra
        la      $t0, base
        la      $t1, inputs
        li      $t2, 64
1:      lw      $t3, 0($t0)
        addiu   $t0, $t0, 4
        sw      $t3, 0($t1)
        addiu   $t2, $t2, -1
        bnez    $t2, 1b
        addiu   $t1, $t1, 4
        li      $t4, -1
2:      lw      $t2, 0($a0)
        lw      $t3, 4($a0)
        beq     $t2, $t4, 3f
        sll     $t2, $t2, 2
        la      $t1, inputs
        addu    $t1, $t1, $t2
        sw      $t3, 0($t1)
        b       2b
        addiu   $a0, $a0, 8
3:      la      $a0, inputs
        jal     run_case
        nop
        jr      $t8
        nop

# Writes the 64 registers from $a0 in order, runs command number $a1 and stores the 64 registers
# at $s0, which moves on by 256.
run_case:
        move    $t9, $ra
        .rept   32, n
        lwc2    n, 4*n($a0)
        .endr
        .rept   32, n
        lw      $t0, 128+4*n($a0)
        nop
        ctc2    $t0, n
        .endr
        la      $t0, commands
        sll     $t1, $a1, 3
        addu    $t0, $t0, $t1
        jalr    $t0
        nop
        .rept   32, n
        swc2    n, 4*n($s0)
        .endr
        .rept   32, n
        cfc2    $t0, n
        nop
        sw      $t0, 128+4*n($s0)
        .endr
        addiu   $s0, $s0, 256
        jr      $t9
        nop

# Command number k: `jr $ra` with the command in its delay slot. 0-255: function k & 63, sf from
# bit 6, lm from bit 7; 256-511: MVMVA, cv from bits 0-1, v from 2-3, mx from 4-5, sf, lm.
commands:
        .rept   256, k
        jr      $ra
        cop2    (k & 63) | ((k >> 6) & 1) << 19 | ((k >> 7) & 1) << 10
        .endr
        .rept   256, k
        jr      $ra
        cop2    0x12 | (k & 63) << 13 | ((k >> 6) & 1) << 19 | ((k >> 7) & 1) << 10
        .endr

# The registers fixed cases start from: RT, LLM and LCM the identity, H = 1000, the screen
# centre at (160, 120), DQA = -80h, DQB = 1.0, ZSF3 = 555h, ZSF4 = 400h.
        .align  2
base:   .word   0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        .word   0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        .word   0x1000, 0, 0x1000, 0, 0x1000, 0, 0, 0
        .word   0x1000, 0, 0x1000, 0, 0x1000, 0, 0, 0
        .word   0x1000, 0, 0x1000, 0, 0x1000, 0, 0, 0
        .word   160 << 16, 120 << 16, 1000, 0xFF80, 0x1000000, 0x555, 0x400, 0

p_point:        .word   0, 0xFFCE0064, 1, 1000, -1
p_far:          .word   0, 2000, 1, 100, -1
p_behind:       .word   0, 0, 1, -100, -1
p_three:        .word   0, 0xFFCE0064, 1, 1000, 2, 0x00640064, 3, 2000, 4, 0x0000FF9C, 5, 800, 8, 0x800, -1
p_triangle:     .word   12, 0, 13, 10, 14, 0x000A0000, -1
p_far_colour:   .word   0, 0x00C80064, 1, 300, 53, 1000, 54, 2000, 55, 3000, -1
p_far_colour_big: .word 0, 0x00C80064, 1, 300, 53, 0x7FFFFFFF, 54, 2000, 55, 3000, -1
p_cue:          .word   6, 0x07808080, 8, 0x800, 53, 0xFF0, 54, 0, 55, 0x800, -1
p_flag:         .word   0, 0x00020001, 9, 5, 63, 0xFFFFFFFF, -1
p_mac_plus:     .word   32, 0x7FFF, 0, 0x7FFF, 37, 0x7FFFFFFF, -1
p_mac_minus:    .word   32, 0x7FFF, 0, 0x8000, 37, 0x80000000, -1
p_gpl_overflow: .word   25, 0x7FFFFFFF, 26, 0x80000000, 9, 0x7FFF, 10, 0x8000, 8, 0x1000, -1
p_avsz_plus:    .word   16, 0xFFFF, 17, 0xFFFF, 18, 0xFFFF, 19, 0xFFFF, 62, 0x7FFF, -1
p_avsz_minus:   .word   16, 0xFFFF, 17, 0xFFFF, 18, 0xFFFF, 19, 0xFFFF, 62, 0x8000, -1
p_squares:      .word   9, 0x7FFF, 10, 0x8000, 11, 0xB505, -1
p_colours:      .word   8, 0x1000, 9, 0x7FFF, 10, 0x8000, 11, 0x0FF0, 6, 0x5A000000, -1
p_screen_edge:  .word   0, 0x8000, 1, 1000, 56, 0x80000000, 60, 0x7FFFFFFF, -1
p_deep:         .word   1, 0x7FFF, 39, 0x7FFFFFFF, 60, 0x80000000, -1

inputs: .space  256
