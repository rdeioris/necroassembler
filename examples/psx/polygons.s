# Polygons: flat, Gouraud and textured polygons, lines and semi-transparency side by side.
# Every drawing command is a GP0 packet: a command byte with a colour, then the vertices
# (y << 16 | x), with a colour before each one for Gouraud shading and a texture coordinate
# after each one for texturing. Bits of the command byte choose the variant: 3 or 4
# vertices, shaded, textured, semi-transparent. Semi-transparent pixels are mixed with
# what is already there in one of four ways, set by GP0(E1h) or the texture page.
#
#   necro -t psx -o polygons.exe examples/psx/polygons.s

FONT_X          = 320           # the font: texture page 5, 4-bit
CHECKER_X       = 384           # the checkerboard: texture page 6, 4-bit
CLUT_Y          = 256
FONT_CLUT       = (CLUT_Y << 6) | (FONT_X / 16)     # CLUT attribute: y << 6 | x / 16
CHECKER_CLUT    = (CLUT_Y << 6) | ((FONT_X + 16) / 16)
CHECKER_PAGE    = CHECKER_X / 64                    # page attribute: x / 64, 4-bit
DRAW_MODE       = 0xe1000600    # GP0(E1h): dither, may draw on the shown area
FONT_PAGE       = FONT_X / 64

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
        jal     upload_font
        nop
        jal     upload_checker
        nop

frame:  jal     vsync
        nop
        jal     swap
        nop

        # the panels: GP0(02h) fills the screen (in VRAM coordinates), GP0(60h) rectangles
        jal     gpu_wait
        nop
        li      $t0, 0x02201008
        sw      $t0, GP0-IO($fp)
        subu    $t0, $zero, $s0
        andi    $t0, $t0, 240
        sll     $t0, $t0, 16
        sw      $t0, GP0-IO($fp)
        li      $t0, (240 << 16) | 320
        sw      $t0, GP0-IO($fp)
        la      $a0, panels
        jal     gp0_send
        li      $a1, 6 * 3

        # 1. GP0(20h): flat triangle, one colour and three vertices
        # 3. GP0(2Ch): textured quad: colour (80h = texels unchanged), then each vertex and
        #    its texture coordinate (v << 8 | u), the CLUT with the first, the page with the
        #    second. Affine mapping: the texture follows the screen, not the perspective.
        # 4. GP0(3Ch): textured and Gouraud-shaded: a colour for each vertex too
        la      $a0, still
        jal     gp0_send
        li      $a1, 4 + 9 + 12

        # 2. GP0(30h): Gouraud triangle, a colour before each vertex, turning
        jal     gpu_wait
        nop
        li      $s2, 3                  # vertex
        srl     $s3, $s1, 1             # angle: 64 steps a turn
        la      $s4, corner_colours
3:      lw      $t0, 0($s4)
        addiu   $s4, $s4, 4
        sw      $t0, GP0-IO($fp)
        move    $a0, $s3
        li      $a1, 32                 # radius
        li      $a2, (68 << 16) | 160   # centre
        jal     circle
        nop
        sw      $v0, GP0-IO($fp)
        addiu   $s2, $s2, -1
        bnez    $s2, 3b
        addiu   $s3, $s3, 21            # a third of a turn on

        # 5. GP0(50h): Gouraud lines, white at the centre, turning; GP0(48h): a flat
        #    polyline, its points until 55555555h
        li      $s2, 8
        move    $s3, $s1
        la      $s4, fan_colours
4:      move    $a0, $s3
        li      $a1, 22
        li      $a2, (184 << 16) | 138
        jal     circle
        nop
        jal     gpu_wait
        nop
        li      $t0, 0x50ffffff
        sw      $t0, GP0-IO($fp)
        li      $t0, (184 << 16) | 138
        sw      $t0, GP0-IO($fp)
        lw      $t0, 0($s4)
        addiu   $s4, $s4, 4
        sw      $t0, GP0-IO($fp)
        sw      $v0, GP0-IO($fp)
        addiu   $s2, $s2, -1
        bnez    $s2, 4b
        addiu   $s3, $s3, 8
        la      $a0, star
        jal     gp0_send
        li      $a1, 8

        # 6. semi-transparency over four stripes. The mode is E1h bits 5-6 for untextured
        #    primitives: 0 B/2+F/2, 1 B+F, 2 B-F, 3 B+F/4 (B what is there, F the new pixel).
        la      $a0, stripes
        jal     gp0_send
        li      $a1, 4 * 3
        move    $a0, $s1                # the squares slide: x + 8 sin
        li      $a1, 8
        jal     circle
        move    $a2, $zero
        andi    $s3, $v0, 0xffff        # $s3: the slide (x only)
        la      $s4, squares
        move    $s2, $zero              # mode
