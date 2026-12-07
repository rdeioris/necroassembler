# DMA: a carousel of textured cards, sorted by an ordering table and drawn by DMA.
# DMA channel 2 feeds the GPU in two ways. Block mode copies the 64x64 texture to VRAM at
# start-up: after a GP0(A0h) header, the DMA sends the pixels in 16-word blocks as fast as
# the GPU asks for them. Linked-list mode draws every frame: channel 6 first writes an empty
# ordering table (64 list heads, each pointing to the one before), the CPU links each card
# into the slot of its depth, and channel 2 walks the table from the far end, sending each
# packet to GP0. Far cards are drawn first and near ones over them, with no sorting code.
#
#   necro -t psx -o dma.exe examples/psx/dma.s

TEX_X           = 320           # the texture: 64x64, 15-bit, at x 320 (texture page 5)
TPAGE           = 0x100 | (TEX_X / 64)  # texture page attribute: 15-bit texels, page 5
CARDS           = 16
OT_SIZE         = 64            # ordering table slots: 0 is drawn last
TEXTURE         = 0x80100000    # the texture is built here, 8 KiB
PACKETS         = 0x80104000    # the cards' packets: 10 words each
OT              = 0x80108000    # the ordering table

# registers kept across the frame
#   $s0  buffer being drawn: 0 (VRAM lines 0-239) or 1 (lines 240-479)
#   $s1  frame counter
#   $fp  IO, the base of the hardware registers

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)   # no interrupts: the vertical blank is polled
        move    $s0, $zero
        move    $s1, $zero
        jal     gpu_init
        nop
        li      $t0, 0x0f654b21         # DPCR: enable channels 2 (bit 11) and 6 (bit 27)
        sw      $t0, DPCR-IO($fp)       # (the priorities are the BIOS's)
        li      $t0, 0x04000002         # GP1(04h): DMA direction 2, CPU to GP0
        sw      $t0, GP1-IO($fp)
        jal     make_texture
        nop

        # Block mode: the GP0(A0h) header by hand, then 64x64 halfwords = 2048 words in
        # 128 blocks of 16. CHCR 01000201h: from RAM (bit 0), sync mode 1 (bits 9-10),
        # start (bit 24); the channel waits for the GPU's DMA request before each block.
        la      $a0, texture_header
        jal     gp0_send
        li      $a1, 3
        li      $t0, TEXTURE
        sw      $t0, D2_MADR-IO($fp)
        li      $t0, (128 << 16) | 16   # BCR: blocks << 16 | words a block
        sw      $t0, D2_BCR-IO($fp)
        li      $t0, 0x01000201
        sw      $t0, D2_CHCR-IO($fp)
        jal     dma2_wait
        nop
        la      $a0, flush              # GP0(01h): clear the texture cache
        jal     gp0_send
        li      $a1, 1

frame:  jal     vsync
        nop
        jal     swap
        nop

        # Channel 6 (OTC) writes the empty table backwards from its last slot: each slot
        # holds the address of the one before, slot 0 the end marker 00FFFFFFh.
        li      $t0, OT + (OT_SIZE - 1) * 4
        sw      $t0, D6_MADR-IO($fp)
        li      $t0, OT_SIZE
        sw      $t0, D6_BCR-IO($fp)
        li      $t0, 0x11000002         # backwards (bit 1), start (24), trigger (28)
        sw      $t0, D6_CHCR-IO($fp)
6:      lw      $t0, D6_CHCR-IO($fp)
        lui     $t1, 0x0100
        and     $t0, $t0, $t1
        bnez    $t0, 6b                 # bit 24 drops when it is done
        nop

        # the background, a Gouraud quad, in the farthest slot
        la      $a0, sky
        li      $a1, OT_SIZE - 1
        jal     link
        li      $a2, 8

        # the cards, around a circle seen from above it
        li      $s2, PACKETS            # $s2: this card's packet
        move    $s3, $zero              # $s3: card number
card:   srl     $t0, $s1, 2             # angle: frame / 4 + card * 4, 64 steps a turn
        sll     $t1, $s3, 2
        addu    $t0, $t0, $t1
        andi    $t1, $t0, 63
        addiu   $t0, $t0, 16            # cosine: 16 steps (a quarter turn) on
        andi    $t0, $t0, 63
        la      $t2, sine
        sll     $t1, $t1, 1
        addu    $t1, $t1, $t2
        lh      $t4, 0($t1)             # $t4: sin, -4096..4096
        sll     $t0, $t0, 1
        addu    $t0, $t0, $t2
        lh      $t5, 0($t0)             # $t5: cos: > 0 near the viewer

        li      $t0, 120                # x = 160 + 120 sin
        mult    $t0, $t4
        mflo    $t6
        sra     $t6, $t6, 12
        addiu   $t6, $t6, 160           # $t6: centre x
        li      $t0, 48                 # y = 108 + 48 cos: the near side is lower
        mult    $t0, $t5
        mflo    $t7
        sra     $t7, $t7, 12
        addiu   $t7, $t7, 108           # $t7: centre y
        sra     $t8, $t5, 9
        addiu   $t8, $t8, 22            # $t8: half the size, 14..30

        li      $t0, 4096               # brightness 48h..88h, the far side darker
        addu    $t0, $t0, $t5
        srl     $t0, $t0, 7
        addiu   $t0, $t0, 0x48
        sll     $t1, $t0, 8
        or      $t1, $t1, $t0
        sll     $t0, $t0, 16
        or      $t1, $t1, $t0
        lui     $t0, 0x2c00             # GP0(2Ch): textured quad
        or      $t1, $t1, $t0
        sw      $t1, 4($s2)

        subu    $t0, $t6, $t8           # the corners: top left, top right, bottom left,
        subu    $t1, $t7, $t8           # bottom right, each y << 16 | x
        sll     $t1, $t1, 16
        or      $t0, $t0, $t1
        sw      $t0, 8($s2)
        sll     $t2, $t8, 1             # the side
        addu    $t0, $t0, $t2
        sw      $t0, 16($s2)
        sll     $t2, $t2, 16
        addu    $t0, $t0, $t2
        sw      $t0, 32($s2)
        sll     $t3, $t8, 1
        subu    $t0, $t0, $t3
        sw      $t0, 24($s2)
        sw      $zero, 12($s2)          # texture: CLUT (none) << 16 | v << 8 | u: 0, 0
        li      $t0, (TPAGE << 16) | 64 # page << 16 | 0, 64 (the right and bottom edges
        sw      $t0, 20($s2)            # are not drawn: the last texels drawn are 63)
        li      $t0, 64 << 8            # 64, 0
        sw      $t0, 28($s2)
        li      $t0, (64 << 8) | 64     # 64, 64
        sw      $t0, 36($s2)

        li      $t0, 4096               # its slot: 0 (near) .. 62 (far)
        subu    $a1, $t0, $t5
        srl     $a1, $a1, 7
        sltiu   $t0, $a1, OT_SIZE - 1
        bnez    $t0, 1f
        nop
        li      $a1, OT_SIZE - 2
