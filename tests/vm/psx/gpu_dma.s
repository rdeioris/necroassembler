# necro-vm test: the GPU fed by DMA. It exists to fill the GPU's FIFO from DMA: channel 2 sends
# words as fast as the GPU's FIFO takes them, so the GPU's drawing, not the DMA, sets the pace.
# Channel 6 (OTC) builds a 16-entry ordering table, 40 packets of 3 words (flat rectangles) are
# linked into it, and channel 2 sends it in linked-list mode; then channel 2 sends a 64x64 upload in request mode, in
# blocks of 16 words. The 512x64 pixels at (0,256) are read back into RAM at 80100000h, which
# compare.py checks against MAME.

        .include "check.inc"

BUF     = 0x80100000            # the pixels read back: 512x64, 64 KB
OT_LEN  = 16
PACKETS = 40

# Until GPUSTAT bit 26: the FIFO is empty and the GPU idle.
.macro wait_gpu
1:      lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x0400
        and     $t9, $t9, $t8
        beqz    $t9, 1b
        nop
.endmacro

# Until DMA channel 2 or 6 is done: CHCR bit 24 clear.
.macro wait_dma chcr
2:      lw      $t9, chcr-IO($fp)
        lui     $t8, 0x0100
        and     $t9, $t9, $t8
        bnez    $t9, 2b
        nop
.endmacro

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)
        sw      $zero, GP1-IO($fp)      # GP1(00h): reset
        la      $a0, setup              # the drawing settings and the background, by the CPU
        li      $a1, (setup_end - setup) / 4
        jal     send
        nop
        lw      $t0, DPCR-IO($fp)
        lui     $t1, 0x0800             # channel 6 enable (bit 27)
        or      $t0, $t0, $t1
        ori     $t0, $t0, 0x0800        # channel 2 enable (bit 11)
        sw      $t0, DPCR-IO($fp)

        # OTC: each entry points at the one below it, the first is the end marker
        la      $t0, ot + (OT_LEN - 1) * 4
        sw      $t0, D6_MADR-IO($fp)
        li      $t0, OT_LEN
        sw      $t0, D6_BCR-IO($fp)
        li      $t0, 0x11000002         # start, backwards
        sw      $t0, D6_CHCR-IO($fp)
        wait_dma D6_CHCR

        # packet k goes at the head of entry k % 16: its header takes the entry's link
        la      $s0, packets
        la      $s1, ot
        move    $s2, $zero              # k
        lui     $s3, 0x00FF
        ori     $s3, $s3, 0xFFFF        # a 24-bit address
3:      andi    $t0, $s2, OT_LEN - 1
        sll     $t0, $t0, 2
        addu    $t0, $s1, $t0           # the entry
        lw      $t1, 0($t0)
        lui     $t2, 0x0300             # 3 words
        and     $t1, $t1, $s3
        or      $t1, $t1, $t2
        sw      $t1, 0($s0)             # header: 3 words, then what the entry linked to
        and     $t1, $s0, $s3
        sw      $t1, 0($t0)             # the entry: this packet
        addiu   $s2, $s2, 1
        li      $t0, PACKETS
        bne     $s2, $t0, 3b
        addiu   $s0, $s0, 4 * 4

        # channel 2, linked list: the ordering table from its last entry
        li      $t0, 0x04000002         # GP1(04h): DMA from the CPU to GP0
        sw      $t0, GP1-IO($fp)
        la      $t0, ot + (OT_LEN - 1) * 4
        sw      $t0, D2_MADR-IO($fp)
        sw      $zero, D2_BCR-IO($fp)
        li      $t0, 0x01000401         # linked list, from RAM, start
        sw      $t0, D2_CHCR-IO($fp)
        wait_dma D2_CHCR

        # channel 2, request mode: the upload's command by the CPU, its pixels by DMA
        la      $a0, upload
        li      $a1, 3
        jal     send
        nop
        la      $t0, pixels
        sw      $t0, D2_MADR-IO($fp)
        li      $t0, (64 * 64 / 2 / 16) << 16 | 16  # 128 blocks of 16 words
        sw      $t0, D2_BCR-IO($fp)
        li      $t0, 0x01000201         # request mode, from RAM, start
        sw      $t0, D2_CHCR-IO($fp)
        wait_dma D2_CHCR
        li      $t0, 0x04000000         # GP1(04h): no DMA
        sw      $t0, GP1-IO($fp)
        jal     read_back
        nop

        # spot checks: the upload's first and last words
        li      $s0, BUF + 448 * 2
        lw      $t0, 0($s0)                     # (448,256), (449,256)
        li      $s0, BUF + (63 * 512 + 510) * 2
        lw      $t1, 0($s0)                     # (510,319), (511,319)
        nop
        expect  $t0, PIXEL0, 1
        expect  $t1, PIXEL_LAST, 2
        pass
        report_here

