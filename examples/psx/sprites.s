# Sprites: four ghosts float across the screen, animated over four frames.
# The GPU's sprites are textured rectangles, GP0(64h): a position, a size and a place in a
# texture page. All the ghosts share one 8-bit texture holding the four frames side by side;
# each has its own colour table (CLUT), so the same texels come out green, violet, blue or
# gold. Two frame buffers in VRAM take turns: one is shown while the next is drawn.
#
#   necro -t psx -o sprites.exe examples/psx/sprites.s

TEX_X           = 320           # the frames: texture page 5 (x 320, y 0)
CLUT_Y          = 256           # the four CLUTs: lines 256-259 at x 320
CLUT0           = (CLUT_Y << 6) | (TEX_X / 16)      # CLUT attribute: y << 6 | x / 16
DRAW_MODE       = 0xe1000600 | 0x80 | (TEX_X / 64)  # GP0(E1h): dither, draw on the shown
                                # area, 8-bit texels (bits 7-8 = 1), texture page 5
SIZE            = 32            # the ghosts are drawn twice the size of their pixel art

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
        jal     upload
        nop

frame:  jal     vsync
        nop
        jal     swap
        nop

        # the background: a Gouraud-shaded quad, from 0,0 thanks to the drawing offset
        la      $a0, sky
        jal     gp0_send
        li      $a1, 8

        # the ghosts
        la      $s2, ghosts
        move    $s3, $zero              # $s3: ghost number
ghost:  lhu     $t0, 2($s2)             # speed, in 1/4 pixels a frame
        nop
        multu   $t0, $s1
        mflo    $t0
        srl     $t0, $t0, 2
        lhu     $t1, 4($s2)             # where it starts
        nop
        addu    $t0, $t0, $t1
        li      $t1, 320 + SIZE         # wrap around: x = (position mod 352) - 32
        divu    $t0, $t1
        mfhi    $t0
        addiu   $t4, $t0, -SIZE         # $t4: x

        sll     $t1, $s3, 3             # bob up and down: y = base + bob[(frame + 8i) & 31]
        addu    $t1, $t1, $s1
        andi    $t1, $t1, 31
        la      $t2, bob
        addu    $t2, $t2, $t1
        lb      $t1, 0($t2)
        lhu     $t5, 0($s2)             # base y
        nop
        addu    $t5, $t5, $t1           # $t5: y

        srl     $t1, $s1, 3             # animation frame: (frame / 8 + ghost) & 3
        addu    $t1, $t1, $s3
        andi    $t1, $t1, 3
        sll     $t1, $t1, 5             # u = frame * 32 texels
        lui     $t2, CLUT0              # its CLUT: one line further down per ghost
        sll     $t3, $s3, 6 + 16
        addu    $t2, $t2, $t3
        or      $t6, $t1, $t2           # $t6: CLUT << 16 | v << 8 | u (v = 0)

        jal     gpu_wait
        nop
        li      $t0, 0x64808080         # GP0(64h): textured rectangle, colour 80h = texels as they are
        sw      $t0, GP0-IO($fp)
        sll     $t5, $t5, 16            # y << 16 | x (x is 11 bits, signed)
        andi    $t4, $t4, 0x7ff
        or      $t0, $t5, $t4
        sw      $t0, GP0-IO($fp)
        sw      $t6, GP0-IO($fp)        # CLUT, v, u
        li      $t0, (SIZE << 16) | SIZE    # height, width
        sw      $t0, GP0-IO($fp)

        addiu   $s3, $s3, 1
        li      $t0, 4
        bne     $s3, $t0, ghost
        addiu   $s2, $s2, 6

        b       frame
        addiu   $s1, $s1, 1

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

# Copies the CLUTs and the frames to VRAM with GP0(A0h): destination, size (height << 16 |
# width, in halfwords) and the pixels, two halfwords a word. 8-bit texels go two to a VRAM
# halfword, the left one in the low byte: a pixel of the art doubled across is one
# halfword (p << 8 | p), and each line is sent twice to double it down.
upload: move    $t6, $ra
        la      $a0, clut_header
        jal     gp0_send
        li      $a1, 3 + 4 * 16 / 2
        la      $a0, frames_header
        jal     gp0_send
        li      $a1, 3
        move    $t4, $zero              # $t4: texel line, 0..31
line:   srl     $t5, $t4, 1             # the line of art
        sll     $t5, $t5, 4             # * 16 pixels
        la      $t0, frames
        addu    $t5, $t5, $t0           # $t5: that line in frame 0
        li      $t3, 4 * 16 / 2         # two pixels a word, across the four frames
pair:   lbu     $t0, 0($t5)
        lbu     $t1, 1($t5)
        sll     $t2, $t0, 8             # p0 | p0 << 8 | p1 << 16 | p1 << 24
        or      $t0, $t0, $t2
        sll     $t2, $t1, 8
        or      $t1, $t1, $t2
        sll     $t1, $t1, 16
        or      $t0, $t0, $t1
        sw      $t0, GP0-IO($fp)
        addiu   $t3, $t3, -1
        andi    $t0, $t3, 7             # after 16 pixels, the same line of the next frame
        bnez    $t0, pair
        addiu   $t5, $t5, 2
        bnez    $t3, pair
        addiu   $t5, $t5, 16 * 16 - 16
        addiu   $t4, $t4, 1
        li      $t0, 32
        bne     $t4, $t0, line
        nop
        la      $a0, flush
        jal     gp0_send
        li      $a1, 1
        jr      $t6
        nop

# --------------------------------------------------------------------------------- data

        .align  2
draw_setup:
        .word   DRAW_MODE               # rectangles take their texture page from here
        .word   0xe2000000              # GP0(E2h): no texture window
        .word   0xe6000000              # GP0(E6h): no mask bit