5:      jal     gpu_wait
        nop
        sll     $t0, $s2, 5
        li      $t1, DRAW_MODE
        or      $t0, $t0, $t1
        sw      $t0, GP0-IO($fp)        # E1h with the mode
        li      $t0, 0x6240a0ff         # GP0(62h): semi-transparent rectangle, orange
        sw      $t0, GP0-IO($fp)
        lw      $t0, 0($s4)
        addiu   $s4, $s4, 4
        addu    $t0, $t0, $s3
        sw      $t0, GP0-IO($fp)
        li      $t0, (30 << 16) | 34
        sw      $t0, GP0-IO($fp)
        addiu   $s2, $s2, 1
        li      $t0, 4
        bne     $s2, $t0, 5b
        nop

        # the labels, in the font's texture page
        la      $a0, font_page
        jal     gp0_send
        li      $a1, 1
        la      $a0, labels
label:  lhu     $a1, 0($a0)             # x
        lhu     $t0, 2($a0)             # y
        li      $a2, 0xc0c0c0
        sll     $t0, $t0, 16
        or      $a1, $a1, $t0
        jal     print
        addiu   $a0, $a0, 4
        lbu     $t0, 0($a0)             # another label follows unless 0xff
        li      $t1, 0xff
        bne     $t0, $t1, label
        nop

        b       frame
        addiu   $s1, $s1, 1

# The point at angle $a0 (64 steps a turn, 0 = up, clockwise), radius $a1, around $a2
# (y << 16 | x), in $v0 as y << 16 | x.
circle: andi    $t0, $a0, 63
        addiu   $t1, $t0, 16            # cosine: a quarter turn on
        andi    $t1, $t1, 63
        la      $t2, sine
        sll     $t0, $t0, 1
        addu    $t0, $t0, $t2
        lh      $t0, 0($t0)             # sin
        sll     $t1, $t1, 1
        addu    $t1, $t1, $t2
        lh      $t1, 0($t1)             # cos
        mult    $t0, $a1
        mflo    $t0
        sra     $t0, $t0, 12            # x = radius * sin
        andi    $t0, $t0, 0xffff        # (no MULT in the 2 instructions after MFLO)
        mult    $t1, $a1
        mflo    $t1
        sra     $t1, $t1, 12            # y = -radius * cos
        subu    $t1, $zero, $t1
        sll     $t1, $t1, 16
        addu    $v0, $a2, $t1
        jr      $ra
        addu    $v0, $v0, $t0

# The CLUTs, then the checkerboard: 32x32 4-bit texels, 4x4 squares of colours 1 and 2: 8 texels a word,
# the leftmost in the low nibble.
upload_checker:
        move    $t6, $ra
        la      $a0, cluts                # the two CLUTs, side by side
        jal     gp0_send
        li      $a1, 3 + 16
        la      $a0, checker_texture
        jal     gp0_send
        li      $a1, 3
        move    $t4, $zero              # y
1:      srl     $t1, $t4, 2
        andi    $t1, $t1, 1             # odd or even row of squares
        li      $t0, 0x22221111         # two squares: 1111 then 2222 (low nibbles first)
        beqz    $t1, 2f
        nop
        li      $t0, 0x11112222
2:      sw      $t0, GP0-IO($fp)        # four words a line
        sw      $t0, GP0-IO($fp)
        sw      $t0, GP0-IO($fp)
        sw      $t0, GP0-IO($fp)
        addiu   $t4, $t4, 1
        li      $t0, 32
        bne     $t4, $t0, 1b
        nop
        jr      $t6
        nop

