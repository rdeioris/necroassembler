# necro-vm test: exceptions. A handler at the vector (80000080h) records EPC, Cause and BadVaddr
# in $s5, $s6 and $s7 and returns after the faulting instruction.

        .set    noreorder
        .include "check.inc"

start:  la      $t0, vector             # the vector: "j handler; nop", written through KSEG1
        li      $t1, RAM_UNCACHED + 0x80
        lw      $t2, 0($t0)
        lw      $t3, 4($t0)
        sw      $t2, 0($t1)
        sw      $t3, 4($t1)

sys_at: syscall
        nop
        srl     $t0, $s6, 2
        andi    $t0, $t0, 0x1F
        expect  $t0, 8, 1
        expect  $s5, sys_at, 2

        li      $t0, 0x7FFFFFFF
        li      $t1, 9
ov_at:  addi    $t1, $t0, 1             # overflow: $t1 is left alone
        nop
        expect  $t1, 9, 3
        srl     $t0, $s6, 2
        andi    $t0, $t0, 0x1F
        expect  $t0, 12, 4
        expect  $s5, ov_at, 5

        la      $t0, data
ad_at:  lw      $t1, 1($t0)             # misaligned: address error on load
        nop
        srl     $t2, $s6, 2
        andi    $t2, $t2, 0x1F
        expect  $t2, 4, 6
        expect  $s7, data + 1, 7
        expect  $s5, ad_at, 8

bp_at:  break   0
        nop
        srl     $t0, $s6, 2
        andi    $t0, $t0, 0x1F
        expect  $t0, 9, 9
        expect  $s5, bp_at, 10

        pass
        report_here

vector: j       handler
        nop

# MFC0 has a load delay: each value is used two instructions later.
handler:
        mfc0    $s5, $14                # EPC
        mfc0    $s6, $13                # Cause
        mfc0    $s7, $8                 # BadVaddr
        addiu   $k0, $s5, 4
        jr      $k0
        rfe                             # delay slot: back to the previous mode

        .align  4
data:   .word   0, 0
