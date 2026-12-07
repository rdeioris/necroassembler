# necro-vm test: DMA. Channel 6 clears an 8-entry ordering table; channel 2 sends a two-packet
# linked list to the GPU and raises its DICR flag and the DMA interrupt.

        .set    noreorder
        .include "check.inc"

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)
        sw      $zero, I_STAT-IO($fp)
        lw      $t0, DPCR-IO($fp)
        lui     $t1, 0x0800             # channel 6 enable (bit 27)
        or      $t0, $t0, $t1
        ori     $t0, $t0, 0x0800        # channel 2 enable (bit 11)
        sw      $t0, DPCR-IO($fp)

        la      $t0, ot + 7 * 4         # OTC fills from the last entry down
        sw      $t0, D6_MADR-IO($fp)
        li      $t0, 8
        sw      $t0, D6_BCR-IO($fp)
        li      $t0, 0x11000002
        sw      $t0, D6_CHCR-IO($fp)
1:      lw      $t0, D6_CHCR-IO($fp)
        lui     $t1, 0x0100
        and     $t0, $t0, $t1
        bnez    $t0, 1b
        nop
        la      $s0, ot
        lw      $t0, 0($s0)
        lw      $t1, 28($s0)
        nop
        expect  $t0, 0x00FFFFFF, 1
        expect  $t1, (ot + 24) & 0xFFFFFF, 2

        li      $t0, 0x04000002         # GP1(04h): DMA from the CPU to GP0
        sw      $t0, GP1-IO($fp)
        lui     $t0, 0x0084             # DICR: channel 2 interrupt and master enable
        sw      $t0, DICR-IO($fp)
        la      $t0, list
        sw      $t0, D2_MADR-IO($fp)
        sw      $zero, D2_BCR-IO($fp)
        li      $t0, 0x01000401         # linked list, from RAM, start
        sw      $t0, D2_CHCR-IO($fp)
2:      lw      $t0, D2_CHCR-IO($fp)
        lui     $t1, 0x0100
        and     $t0, $t0, $t1
        bnez    $t0, 2b
        nop
        lw      $t0, DICR-IO($fp)
        lw      $t2, I_STAT-IO($fp)
        lui     $t1, 0x0400             # channel 2 flag (bit 26)
        and     $t1, $t0, $t1
        expect  $t1, 0x04000000, 3
        srl     $t1, $t0, 31            # master flag
        expect  $t1, 1, 4
        andi    $t2, $t2, 0x08          # I_STAT: DMA (bit 3)
        expect  $t2, 0x08, 5

        pass
        report_here

        .align  4
ot:     .space  8 * 4
list:   .word   (1 << 24) | (pkt2 & 0xFFFFFF)
        .word   0xE1000000              # GP0(E1h): draw mode
pkt2:   .word   (1 << 24) | 0xFFFFFF    # the end marker
        .word   0xE2000000              # GP0(E2h): texture window