1:      move    $a0, $s2
        jal     link
        li      $a2, 9
        addiu   $s3, $s3, 1
        li      $t0, CARDS
        bne     $s3, $t0, card
        addiu   $s2, $s2, 40

        # Channel 2 in linked-list mode (CHCR 01000401h: sync mode 2) from the last slot:
        # it sends each packet's words to GP0 and follows its link until 00FFFFFFh.
        li      $t0, OT + (OT_SIZE - 1) * 4
        sw      $t0, D2_MADR-IO($fp)
        sw      $zero, D2_BCR-IO($fp)
        li      $t0, 0x01000401
        sw      $t0, D2_CHCR-IO($fp)
        jal     dma2_wait
        nop

        b       frame
        addiu   $s1, $s1, 1

# Links the packet at $a0 ($a2 words after its header) into slot $a1 of the ordering
# table: the packet's header gets the size and the slot's old link (bits 0-23), and the
# slot now points to the packet. A slot's packets are drawn newest first.
link:   sll     $t0, $a1, 2
        li      $t1, OT
        addu    $t0, $t0, $t1
        lw      $t1, 0($t0)
        lui     $t2, 0x00ff
        ori     $t2, $t2, 0xffff
        and     $t1, $t1, $t2
        sll     $t3, $a2, 24
        or      $t1, $t1, $t3
        sw      $t1, 0($a0)
        and     $t3, $a0, $t2
        jr      $ra
        sw      $t3, 0($t0)

# Waits for DMA channel 2 to finish: CHCR bit 24.
dma2_wait:
        lw      $t0, D2_CHCR-IO($fp)
        lui     $t1, 0x0100
        and     $t0, $t0, $t1
        bnez    $t0, dma2_wait
        nop
        jr      $ra
        nop

# The texture: 64x64 15-bit pixels (blue << 10 | green << 5 | red): red across, green
# down, a little blue, in a white frame 2 pixels wide.
make_texture:
        li      $a0, TEXTURE
        move    $t1, $zero              # y
2:      move    $t0, $zero              # x
3:      srl     $v0, $t0, 1             # red: x / 2
        srl     $t2, $t1, 1             # green: y / 2
        sll     $t2, $t2, 5
        or      $v0, $v0, $t2
        ori     $v0, $v0, 12 << 10      # blue: 12
        addiu   $t2, $t0, -2            # the frame: x or y outside 2..61
        sltiu   $t2, $t2, 60
        addiu   $t3, $t1, -2
        sltiu   $t3, $t3, 60
        and     $t2, $t2, $t3
        bnez    $t2, 4f
        nop
        li      $v0, 0x7fff
4:      sh      $v0, 0($a0)
        addiu   $a0, $a0, 2
        addiu   $t0, $t0, 1
        li      $t2, 64
        bne     $t0, $t2, 3b
        nop
        addiu   $t1, $t1, 1
        bne     $t1, $t2, 2b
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
flush:  .word   0x01000000
texture_header:
        .word   0xa0000000, TEX_X, (64 << 16) | 64  # GP0(A0h): to x 320, y 0, 64x64

# a packet: the link header (filled in by link), then GP0(38h), a Gouraud quad
sky:    .word   0
        .word   0x38602010, 0, 0x00602010, 320
        .word   0x00200818, (240 << 16) | 0, 0x00200818, (240 << 16) | 320

# sin * 4096, 64 steps a turn
sine:   .half   0, 401, 799, 1189, 1567, 1931, 2276, 2598, 2896, 3166, 3406, 3612, 3784, 3920, 4017, 4076
        .half   4096, 4076, 4017, 3920, 3784, 3612, 3406, 3166, 2896, 2598, 2276, 1931, 1567, 1189, 799, 401
        .half   0, -401, -799, -1189, -1567, -1931, -2276, -2598, -2896, -3166, -3406, -3612, -3784, -3920, -4017, -4076
        .half   -4096, -4076, -4017, -3920, -3784, -3612, -3406, -3166, -2896, -2598, -2276, -1931, -1567, -1189, -799, -401
