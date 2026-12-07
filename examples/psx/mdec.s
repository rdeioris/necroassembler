# MDEC: a picture decompressed by the motion decoder every frame, its detail coming and going.
# The MDEC turns compressed macroblocks into pixels, as for the PlayStation's videos: it
# undoes the run-length coding and the quantisation, runs the inverse DCT and converts
# YCrCb to 15-bit RGB. DMA channel 0 feeds it, channel 1 takes the pixels back to RAM and
# channel 2 copies them to VRAM, where a textured quad shows them three times larger. Every
# frame the program rewrites the quantisation scale in the data before decoding it: the
# fine detail fades away to plain 8x8 blocks and comes back (the bar shows the scale).
#
#   necro -t psx -o mdec.exe examples/psx/mdec.s
#
# The data format. A macroblock is 16x16 pixels, sent as six 8x8 blocks: Cr and Cb (the
# colour, one sample per 2x2 pixels), then the brightness Y in four quarters: Y1 top left,
# Y2 top right, Y3 bottom left, Y4 bottom right. Each block is a list of halfwords:
#   - the first: quantisation scale (bits 10-15) and the DC coefficient (bits 0-9, signed),
#     the block's average;
#   - then one per non-zero AC coefficient, in zigzag order (from low to high frequencies):
#     the count of zero coefficients skipped before it (bits 10-15), its level (bits 0-9);
#   - FE00h ends the block. FE00h at the start of a block is padding and is skipped.
# The MDEC multiplies the DC by entry 0 of the quantisation table and each AC level by its
# table entry * the scale / 8, then the inverse DCT gives the 64 values of the block.
#
# The picture below (a sunset, 16 macroblocks in rows) was made by a Python script: for
# each block, the orthonormal 8x8 DCT of Y - 128 (or of Cr, Cb), the DC divided by table
# entry 0 (2), each AC level = coefficient * 8 / (table entry * scale 8), rounded, and the
# zero levels run-length coded.

MDEC0           = 0x1f801820    # (MDEC_CMD) commands and data in; decoded data out
MDEC1           = 0x1f801824    # (MDEC_CTRL) control; status when read
TEX_X           = 320           # the decoded picture: 64x64 15-bit texels at x 320
TPAGE           = 0x100 | (TEX_X / 64)  # texture page attribute: 15-bit, page 5
DECODED         = 0x80100000    # the MDEC's output: 16 macroblocks of 16x16 halfwords
STREAM_WORDS    = (stream_end - stream) / 4

# registers kept across the frame
#   $s0  buffer being drawn: 0 (VRAM lines 0-239) or 1 (lines 240-479)
#   $s1  frame counter
#   $s2  the quantisation scale this frame, 1..8 (the data was made for 8)
#   $fp  IO, the base of the hardware registers

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)   # no interrupts: the vertical blank is polled
        move    $s0, $zero
        move    $s1, $zero
        jal     gpu_init
        nop
        li      $t0, 0x07654ba9         # DPCR: enable DMA channels 0, 1 and 2 (bits 3, 7, 11)
        sw      $t0, DPCR-IO($fp)
        li      $t0, 0x04000002         # GP1(04h): GPU DMA direction 2, CPU to GP0
        sw      $t0, GP1-IO($fp)

        # MDEC1: reset (bit 31), then let the MDEC ask for data in (bit 30, DMA0) and for
        # its output to be taken (bit 29, DMA1). Each DMA channel in sync mode 1 then moves
        # a block of 32 words whenever the MDEC raises the matching request.
        lui     $t0, 0x8000
        sw      $t0, MDEC1-IO($fp)
        lui     $t0, 0x6000
        sw      $t0, MDEC1-IO($fp)

        # Command 2: the quantisation tables, 64 bytes for Y then 64 for Cr/Cb (bit 0 = 1:
        # both). Command 3: the inverse DCT matrix, 64 signed halfwords. Each command word
        # is written by the CPU, the 32 words after it come by DMA0.
        li      $a0, 0x40000001
        la      $a1, quant
        jal     mdec_in
        li      $a2, 32
        lui     $a0, 0x6000
        la      $a1, idct
        jal     mdec_in
        li      $a2, 32
        jal     dma0_wait
        nop

