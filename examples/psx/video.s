# Video: a 320x240 picture made of a VRAM fill, a shaded floor, a texture and text.
# The GPU draws into its own 1 MiB of VRAM (1024x512 16-bit pixels) and the display shows a
# 320x240 window of it. GP0(02h) fills a rectangle, GP0(A0h) uploads a 4-bit texture and its
# 16-colour palette (CLUT), textured rectangles and quads draw it 1:1 and scaled, and an 8x8
# font uploaded the same way writes the text.
#
#   necro -t psx -o video.exe examples/psx/video.s

# Where things live in VRAM: the screen at 0,0; textures to its right, in texture pages
# (64 halfwords wide and 256 lines tall, at a multiple of 64 in x and of 256 in y).
FONT_X          = 320           # the font: texture page 5
IMAGE_X         = 384           # the smiley: texture page 6
CLUT_Y          = 256           # their palettes, lower down (x a multiple of 16)
FONT_CLUT       = (CLUT_Y << 6) | (FONT_X / 16)     # CLUT attribute: y << 6 | x / 16
IMAGE_CLUT      = (CLUT_Y << 6) | (IMAGE_X / 16)
DRAW_MODE       = 0xe1000600    # GP0(E1h): dither, may draw on the shown area; | page
FONT_PAGE       = FONT_X / 64   # texture page attribute: x / 64 (bits 7-8 = 0: 4-bit texels)
IMAGE_PAGE      = IMAGE_X / 64

start:  la      $fp, IO                 # $fp: base of the I/O registers
        sw      $zero, I_MASK-IO($fp)   # no interrupts

        # GP1 sets up the display (the TV side), GP0 the drawing (the VRAM side)
        sw      $zero, GP1-IO($fp)      # GP1(00h): reset the GPU, display off
        li      $t0, 0x06c60260         # GP1(06h): horizontal range, video clocks 260h-C60h
        sw      $t0, GP1-IO($fp)
        li      $t0, 0x07040010         # GP1(07h): vertical range, lines 16-256 (240 lines)
        sw      $t0, GP1-IO($fp)
        li      $t0, 0x08000001         # GP1(08h): 320 wide, 240 lines, NTSC, 15-bit colour
        sw      $t0, GP1-IO($fp)
        li      $t0, 0x05000000         # GP1(05h): show VRAM from 0,0
        sw      $t0, GP1-IO($fp)
        la      $a0, draw_setup
        jal     gp0_send
        li      $a1, 6

        # 1. fill the screen: GP0(02h) colour, top left, size (fills ignore the drawing area)
        la      $a0, clear
        jal     gp0_send
        li      $a1, 3

        # 2. a floor: a Gouraud-shaded quad, each corner with its own colour
        la      $a0, floor
        jal     gp0_send
        li      $a1, 8

        # 3. the palettes and textures: GP0(A0h) copies a rectangle from the CPU to VRAM
        la      $a0, image_clut
        li      $a1, (CLUT_Y << 16) | IMAGE_X   # (two instructions: not in a delay slot)
        jal     upload_clut
        nop
        la      $a0, font_clut
        li      $a1, (CLUT_Y << 16) | FONT_X
        jal     upload_clut
        nop
        jal     upload_image
        nop
        jal     upload_font
        nop

        # 4. the smiley, 1:1 with a 16x16 sprite and six times larger with a textured quad
        la      $a0, smileys
        jal     gp0_send
        li      $a1, 2 + 3 + 9

        # 5. text, in the texture page of the font: rectangles take theirs from GP0(E1h)
        la      $a0, font_page
        jal     gp0_send
        li      $a1, 1
        la      $a0, text
text_line:
        lhu     $a1, 0($a0)             # x
        lhu     $t0, 2($a0)             # y
        lw      $a2, 4($a0)             # colour
        sll     $t0, $t0, 16
        or      $a1, $a1, $t0
        jal     print
        addiu   $a0, $a0, 8
        lbu     $t0, 0($a0)             # another line follows unless 0xff
        li      $t1, 0xff
        bne     $t0, $t1, text_line
        nop

        lui     $t0, 0x0300             # GP1(03h): display on, now that the picture is ready
        sw      $t0, GP1-IO($fp)
forever:
        b       forever
        nop

# ---------------------------------------------------------------------------------- GPU

# Waits until the GPU can take a new command: GPUSTAT bit 26.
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

# Copies the 16-colour palette at $a0 to VRAM at $a1 (y << 16 | x): GP0(A0h), the
# destination, the size (height << 16 | width, in halfwords), then two halfwords a word.
upload_clut:
        move    $t6, $ra
        jal     gpu_wait
        nop
        lui     $t0, 0xa000
        sw      $t0, GP0-IO($fp)
        sw      $a1, GP0-IO($fp)
        li      $t0, (1 << 16) | 16     # 1 line of 16 colours
        sw      $t0, GP0-IO($fp)
        jal     gp0_data
        li      $a1, 8
        jr      $t6
        nop

# The smiley is written below with a byte per pixel; 4-bit texels go four to a VRAM
# halfword, the leftmost in the low bits. Packs each 8 pixels into one word for GP0.
upload_image:
        move    $t6, $ra
        la      $a0, image_header
        jal     gp0_send
        li      $a1, 3
        la      $a0, image
        li      $t1, 16*16/8            # words to send
2:      move    $t0, $zero
        li      $t2, 0                  # shift: 0, 4, ... 28
3:      lbu     $t3, 0($a0)
        addiu   $a0, $a0, 1
        sllv    $t3, $t3, $t2
        or      $t0, $t0, $t3
        addiu   $t2, $t2, 4
        li      $t3, 32
        bne     $t2, $t3, 3b
        nop
        addiu   $t1, $t1, -1
        bnez    $t1, 2b
        sw      $t0, GP0-IO($fp)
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

# --------------------------------------------------------------------------------- data

        .align  2
draw_setup:
        .word   DRAW_MODE               # E1h: texture page 0
        .word   0xe2000000              # E2h: no texture window
        .word   0xe3000000              # E3h: drawing area from 0,0
        .word   0xe4000000 | (239 << 10) | 319  # E4h: to 319,239
        .word   0xe5000000              # E5h: no drawing offset
        .word   0xe6000000              # E6h: no mask bit

# Colours are 0x00BBGGRR, positions y << 16 | x.
clear:  .word   0x02501808, 0, (240 << 16) | 320    # dark blue
floor:  .word   0x38402040, (160 << 16) | 0         # GP0(38h): colour, corner, colour...
        .word   0x00402040, (160 << 16) | 320
        .word   0x00a040c0, (240 << 16) | 0
        .word   0x00a040c0, (240 << 16) | 320

image_header:
        .word   0xa0000000, IMAGE_X, (16 << 16) | 4    # 16 lines of 4 halfwords
font_header:
        .word   0xa0000000, FONT_X, (64 << 16) | 16    # 64 lines of 16 halfwords
font_done:
        .word   0x01000000              # GP0(01h): clear the texture cache after uploads
font_page:
        .word   DRAW_MODE | FONT_PAGE

smileys:
        .word   DRAW_MODE | IMAGE_PAGE
        # GP0(7Ch): 16x16 textured rectangle; 808080h = texels unchanged
        .word   0x7c808080, (92 << 16) | 80, (IMAGE_CLUT << 16) | 0
        # GP0(2Ch): textured quad: corners top left, top right, bottom left, bottom right,
        # each with a texture coordinate (v << 8 | u); the CLUT goes with the first one, the
        # texture page with the second
        .word   0x2c808080
        .word   (48 << 16) | 112,  (IMAGE_CLUT << 16) | 0x0000
        .word   (48 << 16) | 208,  (IMAGE_PAGE << 16) | 0x0010
        .word   (144 << 16) | 112, 0x1000
        .word   (144 << 16) | 208, 0x1010

# x, y, colour (texel colour * colour / 80h), text
text:   .half   84, 20
        .word   0x40e0ff
        .asciiz "HELLO, PLAYSTATION!"
        .align  2
        .half   52, 96
        .word   0xc0c0c0
        .asciiz "1:1"
        .align  2
        .half   220, 96
        .word   0xc0c0c0
        .asciiz "X6"
        .align  2
        .half   72, 180
        .word   0xffe0c0
        .asciiz "320X240, 15-BIT COLOUR"
        .align  2
        .half   44, 196
        .word   0xffe0c0
        .asciiz "4-BIT TEXTURE, 16-COLOUR CLUT"
        .align  2
        .half   72, 212
        .word   0xffe0c0
        .asciiz "DRAWN BY THE GPU IN VRAM"
        .align  2
        .byte   0xff

# The palettes: 15-bit colours, blue << 10 | green << 5 | red; 0 is transparent.
        .align  2
image_clut:
        .half   0                                       # 0 transparent
        .half   (2 << 10) | (4 << 5) | 8                # 1 dark brown outline
        .half   (4 << 10) | (26 << 5) | 31              # 2 yellow
        .half   (20 << 10) | (31 << 5) | 31             # 3 highlight
        .half   (2 << 10) | (16 << 5) | 28              # 4 orange shade
        .half   0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
font_clut:                              # 1: mid grey, so that colour 80h gives grey and FFh white
        .half   0, (16 << 10) | (16 << 5) | 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0

# 16x16, a byte per pixel (the palette index)
image:  .byte   0,0,0,0,0,1,1,1,1,1,1,0,0,0,0,0
        .byte   0,0,0,1,1,2,2,2,2,2,2,1,1,0,0,0
        .byte   0,0,1,2,3,3,2,2,2,2,2,2,2,1,0,0
        .byte   0,1,2,3,3,2,2,2,2,2,2,2,2,2,1,0
        .byte   0,1,2,3,2,1,1,2,2,1,1,2,2,4,1,0
        .byte   1,2,3,2,2,1,1,2,2,1,1,2,2,2,4,1
        .byte   1,2,2,2,2,1,1,2,2,1,1,2,2,2,4,1
        .byte   1,2,2,2,2,2,2,2,2,2,2,2,2,2,4,1
        .byte   1,2,2,2,2,2,2,2,2,2,2,2,2,2,4,1
        .byte   1,2,2,1,2,2,2,2,2,2,2,2,1,2,4,1
        .byte   1,2,2,2,1,2,2,2,2,2,2,1,2,4,4,1
        .byte   0,1,2,2,2,1,1,1,1,1,1,2,2,4,1,0
        .byte   0,1,2,2,2,2,2,2,2,2,2,2,4,4,1,0
        .byte   0,0,1,2,2,2,2,2,2,2,2,4,4,1,0,0
        .byte   0,0,0,1,1,4,4,4,4,4,4,1,1,0,0,0
        .byte   0,0,0,0,0,1,1,1,1,1,1,0,0,0,0,0

# A 5x7 font in 8x8 cells, ASCII 32 to 90, 1 bit per pixel
font:   .byte   0, 0, 0, 0, 0, 0, 0, 0              # space
        .byte   16, 16, 16, 16, 16, 0, 16, 0        # !
        .byte   40, 40, 0, 0, 0, 0, 0, 0            # "
        .byte   40, 124, 40, 40, 124, 40, 0, 0      # #
        .byte   16, 60, 80, 56, 20, 120, 16, 0      # $
        .byte   100, 100, 8, 16, 32, 76, 76, 0      # %
        .byte   48, 72, 48, 84, 72, 52, 0, 0        # &
        .byte   16, 16, 32, 0, 0, 0, 0, 0           # '
        .byte   8, 16, 32, 32, 32, 16, 8, 0         # (
        .byte   32, 16, 8, 8, 8, 16, 32, 0          # )
        .byte   0, 68, 40, 124, 40, 68, 0, 0        # *
        .byte   0, 16, 16, 124, 16, 16, 0, 0        # +
        .byte   0, 0, 0, 0, 48, 16, 32, 0           # ,
        .byte   0, 0, 0, 124, 0, 0, 0, 0            # -
        .byte   0, 0, 0, 0, 0, 48, 48, 0            # .
        .byte   0, 4, 8, 16, 32, 64, 0, 0           # /
        .byte   56, 68, 76, 84, 100, 68, 56, 0      # 0
        .byte   16, 48, 16, 16, 16, 16, 56, 0
        .byte   56, 68, 4, 8, 16, 32, 124, 0
        .byte   124, 8, 16, 8, 4, 68, 56, 0
        .byte   8, 24, 40, 72, 124, 8, 8, 0
        .byte   124, 64, 120, 4, 4, 68, 56, 0
        .byte   24, 32, 64, 120, 68, 68, 56, 0
        .byte   124, 4, 8, 16, 32, 32, 32, 0
        .byte   56, 68, 68, 56, 68, 68, 56, 0
        .byte   56, 68, 68, 60, 4, 8, 48, 0         # 9
        .byte   0, 48, 48, 0, 48, 48, 0, 0          # :
        .byte   0, 48, 48, 0, 48, 16, 32, 0         # ;
        .byte   8, 16, 32, 64, 32, 16, 8, 0         # <
        .byte   0, 0, 124, 0, 124, 0, 0, 0          # =
        .byte   32, 16, 8, 4, 8, 16, 32, 0          # >
        .byte   56, 68, 4, 8, 16, 0, 16, 0          # ?
        .byte   56, 68, 92, 84, 92, 64, 56, 0       # @
        .byte   56, 68, 68, 124, 68, 68, 68, 0      # A
        .byte   120, 68, 68, 120, 68, 68, 120, 0
        .byte   56, 68, 64, 64, 64, 68, 56, 0
        .byte   120, 68, 68, 68, 68, 68, 120, 0
        .byte   124, 64, 64, 120, 64, 64, 124, 0
        .byte   124, 64, 64, 120, 64, 64, 64, 0
        .byte   56, 68, 64, 92, 68, 68, 60, 0
        .byte   68, 68, 68, 124, 68, 68, 68, 0
        .byte   56, 16, 16, 16, 16, 16, 56, 0
        .byte   28, 8, 8, 8, 8, 72, 48, 0
        .byte   68, 72, 80, 96, 80, 72, 68, 0
        .byte   64, 64, 64, 64, 64, 64, 124, 0
        .byte   68, 108, 84, 84, 68, 68, 68, 0
        .byte   68, 68, 100, 84, 76, 68, 68, 0
        .byte   56, 68, 68, 68, 68, 68, 56, 0
        .byte   120, 68, 68, 120, 64, 64, 64, 0
        .byte   56, 68, 68, 68, 84, 72, 52, 0
        .byte   120, 68, 68, 120, 80, 72, 68, 0
        .byte   60, 64, 64, 56, 4, 4, 120, 0
        .byte   124, 16, 16, 16, 16, 16, 16, 0
        .byte   68, 68, 68, 68, 68, 68, 56, 0
        .byte   68, 68, 68, 68, 68, 40, 16, 0
        .byte   68, 68, 68, 84, 84, 84, 40, 0
        .byte   68, 68, 40, 16, 40, 68, 68, 0
        .byte   68, 68, 40, 16, 16, 16, 16, 0
        .byte   124, 4, 8, 16, 32, 64, 124, 0       # Z
        .fill   5*8                     # up to 64 characters: the rest of the last row
