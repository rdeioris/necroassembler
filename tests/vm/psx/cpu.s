# necro-vm test: the R3000A's instructions. Arithmetic, both delay slots, partial-word loads
# and stores, multiply and divide, including the divide-by-zero results.

        .set    noreorder
        .include "check.inc"

start:  li      $t0, 5
        addiu   $t1, $t0, -7
        expect  $t1, -2, 1
        li      $t2, 0x0F0F
        andi    $t3, $t2, 0x00FF
        expect  $t3, 0x0F, 2
        nor     $t4, $zero, $zero
        expect  $t4, -1, 3
        srl     $t5, $t4, 28
        expect  $t5, 0xF, 4
        slt     $t6, $t4, $zero
        expect  $t6, 1, 5
        sltu    $t6, $t4, $zero
        expect  $t6, 0, 6

        # the branch delay slot runs, the instruction after it doesn't
        li      $t0, 0
        b       1f
        addiu   $t0, $t0, 1
        addiu   $t0, $t0, 10
1:
        expect  $t0, 1, 7

        # jal links past its delay slot, which runs first
        jal     add_one
        li      $v0, 3
        expect  $v0, 4, 8

        # the load delay slot sees the old value
        la      $s0, data
        li      $t0, 1
        lw      $t0, 0($s0)
        move    $t1, $t0
        expect  $t1, 1, 9
        expect  $t0, 0x12345678, 10
        # a load whose delay slot writes the same register is lost
        lw      $t2, 0($s0)
        li      $t2, 7
        expect  $t2, 7, 11

        # unaligned word from data+1: bytes 56 34 12 DD
        lwr     $t3, 1($s0)
        lwl     $t3, 4($s0)
        nop
        expect  $t3, 0xDD123456, 12

        # unaligned store of 11223344h at buf+1
        la      $s1, buf
        li      $t0, 0x11223344
        swr     $t0, 1($s1)
        swl     $t0, 4($s1)
        lw      $t1, 0($s1)
        lw      $t2, 4($s1)
        nop
        expect  $t1, 0x22334400, 13
        expect  $t2, 0x00000011, 14

        # sign and zero extension
        lb      $t0, 7($s0)
        lbu     $t1, 7($s0)
        lh      $t2, 6($s0)
        lhu     $t3, 6($s0)
        nop
        expect  $t0, 0xFFFFFFAA, 15
        expect  $t1, 0xAA, 16
        expect  $t2, 0xFFFFAABB, 17
        expect  $t3, 0xAABB, 18

        # multiply and divide (MFLO/MFHI wait for the result)
        li      $t0, -3
        li      $t1, 7
        mult    $t0, $t1
        mflo    $t2
        mfhi    $t3
        expect  $t2, -21, 19
        expect  $t3, -1, 20
        li      $t0, 22
        li      $t1, -5
        div     $t0, $t1
        mflo    $t2
        mfhi    $t3
        expect  $t2, -4, 21
        expect  $t3, 2, 22
        div     $t0, $zero
        mflo    $t2
        mfhi    $t3
        expect  $t2, -1, 23
        expect  $t3, 22, 24
        lui     $t0, 0x8000
        li      $t1, -1
        div     $t0, $t1
        mflo    $t2
        mfhi    $t3
        expect  $t2, 0x80000000, 25
        expect  $t3, 0, 26
        divu    $t1, $zero
        mflo    $t2
        nop
        expect  $t2, 0xFFFFFFFF, 27

        pass
        report_here

add_one:
        jr      $ra
        addiu   $v0, $v0, 1

        .align  4
data:   .word   0x12345678, 0xAABBCCDD
buf:    .word   0, 0