frame:  jal     vsync
        nop
        jal     swap
        nop

        # The scale: 1, 2 ... 8, held at 8 for a while, then down again, a step every 8 frames.
        srl     $t0, $s1, 3
        li      $t1, 20
        divu    $t0, $t1
        mfhi    $t0                     # 0..19
        sltiu   $t1, $t0, 7
        bnez    $t1, 1f                 # 0..6: going up
        addiu   $s2, $t0, 1
        li      $s2, 8                  # 7..12: full detail
        sltiu   $t1, $t0, 13
        bnez    $t1, 1f
        li      $t1, 20                 # 13..19: down, 7 to 1
        subu    $s2, $t1, $t0
1:
        # Put the scale into the first halfword of every block (skipping padding).
        la      $t0, stream
        la      $t1, stream_end
        sll     $t2, $s2, 10
        li      $t3, 0xfe00
block:  beq     $t0, $t1, patched
        nop
        lhu     $t4, 0($t0)
        addiu   $t0, $t0, 2
        beq     $t4, $t3, block         # padding
        andi    $t4, $t4, 0x3ff         # keep the DC, new scale
        or      $t4, $t4, $t2
        sh      $t4, -2($t0)
2:      lhu     $t4, 0($t0)             # skip the AC coefficients up to FE00h
        addiu   $t0, $t0, 2
        bne     $t4, $t3, 2b
        nop
        b       block
        nop
patched:

        # Decode. DMA1 first, ready to take the pixels: to RAM (CHCR bit 0 = 0), sync mode
        # 1, 16 macroblocks * 128 words in blocks of 32. Then command 1 by the CPU: decode,
        # 15-bit output (bits 27-28 = 3), bit 15 of each pixel set (bit 25: so that black is
        # not transparent in the texture), unsigned, and the count of words that follow,
        # which DMA0 sends.
        li      $t0, DECODED
        sw      $t0, D1_MADR-IO($fp)
        li      $t0, (16 * 128 / 32 << 16) | 32
        sw      $t0, D1_BCR-IO($fp)
        li      $t0, 0x01000200
        sw      $t0, D1_CHCR-IO($fp)
        li      $a0, 0x3a000000 | STREAM_WORDS
        la      $a1, stream
        jal     mdec_in
        li      $a2, STREAM_WORDS
6:      lw      $t0, D1_CHCR-IO($fp)    # until the last pixels are out
        lui     $t1, 0x0100
        and     $t0, $t0, $t1
        bnez    $t0, 6b
        nop

        # The macroblocks to VRAM, a 16x16 rectangle each, by DMA2 in block mode.
        li      $s3, DECODED
        move    $s4, $zero              # macroblock 0..15, 4 a row
mb:     jal     gpu_wait
        nop
        lui     $t0, 0xa000             # GP0(A0h): CPU to VRAM
        sw      $t0, GP0-IO($fp)
        andi    $t0, $s4, 3             # x = 320 + 16 * column
        sll     $t0, $t0, 4
        addiu   $t0, $t0, TEX_X
        srl     $t1, $s4, 2             # y = 16 * row
        sll     $t1, $t1, 20
        or      $t0, $t0, $t1
        sw      $t0, GP0-IO($fp)
        li      $t0, (16 << 16) | 16
        sw      $t0, GP0-IO($fp)
        sw      $s3, D2_MADR-IO($fp)
        li      $t0, (8 << 16) | 16     # 128 words: 8 blocks of 16
        sw      $t0, D2_BCR-IO($fp)
        li      $t0, 0x01000201
        sw      $t0, D2_CHCR-IO($fp)