# The font is 1 bit per pixel, 8 bytes a character (bit 7 on the left), ASCII 32-90. In
# VRAM it becomes a 64x64-texel picture of 8x8 characters, 8 to a row: texel value 1 where
# a bit is set (CLUT entry 1, white), 0 elsewhere (entry 0: transparent).
upload_font:
        move    $t6, $ra
        la      $a0, font_header
        jal     gp0_send
        li      $a1, 3
        move    $t4, $zero              # $t4: texel line 0..63
font_line:
        srl     $t5, $t4, 3             # character row
        sll     $t5, $t5, 6             # its first character * 8 bytes
        andi    $t0, $t4, 7             # the line in the character
        addu    $t5, $t5, $t0
        la      $t0, font
        addu    $t5, $t5, $t0           # $t5: this line of the row's first character
        li      $t7, 8                  # 8 characters a row
font_char:
        lbu     $t1, 0($t5)             # 8 pixels, bit 7 first
        addiu   $t5, $t5, 8
        move    $t0, $zero
        li      $t2, 0                  # nibble shift
4:      andi    $t3, $t1, 0x80
        beqz    $t3, 5f
        sll     $t1, $t1, 1
        li      $t3, 1
        sllv    $t3, $t3, $t2
        or      $t0, $t0, $t3
5:      addiu   $t2, $t2, 4
        li      $t3, 32
        bne     $t2, $t3, 4b
        nop
        addiu   $t7, $t7, -1
        bnez    $t7, font_char
        sw      $t0, GP0-IO($fp)
        addiu   $t4, $t4, 1
        li      $t0, 64
        bne     $t4, $t0, font_line
        nop
        la      $a0, font_done          # GP0(01h): the texture cache must not keep old texels
        jal     gp0_send
        li      $a1, 1
        jr      $t6
        nop

# Prints the zero-ended string at $a0 at $a1 (y << 16 | x) in colour $a2 with GP0(74h),
# an 8x8 textured rectangle: its texels are multiplied by the colour / 128. Leaves $a0 on
# the next word boundary after the string.
print:  move    $t6, $ra
        lui     $t0, 0x7400
        or      $a2, $a2, $t0
6:      lbu     $t1, 0($a0)
        addiu   $a0, $a0, 1
        beqz    $t1, 7f
        addiu   $t1, $t1, -32           # the font starts at the space
        andi    $t2, $t1, 7             # u = column * 8
        sll     $t2, $t2, 3
        srl     $t3, $t1, 3             # v = row * 8
        sll     $t3, $t3, 11
        or      $t2, $t2, $t3
        lui     $t3, FONT_CLUT
        or      $t2, $t2, $t3
        jal     gpu_wait
        nop
        sw      $a2, GP0-IO($fp)        # 74h + colour
        sw      $a1, GP0-IO($fp)        # y, x
        sw      $t2, GP0-IO($fp)        # CLUT, v, u
        b       6b
        addiu   $a1, $a1, 8             # next character
7:      addiu   $a0, $a0, 3             # round up to a word
        li      $t0, -4
        jr      $t6
        and     $a0, $a0, $t0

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
# (GPUSTAT bit 26 rises whenever the FIFO is empty and the GPU idle, also while a transfer still
# waits for its data words, so there it is no sign the GPU takes a new command), but both wait
# for room in the FIFO (bit 28) before every word, so none is lost.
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
        .word   DRAW_MODE               # GP0(E1h): texture page 0, semi-transparency mode 0
        .word   0xe2000000              # GP0(E2h): no texture window
        .word   0xe6000000              # GP0(E6h): no mask bit
font_header:
        .word   0xa0000000, FONT_X, (64 << 16) | 16    # 64 lines of 16 halfwords
font_done:
        .word   0x01000000              # GP0(01h): clear the texture cache after uploads
font_page:
        .word   DRAW_MODE | FONT_PAGE   # rectangles take their texture page from E1h
checker_texture:
        .word   0xa0000000, CHECKER_X, (32 << 16) | 8  # 32 lines of 8 halfwords
cluts:  .word   0xa0000000, (CLUT_Y << 16) | FONT_X, (1 << 16) | 32
        .half   0, (16 << 10) | (16 << 5) | 16, 0, 0, 0, 0, 0, 0    # font: 1 mid grey
        .half   0, 0, 0, 0, 0, 0, 0, 0
        .half   0, 0x7fff, (20 << 10) | (6 << 5) | 14, 0, 0, 0, 0, 0  # checker: white, purple
        .half   0, 0, 0, 0, 0, 0, 0, 0