# Sends the $a1 words at $a0 to GP0 when the GPU is idle.
send:   wait_gpu
4:      lw      $t0, 0($a0)
        addiu   $a0, $a0, 4
        addiu   $a1, $a1, -1
        bnez    $a1, 4b
        sw      $t0, GP0-IO($fp)
        jr      $ra
        nop

# Reads the 512x64 pixels at (0,256) into BUF with GP0(C0h) and GPUREAD, two pixels a word.
read_back:
        move    $t7, $ra
        la      $a0, download
        jal     send
        li      $a1, 3
        move    $ra, $t7
5:      lw      $t9, GPUSTAT-IO($fp)    # until GPUSTAT bit 27: ready to send VRAM
        lui     $t8, 0x0800
        and     $t9, $t9, $t8
        beqz    $t9, 5b
        nop
        la      $t0, BUF
        li      $t1, 512 * 64 / 2
6:      lw      $t2, GPUREAD-IO($fp)
        addiu   $t1, $t1, -1
        sw      $t2, 0($t0)
        bnez    $t1, 6b
        addiu   $t0, $t0, 4
        jr      $ra
        nop

# ------------------------------------------------------------------------------------- data

        .align  2
setup:  .word   0xE1000400              # GP0(E1h): page 0, blend mode 0, no dither
        .word   0xE2000000              # GP0(E2h): no texture window
        .word   0xE3000000 | 256 << 10  # GP0(E3h): drawing area from (0,256)
        .word   0xE4000000 | 319 << 10 | 511    # GP0(E4h): to (511,319)
        .word   0xE5000000              # GP0(E5h): no drawing offset
        .word   0xE6000000              # GP0(E6h): no mask
        .word   0x02402010              # GP0(02h): fill with 402010h
        .word   256 << 16 | 0           #   at (0,256)
        .word   64 << 16 | 512          #   512x64
setup_end:
upload: .word   0xA0000000              # GP0(A0h): CPU to VRAM
        .word   256 << 16 | 448         #   at (448,256)
        .word   64 << 16 | 64           #   64x64
download:
        .word   0xC0000000              # GP0(C0h): VRAM to CPU
        .word   256 << 16 | 0           #   from (0,256)
        .word   64 << 16 | 512          #   512x64

# Packet k: a header (made by the program), then GP0(60h), a flat rectangle 60x40, 10 to a row
# 48 pixels apart, 4 rows 12 apart: they overlap.
packets:
        .repeat PACKETS, k
        .word   0                       # header
        .word   0x60000000 | ((k * 37) & 255) << 16 | (255 - k * 6) << 8 | k * 6
        .word   (256 + k / 10 * 12) << 16 | k % 10 * 48
        .word   40 << 16 | 60
        .endrepeat

ot:     .space  OT_LEN * 4

# The upload's pixels, two a word: 2048 words
PIXEL0      = 0x40000000
PIXEL_LAST  = ((2047 * 5) & 0xFFFF) | ((2047 * 3 + 0x4000) & 0xFFFF) << 16
pixels:
        .repeat 64 * 64 / 2, i
        .word   ((i * 5) & 0xFFFF) | ((i * 3 + 0x4000) & 0xFFFF) << 16
        .endrepeat