7:      lw      $t0, D2_CHCR-IO($fp)
        lui     $t1, 0x0100
        and     $t0, $t0, $t1
        bnez    $t0, 7b
        nop
        addiu   $s4, $s4, 1
        li      $t0, 16
        bne     $s4, $t0, mb
        addiu   $s3, $s3, 512

        # draw: clear (GP0 02h, VRAM coordinates), the picture x3, the scale
        jal     gpu_wait
        nop
        li      $t0, 0x02281008
        sw      $t0, GP0-IO($fp)
        subu    $t0, $zero, $s0
        andi    $t0, $t0, 240
        sll     $t0, $t0, 16
        sw      $t0, GP0-IO($fp)
        li      $t0, (240 << 16) | 320
        sw      $t0, GP0-IO($fp)
        la      $a0, picture
        jal     gp0_send
        li      $a1, 1 + 9
        li      $t4, 1                  # 8 lights, as many lit as the scale
        li      $t5, (220 << 16) | 112
8:      li      $t1, 0x60402820
        sltu    $t0, $s2, $t4
        bnez    $t0, 9f
        nop
        li      $t1, 0x6040d0ff
9:      jal     gpu_wait
        nop
        sw      $t1, GP0-IO($fp)
        sw      $t5, GP0-IO($fp)
        li      $t0, (8 << 16) | 10
        sw      $t0, GP0-IO($fp)
        addiu   $t4, $t4, 1
        li      $t0, 9
        bne     $t4, $t0, 8b
        addiu   $t5, $t5, 12

        b       frame
        addiu   $s1, $s1, 1

# Sends command $a0 to the MDEC by the CPU, then the $a2 words at $a1 by DMA0: sync mode 1
# (a block of 32 words each time the MDEC asks), from RAM. $a2 is a multiple of 32.
mdec_in:
        lw      $t0, MDEC1-IO($fp)      # status bit 29: still busy with a command
        lui     $t1, 0x2000
        and     $t0, $t0, $t1
        bnez    $t0, mdec_in
        nop
        sw      $a0, MDEC0-IO($fp)
        sw      $a1, D0_MADR-IO($fp)
        srl     $t0, $a2, 5             # BCR: blocks << 16 | 32 words a block
        sll     $t0, $t0, 16
        ori     $t0, $t0, 32
        sw      $t0, D0_BCR-IO($fp)
        li      $t0, 0x01000201
        jr      $ra
        sw      $t0, D0_CHCR-IO($fp)

dma0_wait:
        lw      $t0, D0_CHCR-IO($fp)
        lui     $t1, 0x0100
        and     $t0, $t0, $t1
        bnez    $t0, dma0_wait
        nop
        jr      $ra
        nop

# ---------------------------------------------------------------------------------- GPU

# Display 320x240 in 15-bit colour (GP1), drawing settings (GP0).
gpu_init:
        move    $t6, $ra
        sw      $zero, GP1-IO($fp)      # GP1(00h): reset, display off
        li      $t0, 0x06c60260         # GP1(06h): horizontal display range
        sw      $t0, GP1-IO($fp)
        li      $t0, 0x07040010         # GP1(07h): vertical display range, 240 lines
        sw      $t0, GP1-IO($fp)
        li      $t0, 0x08000001         # GP1(08h): 320x240, NTSC, 15-bit colour
        sw      $t0, GP1-IO($fp)
        la      $a0, draw_setup
        jal     gp0_send
        li      $a1, 3
        jr      $t6
        nop

# Waits for the vertical blank: I_STAT bit 0 goes up when it starts, interrupt enabled or
# not; writing 0 to the bit acknowledges it.
vsync:  lw      $t0, I_STAT-IO($fp)
        nop
        andi    $t0, $t0, 1
        beqz    $t0, vsync
        li      $t0, -2
        jr      $ra
        sw      $t0, I_STAT-IO($fp)