# Colours are 0x00BBGGRR, with the command in the top byte of the first; points y << 16 | x.
panels: .word   0x60302010, (16 << 16) | 8,    (92 << 16) | 96     # GP0(60h) rectangles
        .word   0x60302010, (16 << 16) | 112,  (92 << 16) | 96
        .word   0x60302010, (16 << 16) | 216,  (92 << 16) | 96
        .word   0x60302010, (128 << 16) | 8,   (92 << 16) | 96
        .word   0x60302010, (128 << 16) | 112, (92 << 16) | 96
        .word   0x60302010, (128 << 16) | 216, (92 << 16) | 96

still:  .word   0x2020a0ff, (34 << 16) | 56, (100 << 16) | 98, (100 << 16) | 14   # 1
        .word   0x2c808080                                                      # 3
        .word   (36 << 16) | 240,  (CHECKER_CLUT << 16) | 0x0000
        .word   (36 << 16) | 288,  (CHECKER_PAGE << 16) | 0x0020
        .word   (102 << 16) | 222, 0x2000
        .word   (102 << 16) | 306, 0x2020
        .word   0x3c0000ff, (144 << 16) | 24, (CHECKER_CLUT << 16) | 0x0000     # 4
        .word   0x0000ff00, (144 << 16) | 88, (CHECKER_PAGE << 16) | 0x0020
        .word   0x00ff0000, (208 << 16) | 24, 0x2000
        .word   0x00808080, (208 << 16) | 88, 0x2020

corner_colours:
        .word   0x300000ff, 0x0000ff00, 0x00ff0000      # GP0(30h): red, green, blue
fan_colours:
        .word   0x002020ff, 0x002090ff, 0x0020ffff, 0x0020ff20
        .word   0x00ffff20, 0x00ff6020, 0x00ff20a0, 0x00a020ff
star:   .word   0x4800ffff                              # GP0(48h): yellow polyline
        .word   (158 << 16) | 184, (198 << 16) | 197, (173 << 16) | 163, (173 << 16) | 205
        .word   (198 << 16) | 171, (158 << 16) | 184, 0x55555555
stripes:
        .word   0x602020e0, (142 << 16) | 220, (78 << 16) | 22  # red, green, blue, white
        .word   0x6020c020, (142 << 16) | 242, (78 << 16) | 22
        .word   0x60e04020, (142 << 16) | 264, (78 << 16) | 22
        .word   0x60e0e0e0, (142 << 16) | 286, (78 << 16) | 22
squares:
        .word   (148 << 16) | 226, (148 << 16) | 264, (186 << 16) | 226, (186 << 16) | 264

# x, y, text
labels: .half   40, 20
        .asciiz "FLAT"
        .align  2
        .half   132, 20
        .asciiz "GOURAUD"
        .align  2
        .half   232, 20
        .asciiz "TEXTURED"
        .align  2
        .half   12, 132
        .asciiz "TEX+GOURAUD"
        .align  2
        .half   140, 132
        .asciiz "LINES"
        .align  2
        .half   224, 132
        .asciiz "SEMI-TRANS"
        .align  2
        .half   228, 151
        .asciiz "0"
        .align  2
        .half   266, 151
        .asciiz "1"
        .align  2
        .half   228, 189
        .asciiz "2"
        .align  2
        .half   266, 189
        .asciiz "3"
        .align  2
        .byte   0xff

# sin * 4096, 64 steps a turn
        .align  2
sine:   .half   0, 401, 799, 1189, 1567, 1931, 2276, 2598, 2896, 3166, 3406, 3612, 3784, 3920, 4017, 4076
        .half   4096, 4076, 4017, 3920, 3784, 3612, 3406, 3166, 2896, 2598, 2276, 1931, 1567, 1189, 799, 401
        .half   0, -401, -799, -1189, -1567, -1931, -2276, -2598, -2896, -3166, -3406, -3612, -3784, -3920, -4017, -4076
        .half   -4096, -4076, -4017, -3920, -3784, -3612, -3406, -3166, -2896, -2598, -2276, -1931, -1567, -1189, -799, -401

# A 5x7 font in 8x8 cells, ASCII 32 to 90, 1 bit per pixel (bit 7 on the left), two
# characters a line
font:
        .byte   0, 0, 0, 0, 0, 0, 0, 0, 16, 16, 16, 16, 16, 0, 16, 0
        .byte   40, 40, 0, 0, 0, 0, 0, 0, 40, 124, 40, 40, 124, 40, 0, 0
        .byte   16, 60, 80, 56, 20, 120, 16, 0, 100, 100, 8, 16, 32, 76, 76, 0
        .byte   48, 72, 48, 84, 72, 52, 0, 0, 16, 16, 32, 0, 0, 0, 0, 0
        .byte   8, 16, 32, 32, 32, 16, 8, 0, 32, 16, 8, 8, 8, 16, 32, 0
        .byte   0, 68, 40, 124, 40, 68, 0, 0, 0, 16, 16, 124, 16, 16, 0, 0
        .byte   0, 0, 0, 0, 48, 16, 32, 0, 0, 0, 0, 124, 0, 0, 0, 0
        .byte   0, 0, 0, 0, 0, 48, 48, 0, 0, 4, 8, 16, 32, 64, 0, 0
        .byte   56, 68, 76, 84, 100, 68, 56, 0, 16, 48, 16, 16, 16, 16, 56, 0
        .byte   56, 68, 4, 8, 16, 32, 124, 0, 124, 8, 16, 8, 4, 68, 56, 0
        .byte   8, 24, 40, 72, 124, 8, 8, 0, 124, 64, 120, 4, 4, 68, 56, 0
        .byte   24, 32, 64, 120, 68, 68, 56, 0, 124, 4, 8, 16, 32, 32, 32, 0
        .byte   56, 68, 68, 56, 68, 68, 56, 0, 56, 68, 68, 60, 4, 8, 48, 0
        .byte   0, 48, 48, 0, 48, 48, 0, 0, 0, 48, 48, 0, 48, 16, 32, 0
        .byte   8, 16, 32, 64, 32, 16, 8, 0, 0, 0, 124, 0, 124, 0, 0, 0
        .byte   32, 16, 8, 4, 8, 16, 32, 0, 56, 68, 4, 8, 16, 0, 16, 0
        .byte   56, 68, 92, 84, 92, 64, 56, 0, 56, 68, 68, 124, 68, 68, 68, 0
        .byte   120, 68, 68, 120, 68, 68, 120, 0, 56, 68, 64, 64, 64, 68, 56, 0
        .byte   120, 68, 68, 68, 68, 68, 120, 0, 124, 64, 64, 120, 64, 64, 124, 0
        .byte   124, 64, 64, 120, 64, 64, 64, 0, 56, 68, 64, 92, 68, 68, 60, 0
        .byte   68, 68, 68, 124, 68, 68, 68, 0, 56, 16, 16, 16, 16, 16, 56, 0
        .byte   28, 8, 8, 8, 8, 72, 48, 0, 68, 72, 80, 96, 80, 72, 68, 0
        .byte   64, 64, 64, 64, 64, 64, 124, 0, 68, 108, 84, 84, 68, 68, 68, 0
        .byte   68, 68, 100, 84, 76, 68, 68, 0, 56, 68, 68, 68, 68, 68, 56, 0
        .byte   120, 68, 68, 120, 64, 64, 64, 0, 56, 68, 68, 68, 84, 72, 52, 0
        .byte   120, 68, 68, 120, 80, 72, 68, 0, 60, 64, 64, 56, 4, 4, 120, 0
        .byte   124, 16, 16, 16, 16, 16, 16, 0, 68, 68, 68, 68, 68, 68, 56, 0
        .byte   68, 68, 68, 68, 68, 40, 16, 0, 68, 68, 68, 84, 84, 84, 40, 0
        .byte   68, 68, 40, 16, 40, 68, 68, 0, 68, 68, 40, 16, 16, 16, 16, 0
        .byte   124, 4, 8, 16, 32, 64, 124, 0, 0, 0, 0, 0, 0, 0, 0, 0
        .fill   4*8                     # up to 64 characters: the rest of the last row
