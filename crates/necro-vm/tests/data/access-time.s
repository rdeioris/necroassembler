# How long a CPU load takes from each region of the memory map, measured the way ps1-tests'
# cpu/access-time does it on a real console (crates/necro-vm/tests/access_time.rs holds its
# results): a loop of 100 loads, then the same loop without the load, each timed with timer 2 on
# the system clock. For every region and size (8, 16, 32 bits) the pair of counts goes to TABLE:
# the empty loop's, then the loop with loads; the difference / 100 is the cycles a load takes.
# 600Dh at 801F0000h when it is done.

TABLE   = 0x80100000
RESULT  = 0x801F0000

# Times the loop without a load, then with `op` from `base`, and stores both counts.
.macro timed op, base
        li      $v1, base
        sh      $zero, T2_COUNT-IO($fp)
        li      $v0, 100
1:      nop
        addiu   $v0, $v0, -1
        bnez    $v0, 1b
        nop
        lhu     $t0, T2_COUNT-IO($fp)
        nop
        sw      $t0, 0($s0)

        sh      $zero, T2_COUNT-IO($fp)
        li      $v0, 100
2:      nop
        addiu   $v0, $v0, -1
        op      $a0, 0($v1)
        bnez    $v0, 2b
        nop
        lhu     $t0, T2_COUNT-IO($fp)
        nop
        sw      $t0, 4($s0)
        addiu   $s0, $s0, 8
.endmacro

# The three sizes from one region; `word` is where the 32-bit load goes (aligned).
.macro region base, word
        timed   lbu, base
        timed   lhu, base
        timed   lw, word
.endmacro

start:  la      $fp, IO
        la      $s0, TABLE
        sh      $zero, T2_MODE-IO($fp)  # timer 2: system clock, free running

        region  0x80000000, 0x80000000  # RAM
        region  0xBFC00000, 0xBFC00000  # BIOS ROM
        region  0x1F800000, 0x1F800000  # scratchpad
        region  0x1F000000, 0x1F000000  # expansion 1
        region  0x1F802000, 0x1F802000  # expansion 2
        region  0x1FA00000, 0x1FA00000  # expansion 3
        region  0x1F8010F0, 0x1F8010F0  # DPCR
        region  0x1F801044, 0x1F801044  # JOY_STAT
        region  0x1F801054, 0x1F801054  # SIO_STAT
        region  0x1F801060, 0x1F801060  # RAM_SIZE
        region  0x1F801070, 0x1F801070  # I_STAT
        region  0x1F801100, 0x1F801100  # timer 0's counter
        region  0x1F801800, 0x1F801800  # CD-ROM status
        region  0x1F801814, 0x1F801814  # GPUSTAT
        region  0x1F801824, 0x1F801824  # MDEC status
        region  0x1F801DAA, 0x1F801DA8  # SPUCNT (its 32-bit load from the word below)
        region  0xFFFE0130, 0xFFFE0130  # cache control

        li      $t0, 0x600D
        la      $t1, RESULT
        sw      $t0, 0($t1)
hang:   b       hang
        nop