# Shows the buffer drawn last ($s0) and points the drawing at the other one: the drawing
# area clips to it and the drawing offset moves 0,0 to its top left corner.
swap:   move    $t6, $ra
        subu    $t1, $zero, $s0
        andi    $t1, $t1, 240           # first line of buffer $s0
        sll     $t1, $t1, 10
        lui     $t0, 0x0500             # GP1(05h): display from x 0, y $t1
        or      $t0, $t0, $t1
        sw      $t0, GP1-IO($fp)
        lui     $t0, 0x0300             # GP1(03h): display on
        sw      $t0, GP1-IO($fp)
        xori    $s0, $s0, 1
        jal     gpu_wait
        subu    $t1, $zero, $s0
        andi    $t1, $t1, 240           # first line of the new buffer
        sll     $t2, $t1, 10
        lui     $t0, 0xe300             # GP0(E3h): drawing area top left (y << 10 | x)
        or      $t0, $t0, $t2
        sw      $t0, GP0-IO($fp)
        addiu   $t2, $t1, 239
        sll     $t2, $t2, 10
        ori     $t2, $t2, 319
        lui     $t0, 0xe400             # GP0(E4h): bottom right
        or      $t0, $t0, $t2
        sw      $t0, GP0-IO($fp)
        sll     $t2, $t1, 11
        lui     $t0, 0xe500             # GP0(E5h): drawing offset (y << 11 | x)
        or      $t0, $t0, $t2
        jr      $t6
        sw      $t0, GP0-IO($fp)

# Waits until the GPU takes a new command: GPUSTAT bit 26.
gpu_wait:
        lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x0400
        and     $t9, $t9, $t8
        beqz    $t9, gpu_wait
        nop
        jr      $ra
        nop

# Sends the $a1 words at $a0 to GP0 when it is ready for a command; gp0_data does not wait for that
# (GPUSTAT bit 26 stays clear while the GPU receives the data of a VRAM copy), but both wait for
# room in the FIFO (bit 28) before every word, so none is lost.
gp0_send:
        move    $t7, $ra
        jal     gpu_wait
        nop
        move    $ra, $t7
gp0_data:
1:      lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x1000             # bit 28: room in the FIFO for a word
        and     $t9, $t9, $t8
        beqz    $t9, 1b
        nop
        lw      $t0, 0($a0)
        addiu   $a0, $a0, 4
        addiu   $a1, $a1, -1
        bnez    $a1, 1b
        sw      $t0, GP0-IO($fp)
        jr      $ra
        nop


# --------------------------------------------------------------------------------- data

        .align  2
draw_setup:
        .word   0xe1000600              # GP0(E1h): dither, may draw on the shown area
        .word   0xe2000000              # GP0(E2h): no texture window
        .word   0xe6000000              # GP0(E6h): no mask bit

picture:
        .word   0x01000000              # GP0(01h): the texture changed: clear the cache
        .word   0x2c808080              # GP0(2Ch): textured quad, 192x192 from 64x64
        .word   (20 << 16) | 64,  0                     # corner, v << 8 | u
        .word   (20 << 16) | 256, (TPAGE << 16) | 64
        .word   (212 << 16) | 64, 64 << 8
        .word   (212 << 16) | 256, (64 << 8) | 64

# Quantisation tables (in zigzag order), Y then Cr/Cb: 2 for the DC, then coarser and
# coarser for the higher frequencies.
quant:
        .byte   2, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
        .byte   32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47
        .byte   48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63
        .byte   64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79
        .byte   2, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
        .byte   32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47
        .byte   48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63
        .byte   64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79

# The inverse DCT matrix: row u is c(u) * cos((2x + 1) u pi / 16) * 32768, c(0) = 1/sqrt 2.
# (Sony's libraries load this same table.)
idct:
        .half   0x5a82, 0x5a82, 0x5a82, 0x5a82, 0x5a82, 0x5a82, 0x5a82, 0x5a82
        .half   0x7d8a, 0x6a6d, 0x471c, 0x18f8, 0xe707, 0xb8e3, 0x9592, 0x8275
        .half   0x7641, 0x30fb, 0xcf04, 0x89be, 0x89be, 0xcf04, 0x30fb, 0x7641
        .half   0x6a6d, 0xe707, 0x8275, 0xb8e3, 0x471c, 0x7d8a, 0x18f8, 0x9592
        .half   0x5a82, 0xa57d, 0xa57d, 0x5a82, 0x5a82, 0xa57d, 0xa57d, 0x5a82
        .half   0x471c, 0x8275, 0x18f8, 0x6a6d, 0x9592, 0xe707, 0x7d8a, 0xb8e3
        .half   0x30fb, 0x89be, 0x7641, 0xcf04, 0xcf04, 0x7641, 0x89be, 0x30fb
        .half   0x18f8, 0xb8e3, 0x6a6d, 0x8275, 0x7d8a, 0x9592, 0x471c, 0xe707