flush:  .word   0x01000000              # GP0(01h): clear the texture cache

# GP0(38h): a Gouraud-shaded quad (colour 0x00BBGGRR, y << 16 | x for each corner)
sky:    .word   0x38582010, 0
        .word   0x00582010, 320
        .word   0x00301028, (240 << 16) | 0
        .word   0x00301028, (240 << 16) | 320

clut_header:
        .word   0xa0000000, (CLUT_Y << 16) | TEX_X, (4 << 16) | 16
        # four palettes, 15-bit colours (blue << 10 | green << 5 | red): transparent,
        # body, eye white, pupil
        .half   0, (10 << 10) | (28 << 5) | 10, 0x7fff, (20 << 10) | (4 << 5) | 4
        .half   0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        .half   0, (30 << 10) | (12 << 5) | 20, 0x7fff, (20 << 10) | (4 << 5) | 4
        .half   0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        .half   0, (31 << 10) | (24 << 5) | 14, 0x7fff, (20 << 10) | (4 << 5) | 4
        .half   0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        .half   0, (6 << 10) | (24 << 5) | 31,  0x7fff, (20 << 10) | (4 << 5) | 4
        .half   0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
frames_header:
        .word   0xa0000000, TEX_X, (32 << 16) | 64  # 32 lines of 64 halfwords (128 texels)

# base y, speed (1/4 pixels a frame), starting x
ghosts: .half   28, 5, 0
        .half   76, 7, 120
        .half   124, 4, 200
        .half   172, 6, 60

# sin * 8, 32 steps a turn
bob:    .byte   0, 2, 3, 4, 6, 7, 7, 8, 8, 8, 7, 7, 6, 4, 3, 2
        .byte   0, -2, -3, -4, -6, -7, -7, -8, -8, -8, -7, -7, -6, -4, -3, -2

# The four frames of the ghost, 16x16, a byte per pixel: 0 transparent, 1 body, 2 eye,
# 3 pupil. Only the hem changes: its waves move one pixel each frame.
frames:
        # frame 0
        .byte   0,0,0,0,0,1,1,1,1,1,1,0,0,0,0,0
        .byte   0,0,0,1,1,1,1,1,1,1,1,1,1,0,0,0
        .byte   0,0,1,1,1,1,1,1,1,1,1,1,1,1,0,0
        .byte   0,1,1,1,2,2,1,1,1,1,1,2,2,1,1,0
        .byte   0,1,1,2,2,2,2,1,1,1,2,2,2,2,1,0
        .byte   0,1,1,2,2,3,3,1,1,1,2,2,3,3,1,0
        .byte   1,1,1,2,2,3,3,1,1,1,2,2,3,3,1,1
        .byte   1,1,1,1,2,2,1,1,1,1,1,2,2,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,0,1,1,1,0,1,1,1,0,1,1,1,0
        .byte   1,1,0,0,1,1,0,0,1,1,0,0,1,1,0,0
        # frame 1
        .byte   0,0,0,0,0,1,1,1,1,1,1,0,0,0,0,0
        .byte   0,0,0,1,1,1,1,1,1,1,1,1,1,0,0,0
        .byte   0,0,1,1,1,1,1,1,1,1,1,1,1,1,0,0
        .byte   0,1,1,1,2,2,1,1,1,1,1,2,2,1,1,0
        .byte   0,1,1,2,2,2,2,1,1,1,2,2,2,2,1,0
        .byte   0,1,1,2,2,3,3,1,1,1,2,2,3,3,1,0
        .byte   1,1,1,2,2,3,3,1,1,1,2,2,3,3,1,1
        .byte   1,1,1,1,2,2,1,1,1,1,1,2,2,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,0,1,1,1,0,1,1,1,0,1,1,1,0,1
        .byte   1,0,0,1,1,0,0,1,1,0,0,1,1,0,0,1
        # frame 2
        .byte   0,0,0,0,0,1,1,1,1,1,1,0,0,0,0,0
        .byte   0,0,0,1,1,1,1,1,1,1,1,1,1,0,0,0
        .byte   0,0,1,1,1,1,1,1,1,1,1,1,1,1,0,0
        .byte   0,1,1,1,2,2,1,1,1,1,1,2,2,1,1,0
        .byte   0,1,1,2,2,2,2,1,1,1,2,2,2,2,1,0
        .byte   0,1,1,2,2,3,3,1,1,1,2,2,3,3,1,0
        .byte   1,1,1,2,2,3,3,1,1,1,2,2,3,3,1,1
        .byte   1,1,1,1,2,2,1,1,1,1,1,2,2,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,0,1,1,1,0,1,1,1,0,1,1,1,0,1,1
        .byte   0,0,1,1,0,0,1,1,0,0,1,1,0,0,1,1
        # frame 3
        .byte   0,0,0,0,0,1,1,1,1,1,1,0,0,0,0,0
        .byte   0,0,0,1,1,1,1,1,1,1,1,1,1,0,0,0
        .byte   0,0,1,1,1,1,1,1,1,1,1,1,1,1,0,0
        .byte   0,1,1,1,2,2,1,1,1,1,1,2,2,1,1,0
        .byte   0,1,1,2,2,2,2,1,1,1,2,2,2,2,1,0
        .byte   0,1,1,2,2,3,3,1,1,1,2,2,3,3,1,0
        .byte   1,1,1,2,2,3,3,1,1,1,2,2,3,3,1,1
        .byte   1,1,1,1,2,2,1,1,1,1,1,2,2,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        .byte   0,1,1,1,0,1,1,1,0,1,1,1,0,1,1,1
        .byte   0,1,1,0,0,1,1,0,0,1,1,0,0,1,1,0
