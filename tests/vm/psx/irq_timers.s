# necro-vm test: timers and interrupts. Timer 2 reaches its target and raises IRQ 6, which is
# polled and acknowledged; vblank is polled; then a vblank interrupt reaches the CPU, whose
# handler counts it in $s4.

        .set    noreorder
        .include "check.inc"

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)
        sw      $zero, I_STAT-IO($fp)   # writing 0 acknowledges everything

        li      $t0, 1000
        sh      $t0, T2_TARGET-IO($fp)
        li      $t0, 0x0018             # reset at the target, IRQ at the target, once
        sh      $t0, T2_MODE-IO($fp)
1:      lw      $t1, I_STAT-IO($fp)
        nop
        andi    $t1, $t1, 0x40
        beqz    $t1, 1b
        nop
        expect  $t1, 0x40, 1
        lhu     $t2, T2_MODE-IO($fp)
        nop
        andi    $t2, $t2, 0x0800        # "target reached"
        expect  $t2, 0x0800, 2

        li      $t0, 0xFFBF             # acknowledge IRQ 6 only
        sw      $t0, I_STAT-IO($fp)
        lw      $t1, I_STAT-IO($fp)
        nop
        andi    $t1, $t1, 0x40
        expect  $t1, 0, 3

        sw      $zero, I_STAT-IO($fp)
2:      lw      $t1, I_STAT-IO($fp)     # wait for vblank
        nop
        andi    $t1, $t1, 1
        beqz    $t1, 2b
        nop
        expect  $t1, 1, 4

        # the vector, then vblank through to the CPU
        la      $t0, vector
        li      $t1, RAM_UNCACHED + 0x80
        lw      $t2, 0($t0)
        lw      $t3, 4($t0)
        sw      $t2, 0($t1)
        sw      $t3, 4($t1)
        li      $s4, 0
        sw      $zero, I_STAT-IO($fp)
        li      $t0, 1
        sw      $t0, I_MASK-IO($fp)
        li      $t0, 0x0401             # IM2 (the interrupt controller) and IEc
        mtc0    $t0, $12
3:      blez    $s4, 3b
        nop
        mtc0    $zero, $12              # interrupts off before checking
        nop
        sltiu   $t0, $s4, 1
        expect  $t0, 0, 5
        mfc0    $t0, $13                # Cause: the exception code was 0, an interrupt
        nop
        andi    $t0, $t0, 0x7C
        expect  $t0, 0, 6

        pass
        report_here

vector: j       irq
        nop

# Acknowledge, count, and return to the interrupted instruction (EPC itself).
irq:    la      $k0, IO
        sw      $zero, I_STAT-IO($k0)
        addiu   $s4, $s4, 1
        mfc0    $k1, $14
        nop
        jr      $k1
        rfe