# The picture: 16 macroblocks, left to right and top to bottom, each Cr Cb Y1 Y2 Y3 Y4,
# padded with FE00h to a whole number of 32-word DMA blocks.
stream:
        .half   0x205b, 0x07fd, 0xfe00, 0x204f, 0x0405, 0xfe00, 0x22d0, 0x07fd, 0xfe00, 0x22d0, 0x07fd, 0xfe00
        .half   0x232b, 0x07fd, 0xfe00, 0x232b, 0x07fd, 0xfe00, 0x205b, 0x07fd, 0xfe00, 0x204f, 0x0405, 0xfe00
        .half   0x22d0, 0x07fd, 0xfe00, 0x22d0, 0x07fd, 0xfe00, 0x232b, 0x07fd, 0xfe00, 0x232b, 0x07fd, 0xfe00
        .half   0x205b, 0x07fd, 0xfe00, 0x204f, 0x0405, 0xfe00, 0x22d0, 0x07fd, 0xfe00, 0x22d0, 0x07fd, 0xfe00
        .half   0x232b, 0x07fd, 0xfe00, 0x232b, 0x07fd, 0xfe00, 0x205b, 0x07fd, 0xfe00, 0x204f, 0x0405, 0xfe00
        .half   0x22d0, 0x07fd, 0xfe00, 0x22d0, 0x07fd, 0xfe00, 0x232b, 0x07fd, 0xfe00, 0x232b, 0x07fd, 0xfe00
        .half   0x20ae, 0x07fe, 0x07ff, 0xfe00, 0x23b5, 0x03ff, 0x0004, 0x0401, 0xfe00, 0x2387, 0x07fd, 0xfe00
        .half   0x2387, 0x07fd, 0xfe00, 0x23e2, 0x07fd, 0xfe00, 0x23ca, 0x0003, 0x0001, 0x03fd, 0x03fc, 0x03ff
        .half   0x0401, 0x0003, 0x0001, 0x03ff, 0x03fe, 0x03ff, 0x0401, 0x03ff, 0x03ff, 0x0401, 0x0001, 0x1401
        .half   0x0001, 0xfe00, 0x207b, 0x0004, 0x0001, 0x07ff, 0x0001, 0x07ff, 0x03ff, 0xfe00, 0x2369, 0x0006
        .half   0x0007, 0x0003, 0x0401, 0x07ff, 0x03fe, 0x0001, 0x07ff, 0xfe00, 0x239d, 0x03fd, 0x03fa, 0x0002
        .half   0x0004, 0x0002, 0x03ff, 0x03fd, 0x03fd, 0x03ff, 0x0001, 0x0001, 0x0002, 0x0001, 0x0001, 0x07ff
        .half   0x03ff, 0x03ff, 0xfe00, 0x20b3, 0x03f8, 0x03e9, 0x03f9, 0x03fd, 0x03ff, 0x0401, 0x0005, 0x0001
        .half   0x0001, 0x0004, 0x0002, 0x07ff, 0x0fff, 0x03ff, 0x0001, 0x0001, 0x03ff, 0x03fe, 0x03ff, 0x0fff
        .half   0x17ff, 0x0801, 0x0001, 0x1c01, 0x2bff, 0xfe00, 0x2097, 0x03eb, 0x03fb, 0x03fe, 0x0403, 0x0004
        .half   0x0003, 0x0001, 0x03ff, 0x0801, 0x03fe, 0x03ff, 0x03ff, 0x03ff, 0x03ff, 0x2001, 0x0401, 0x0401
        .half   0x2001, 0x0bff, 0x2c01, 0xfe00, 0x2184, 0xfe00, 0x2073, 0x03fd, 0x0002, 0x0401, 0x0002, 0x07ff
        .half   0xfe00, 0x2372, 0x03fb, 0x0004, 0x0005, 0x03fe, 0x03ff, 0x03ff, 0x0001, 0x0002, 0x0401, 0x0001
        .half   0x03fe, 0x0001, 0x0401, 0x03ff, 0x03ff, 0x0001, 0x0001, 0x1401, 0xfe00, 0x20cb, 0x0006, 0x03e9
        .half   0x03f7, 0x0003, 0x03ff, 0x0bfc, 0x0401, 0x03fc, 0x0001, 0x1401, 0x03ff, 0x0001, 0x0001, 0x0002
        .half   0x03ff, 0x2001, 0x03ff, 0x0001, 0x0001, 0x2fff, 0x0001, 0x03ff, 0xfe00, 0x23b3, 0x0006, 0x03f7
        .half   0x0003, 0x03f9, 0x0003, 0x0001, 0x03fd, 0x0003, 0x03ff, 0x07ff, 0x0001, 0x03ff, 0x27ff, 0x0001
        .half   0x03ff, 0x1401, 0x03ff, 0x1bff, 0xfe00, 0x20fe, 0x0010, 0x0010, 0x03fb, 0x03f2, 0x03fc, 0x03fd
        .half   0x0003, 0x0003, 0x03ff, 0x0001, 0x0002, 0x0001, 0x0002, 0x0002, 0x03ff, 0x03fe, 0x03ff, 0x03fe
        .half   0x03ff, 0x0001, 0x03ff, 0x0401, 0x07ff, 0x1002, 0x0001, 0x0801, 0x17ff, 0x03ff, 0x2801, 0x07ff
        .half   0x03ff, 0x0bff, 0x0401, 0x0401, 0xfe00, 0x20a7, 0x000f, 0x0001, 0x03fa, 0x0008, 0x03f9, 0x03fa
        .half   0x0008, 0x03fc, 0x0002, 0x03ff, 0x0002, 0x03ff, 0x0001, 0x0001, 0x07ff, 0x03ff, 0x0002, 0x03ff
        .half   0x1001, 0x03ff, 0x0001, 0x0401, 0x0c01, 0x1001, 0x0bff, 0x0001, 0x03ff, 0x0fff, 0x13ff, 0x0801
        .half   0xfe00, 0x20b1, 0x07fd, 0xfe00, 0x23b2, 0x0405, 0xfe00, 0x2387, 0x07fd, 0xfe00, 0x2387, 0x07fd
        .half   0xfe00, 0x23e2, 0x07fd, 0xfe00, 0x23e2, 0x07fd, 0xfe00, 0x206a, 0x0008, 0x0005, 0x0402, 0x0001
        .half   0x07fe, 0x03fe, 0x0ffe, 0x03ff, 0x1001, 0x1401, 0xfe00, 0x23e0, 0x03f6, 0x03fa, 0x0001, 0x03fd
        .half   0x03ff, 0x03ff, 0x0003, 0x0002, 0x0c02, 0x0001, 0x13ff, 0x17ff, 0xfe00, 0x2027, 0x0004, 0x07fd
        .half   0x03fc, 0x03fe, 0x0001, 0x0003, 0x0003, 0x0001, 0x03ff, 0x03fe, 0x03fe, 0x03ff, 0x03ff, 0x0401
        .half   0x0001, 0x0001, 0x0001, 0xfe00, 0x22d1, 0x000b, 0x0009, 0x0001, 0x0008, 0x0004, 0x0402, 0x03ff
        .half   0x03ff, 0x0001, 0x03ff, 0x03fe, 0x03ff, 0x0bff, 0x03fe, 0x03ff, 0x3001, 0x0001, 0x1801, 0x0001
        .half   0xfe00, 0x2314, 0x0011, 0x000d, 0x03ff, 0x0009, 0x0003, 0x03ff, 0x03fe, 0x03fd, 0x0401, 0x07fc
        .half   0x03fd, 0x0001, 0x0001, 0x07ff, 0x0c01, 0x0802, 0x0001, 0x1401, 0x07ff, 0x2fff, 0x1001, 0x2401
        .half   0x07ff, 0xfe00, 0x227a, 0xfe00, 0x2042, 0x0403, 0x0401, 0x03ff, 0x0801, 0x0c01, 0x03ff, 0x07ff
        .half   0x07ff, 0x1801, 0xfe00, 0x23c6, 0x0006, 0x03f5, 0x0403, 0x0004, 0x03ff, 0x0002, 0x03ff, 0x0bff
        .half   0x03ff, 0x0001, 0x0001, 0x0802, 0x3bff, 0x1c01, 0xfe00, 0x23c9, 0x03e2, 0x0011, 0x03fe, 0x03fc
        .half   0x0003, 0x03ff, 0x03f9, 0x0005, 0x0001, 0x07ff, 0x03ff, 0x0002, 0x0bff, 0x03fe, 0x0002, 0x0001
        .half   0x0001, 0x0bff, 0x1bff, 0x03ff, 0x0001, 0x2fff, 0x03ff, 0x13ff, 0x27ff, 0x0801, 0xfe00, 0x2153
        .half   0x0008, 0x0006, 0x03fd, 0x03f8, 0x03fb, 0x0004, 0x0005, 0x0003, 0x0001, 0x07ff, 0x03fe, 0x03fd
        .half   0x03fe, 0x0001, 0x0001, 0x0001, 0x0fff, 0x0801, 0x1bff, 0x03ff, 0x0401, 0x07ff, 0x0801, 0x0001
        .half   0x0fff, 0x03ff, 0x1801, 0xfe00, 0x227a, 0xfe00, 0x22f8, 0x000b, 0x0010, 0x0007, 0x000a, 0x03fc
        .half   0x03fb, 0x03fc, 0x0004, 0x0001, 0x0bff, 0x03fd, 0x1801, 0x0001, 0x07ff, 0x0001, 0x0001, 0x0fff
        .half   0x0401, 0x07ff, 0x0fff, 0x0bff, 0x03ff, 0x0fff, 0x17ff, 0x0801, 0x07ff, 0x0c01, 0x07ff, 0xfe00
        .half   0x2027, 0x03ff, 0x0002, 0x0001, 0x03ff, 0x0001, 0x03ff, 0x0001, 0x03ff, 0x0c01, 0xfe00, 0x202a
        .half   0x0001, 0x03fc, 0x03fe, 0x0001, 0x03fe, 0x07fd, 0x07ff, 0x0bfe, 0x07ff, 0x07ff, 0x07ff, 0xfe00
        .half   0x22db, 0x000e, 0x000b, 0x0003, 0x000c, 0x0007, 0x0003, 0x0006, 0x0003, 0x03ff, 0x07ff, 0x0401
        .half   0x07ff, 0x03ff, 0x03fe, 0x03fe, 0x0401, 0x0001, 0x0001, 0x03ff, 0x03fe, 0x03fe, 0x03ff, 0x0fff
        .half   0x03ff, 0x03ff, 0x0401, 0x2401, 0x0001, 0x0fff, 0x0801, 0x0401, 0x0001, 0x07ff, 0xfe00, 0x22ef
        .half   0x03f5, 0x000d, 0x0004, 0x03f8, 0x0bfd, 0x0001, 0x0001, 0x0001, 0x0001, 0x03fb, 0x0002, 0x0002
        .half   0x03ff, 0x0001, 0x0002, 0x03fe, 0x1801, 0x0fff, 0x0401, 0x03ff, 0x1801, 0x07ff, 0x2401, 0x1001
        .half   0x13ff, 0x07ff, 0xfe00, 0x227a, 0xfe00, 0x227a, 0xfe00, 0x20ac, 0x03fe, 0x0008, 0x03fc, 0x07fd
        .half   0x0401, 0x0001, 0x0bff, 0x0001, 0x17ff, 0x37ff, 0xfe00, 0x238d, 0x0002, 0x03f7, 0x0005, 0x03ff
        .half   0x0004, 0x07fe, 0x03fe, 0x0801, 0x03fe, 0x0001, 0x0fff, 0x0002, 0x3401, 0xfe00, 0x2027, 0x03fc
        .half   0x07fd, 0x0004, 0x03fe, 0x03ff, 0x0003, 0x03fd, 0x0001, 0x03ff, 0x0002, 0x03fe, 0x0001, 0x03ff
        .half   0x0401, 0x03ff, 0x0001, 0x03ff, 0xfe00, 0x203e, 0x07fd, 0xfe00, 0x22f3, 0x03f2, 0x000d, 0x0002
        .half   0x03f7, 0x0003, 0x0801, 0x0401, 0x0002, 0x03fc, 0x0001, 0x0001, 0x0802, 0x03fe, 0x3001, 0x03ff
        .half   0x1801, 0x2c01, 0x2fff, 0xfe00, 0x235d, 0x000d, 0x0014, 0x0001, 0x0003, 0x0bfd, 0x03f8, 0x0001
        .half   0x0001, 0x03fe, 0x03ff, 0x0801, 0x0401, 0x0002, 0x07ff, 0x0801, 0x0001, 0x13ff, 0x0bff, 0x17ff
        .half   0x03ff, 0x1001, 0x0401, 0x0c01, 0x1fff, 0xfe00, 0x23dd, 0x0403, 0x0002, 0x1401, 0xfe00, 0x2066
        .half   0x07fe, 0x03ff, 0xfe00, 0x228d, 0x07fe, 0xfe00, 0x228d, 0x07fe, 0xfe00, 0x229f, 0xfe00, 0x229f
        .half   0xfe00, 0x23e3, 0x03ff, 0x0003, 0x0001, 0x1001, 0x33ff, 0x37ff, 0xfe00, 0x205b, 0x0001, 0x03fe
        .half   0x17ff, 0x07ff, 0x03ff, 0x1c01, 0x03ff, 0x0001, 0x0001, 0x3001, 0x03ff, 0xfe00, 0x228d, 0x07fe
        .half   0xfe00, 0x22df, 0x07f1, 0x000b, 0x17f9, 0x0006, 0x27fc, 0x0002, 0x37ff, 0xfe00, 0x229f, 0xfe00
        .half   0x229f, 0xfe00, 0x23e4, 0x0001, 0x0003, 0x0001, 0x13ff, 0x0401, 0x2bff, 0x37ff, 0xfe00, 0x2058
        .half   0x03ff, 0x03fe, 0x0001, 0x1001, 0x07ff, 0x0001, 0x1fff, 0x03ff, 0x0001, 0x03ff, 0x3001, 0xfe00
        .half   0x22df, 0x07f1, 0x000b, 0x17f9, 0x0006, 0x27fc, 0x0002, 0x37ff, 0xfe00, 0x22a1, 0x0003, 0x03fb
        .half   0x0003, 0x03fc, 0x0002, 0x0001, 0x03fe, 0x0003, 0x03ff, 0x0002, 0x03fe, 0x0002, 0x03ff, 0x0c01
        .half   0x03ff, 0x0002, 0x03ff, 0x0001, 0x03ff, 0x0001, 0x03ff, 0x23ff, 0x0001, 0xfe00, 0x229f, 0xfe00
        .half   0x229f, 0xfe00, 0x23dd, 0x0403, 0x0002, 0x1401, 0xfe00, 0x2066, 0x07fe, 0x03ff, 0xfe00, 0x228d
        .half   0x07fe, 0xfe00, 0x228d, 0x07fe, 0xfe00, 0x229f, 0xfe00, 0x229f, 0xfe00, 0xfe00, 0xfe00, 0xfe00
        .half   0xfe00, 0xfe00, 0xfe00, 0xfe00, 0xfe00, 0xfe00, 0xfe00, 0xfe00
stream_end:
