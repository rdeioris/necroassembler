; PLATFORM psx
; DRIVER psu
; BOOT mips psx_bios.s psu/ps-20a.bin
; BIOS both
; FRAMES 30
; EXPECT $80100000 37 02
; EXPECT $80100004 00 78 56 34 12 F2 FE 00 00 F8
; EXPECT $80100010 11 22 33 44 24 02
; EXPECT $80100018 F0 00 F0 00 09 10 19 64 42
;
# MIPS code on the PlayStation, loaded by tests/emulator/support/psx_bios.s from a PS-X EXE.
# Delay slots are filled by hand. Results go to RAM at RESULT.

        .set    noreorder
RESULT = 0x80100000

start:  la      $s0, RESULT

        li      $t0, 10                 # loop: 10 + 9 + ... + 1
        move    $t1, $zero
loop:   addu    $t1, $t1, $t0
        addiu   $t0, $t0, -1
        bnez    $t0, loop
        nop
        sb      $t1, 0($s0)             # 37

        li      $t2, 1                  # the delay slot runs, the next instruction does not
        b       skip
        addiu   $t2, $t2, 1
        addiu   $t2, $t2, 0x10
skip:   sb      $t2, 1($s0)             # 02

        li      $t0, 0x12345678         # multiply and divide
        li      $t1, 0x100
        multu   $t0, $t1
        mflo    $t2
        mfhi    $t3
        sw      $t2, 4($s0)             # 00 78 56 34
        sb      $t3, 8($s0)             # 12
        li      $t0, -100
        li      $t1, 7
        div     $t0, $t1
        mflo    $t2
        mfhi    $t3
        sb      $t2, 9($s0)             # F2 (-14)
        sb      $t3, 10($s0)            # FE (-2)

        la      $t0, table              # signed and unsigned loads
        lb      $t1, 0($t0)
        lbu     $t2, 0($t0)
        nop                             # load delay
        addu    $t3, $t1, $t2
        sb      $t3, 11($s0)            # 00
        lh      $t4, 2($t0)
        nop
        sra     $t4, $t4, 4
        sh      $t4, 12($s0)            # 00 F8
        ulw     $t5, 5($t0)             # unaligned word
        nop
        sw      $t5, 16($s0)            # 11 22 33 44

        jal     square                  # call, compare macros
        li      $a0, 6                  # argument in the delay slot
        sb      $v0, 20($s0)            # 24
        li      $t0, -5
        li      $t1, 3
        li      $t2, 0
        blt     $t0, $t1, less          # signed: taken
        nop
        ori     $t2, $t2, 1
less:   bltu    $t0, $t1, notless       # unsigned: not taken
        nop
        ori     $t2, $t2, 2
notless:
        sb      $t2, 21($s0)            # 02

        li      $t0, 0xf0f0             # shifts and logic
        sll     $t1, $t0, 8
        xor     $t1, $t1, $t0
        sw      $t1, 24($s0)            # F0 00 F0 00

        mfc0    $t0, $12                # enable the GTE (COP2)
        lui     $t1, 0x4000
        or      $t0, $t0, $t1
        mtc0    $t0, $12
        nop
        nop
        li      $t0, 3                  # SQR: MAC1..3 = IR1..3 squared
        mtc2    $t0, $9
        li      $t0, 4
        mtc2    $t0, $10
        li      $t0, 5
        mtc2    $t0, $11
        nop
        nop
        sqr     0
        mfc2    $t1, $25
        mfc2    $t2, $26
        mfc2    $t3, $27
        nop
        sb      $t1, 28($s0)            # 09
        sb      $t2, 29($s0)            # 10
        sb      $t3, 30($s0)            # 19
        mtc2    $zero, $12              # NCLIP of (0,0) (10,0) (0,10)
        li      $t0, 10
        mtc2    $t0, $13
        lui     $t0, 10
        mtc2    $t0, $14
        nop
        nop
        nclip
        mfc2    $t1, $24
        nop
        sb      $t1, 31($s0)            # 64

        li      $t0, 0x42               # done
        sb      $t0, 32($s0)
done:   b       done
        nop

square: mult    $a0, $a0
        mflo    $v0
        jr      $ra
        nop

table:  .byte   0x80, 0x7f
        .half   0x8001
        .byte   0, 0x11, 0x22, 0x33, 0x44
