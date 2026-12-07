# necro-vm test: the GPU. One case per feature, each in a 32x32 cell from (0,256): every
# primitive kind, every blend mode, dither on and off, mask set and check, the texture window,
# 4-bit, 8-bit and 15-bit textures, flips, clipping to the drawing area, the drawing offset, and
# primitives too big to draw. The cells are read back into RAM at 80100000h, which compare.py
# checks against MAME.
#
# Cell k's top left is x = (k % 16) * 32, y = 256 + (k / 16) * 32. The cases are lists of GP0
# words (`cases`, below): `send` waits for the GPU to be idle (GPUSTAT bit 26) before each case,
# and for room in the FIFO (bit 28) before each word, so no word is lost however long a case is.
# The textures sit outside the cells, at x 640 and up.

        .include "check.inc"

BUF     = 0x80100000            # the cells, read back: 512x64 pixels, 64 KB
Y0      = 256                   # cells 0-15
Y1      = 288                   # cells 16-31
BG      = 0x2082                # the fill's 402010h in 15 bits: blue 8, green 4, red 2

TEX_X   = 640                   # 4-bit texture (640,0), 8-bit (704,0), 15-bit (768,0), 16x16 texels
CLUT_Y  = 480                   # 4-bit CLUT (640,480), 8-bit CLUT (640,481)
PAGE4   = TEX_X / 64            # texture page attribute: x / 64, depth << 7, blend mode << 5
PAGE8   = (TEX_X + 64) / 64 | 1 << 7
PAGE15  = (TEX_X + 128) / 64 | 2 << 7
CLUT4   = CLUT_Y << 6 | TEX_X / 16          # CLUT attribute: y << 6 | x / 16
CLUT8   = (CLUT_Y + 1) << 6 | TEX_X / 16
DRAW    = 0xE1000400            # GP0(E1h): page 0, blend mode 0, no dither, may draw anywhere

# Until GPUSTAT bit 26: the FIFO is empty and the GPU idle.
.macro wait_gpu
1:      lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x0400
        and     $t9, $t9, $t8
        beqz    $t9, 1b
        nop
.endmacro

# Until GPUSTAT bit 28: room in the FIFO for a word.
.macro wait_fifo
2:      lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x1000
        and     $t9, $t9, $t8
        beqz    $t9, 2b
        nop
.endmacro

# Until GPUSTAT bit 27: VRAM is ready to be read from GPUREAD.
.macro wait_read
3:      lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x0800
        and     $t9, $t9, $t8
        beqz    $t9, 3b
        nop
.endmacro

start:  la      $fp, IO
        sw      $zero, GP1-IO($fp)      # GP1(00h): reset
        la      $a0, cases
        jal     send
        nop
        jal     read_back
        nop

        # spot checks on the read-back
        la      $s0, BUF
        lw      $t0, 0($s0)                     # (0,256), (1,256): cell 0's background
        lw      $t1, (2 * 512 + 2) * 2($s0)     # (2,258), (3,258): cell 0's triangle, at its top-left vertex
        li      $s1, BUF + ((48 * 512) + 6 * 32 + 16) * 2
        lw      $t2, 0($s1)                     # (208,304), (209,304): cell 22's middle
        nop
        expect  $t0, BG << 16 | BG, 1
        expect  $t1, 0x1A9C1A9C, 2      # 30A0E0h: blue 6, green 20, red 28
        expect  $t2, BG << 16 | BG, 3   # nothing drawn: the triangles are too big
        pass
        report_here

# Sends the cases at $a0: each is its count of words, then the words; a count of 0 ends them.
send:   lw      $t0, 0($a0)
        addiu   $a0, $a0, 4
        beqz    $t0, 9f
        nop
        wait_gpu
4:      wait_fifo
        lw      $t1, 0($a0)
        addiu   $a0, $a0, 4
        addiu   $t0, $t0, -1
        bnez    $t0, 4b
        sw      $t1, GP0-IO($fp)
        b       send
        nop
9:      jr      $ra
        nop

# Reads the 512x64 pixels at (0,256) into BUF with GP0(C0h) and GPUREAD, two pixels a word.
read_back:
        wait_gpu
        li      $t0, 0xC0000000         # GP0(C0h): VRAM to CPU
        sw      $t0, GP0-IO($fp)
        li      $t0, Y0 << 16 | 0       # from (0,256)
        sw      $t0, GP0-IO($fp)
        li      $t0, 64 << 16 | 512     # 512x64
        sw      $t0, GP0-IO($fp)
        wait_read
        la      $t0, BUF
        li      $t1, 512 * 64 / 2
5:      lw      $t2, GPUREAD-IO($fp)
        addiu   $t1, $t1, -1
        sw      $t2, 0($t0)
        bnez    $t1, 5b
        addiu   $t0, $t0, 4
        jr      $ra
        nop

# ------------------------------------------------------------------------------------ cases
# Colours are 00BBGGRR, with the command in the top byte of the first; points y << 16 | x;
# texture coordinates v << 8 | u, with the CLUT attribute (first vertex) or the page attribute
# (second vertex) in the top half.

        .align  2
cases:
# setup: the drawing settings, and every cell filled with the background
        .word   (9f - 8f) / 4
8:      .word   DRAW                    # GP0(E1h): page 0, blend mode 0, no dither
        .word   0xE2000000              # GP0(E2h): no texture window
        .word   0xE3000000              # GP0(E3h): drawing area from (0,0)
        .word   0xE407FFFF              # GP0(E4h): to (1023,511)
        .word   0xE5000000              # GP0(E5h): no drawing offset
        .word   0xE6000000              # GP0(E6h): no mask bit set or checked
        .word   0x02402010              # GP0(02h): fill with 402010h
        .word   Y0 << 16 | 0            #   at (0,256)
        .word   64 << 16 | 512          #   512x64: every cell
9:

# the 4-bit CLUT: entry 0 is transparent, entries 12-15 have bit 15 set
        .word   (9f - 8f) / 4
8:      .word   0xA0000000              # GP0(A0h): CPU to VRAM
        .word   CLUT_Y << 16 | TEX_X    #   at (640,480)
        .word   1 << 16 | 16            #   16x1
        .half   0x0000, 0x001F, 0x03E0, 0x7C00, 0x7FFF, 0x0421, 0x4210, 0x2D6B
        .half   0x56B5, 0x1CE7, 0x3DEF, 0x5EF7, 0x801F, 0x83E0, 0xFC00, 0xFFFF
9:

# the 8-bit CLUT: entry n is red n & 31, green n >> 3, blue 7n & 31
        .word   (9f - 8f) / 4
8:      .word   0xA0000000              # GP0(A0h): CPU to VRAM
        .word   (CLUT_Y + 1) << 16 | TEX_X  # at (640,481)
        .word   1 << 16 | 256           #   256x1
        .repeat 256, n
        .half   (n & 31) | (n >> 3) << 5 | ((n * 7) & 31) << 10
        .endrepeat
9:

# the 4-bit texture: texel (u,v) is u ^ v, 4 texels a halfword, the leftmost in the low nibble
        .word   (9f - 8f) / 4
8:      .word   0xA0000000              # GP0(A0h): CPU to VRAM
        .word   0 << 16 | TEX_X         #   at (640,0)
        .word   16 << 16 | 4            #   4x16 halfwords: 16x16 texels
        .repeat 16, v
        .repeat 4, h
        .half   ((4 * h) ^ v) | ((4 * h + 1) ^ v) << 4 | ((4 * h + 2) ^ v) << 8 | ((4 * h + 3) ^ v) << 12
        .endrepeat
        .endrepeat
9:

# the 8-bit texture: texel (u,v) is 16u + v
        .word   (9f - 8f) / 4
8:      .word   0xA0000000              # GP0(A0h): CPU to VRAM
        .word   0 << 16 | TEX_X + 64    #   at (704,0)
        .word   16 << 16 | 8            #   8x16 halfwords: 16x16 texels
        .repeat 16, v
        .repeat 8, h
        .half   ((32 * h + v) & 255) | ((32 * h + 16 + v) & 255) << 8
        .endrepeat
        .endrepeat
9:

# the 15-bit texture: red 2u, green 2v, blue u + v, bit 15 where (u ^ v) & 4; texel (0,0) is 0,
# transparent
        .word   (9f - 8f) / 4
8:      .word   0xA0000000              # GP0(A0h): CPU to VRAM
        .word   0 << 16 | TEX_X + 128   #   at (768,0)
        .word   16 << 16 | 16           #   16x16
        .repeat 16, v
        .repeat 16, u
        .half   2 * u | (2 * v) << 5 | (u + v) << 10 | ((u ^ v) & 4) << 13
        .endrepeat
        .endrepeat
9:
        .word   1
        .word   0x01000000              # GP0(01h): clear the texture cache

# cell 0: flat triangle, a flat top edge from its top-left vertex
        .word   (9f - 8f) / 4
8:      .word   0x2030A0E0              # GP0(20h): flat triangle, 30A0E0h
        .word   (Y0 + 2) << 16 | 0 * 32 + 2
        .word   (Y0 + 2) << 16 | 0 * 32 + 29
        .word   (Y0 + 29) << 16 | 0 * 32 + 2
9:

# cell 1: Gouraud triangle, red, green and blue corners
        .word   (9f - 8f) / 4
8:      .word   0x300000FF              # GP0(30h): Gouraud triangle, red
        .word   (Y0 + 2) << 16 | 1 * 32 + 2
        .word   0x0000FF00              #   green
        .word   (Y0 + 4) << 16 | 1 * 32 + 29
        .word   0x00FF0000              #   blue
        .word   (Y0 + 29) << 16 | 1 * 32 + 8
9:

# cell 2: flat quad
        .word   (9f - 8f) / 4
8:      .word   0x2840C0F0              # GP0(28h): flat quad, 40C0F0h
        .word   (Y0 + 3) << 16 | 2 * 32 + 3
        .word   (Y0 + 5) << 16 | 2 * 32 + 28
        .word   (Y0 + 27) << 16 | 2 * 32 + 2
        .word   (Y0 + 29) << 16 | 2 * 32 + 29
9:

# cell 3: Gouraud quad
        .word   (9f - 8f) / 4
8:      .word   0x38FF0000              # GP0(38h): Gouraud quad, blue
        .word   (Y0 + 2) << 16 | 3 * 32 + 3
        .word   0x0000FF00              #   green
        .word   (Y0 + 3) << 16 | 3 * 32 + 29
        .word   0x000000FF              #   red
        .word   (Y0 + 29) << 16 | 3 * 32 + 2
        .word   0x00FFFFFF              #   white
        .word   (Y0 + 28) << 16 | 3 * 32 + 28
9:

# cell 4: textured quad, 4-bit, colour 808080h: the texels as they are
        .word   (9f - 8f) / 4
8:      .word   0x2C808080              # GP0(2Ch): textured quad, modulated by 808080h
        .word   (Y0 + 4) << 16 | 4 * 32 + 4
        .word   CLUT4 << 16 | 0x0000    #   CLUT, v 0, u 0
        .word   (Y0 + 4) << 16 | 4 * 32 + 28
        .word   PAGE4 << 16 | 0x000F    #   page (640,0) 4-bit, v 0, u 15
        .word   (Y0 + 28) << 16 | 4 * 32 + 4
        .word   0x0F00                  #   v 15, u 0
        .word   (Y0 + 28) << 16 | 4 * 32 + 28
        .word   0x0F0F                  #   v 15, u 15
9:

# cell 5: textured quad, 8-bit
        .word   (9f - 8f) / 4
8:      .word   0x2C808080              # GP0(2Ch): textured quad, modulated by 808080h
        .word   (Y0 + 4) << 16 | 5 * 32 + 4
        .word   CLUT8 << 16 | 0x0000    #   CLUT, v 0, u 0
        .word   (Y0 + 4) << 16 | 5 * 32 + 28
        .word   PAGE8 << 16 | 0x000F    #   page (704,0) 8-bit, v 0, u 15
        .word   (Y0 + 28) << 16 | 5 * 32 + 4
        .word   0x0F00                  #   v 15, u 0
        .word   (Y0 + 28) << 16 | 5 * 32 + 28
        .word   0x0F0F                  #   v 15, u 15
9:

# cell 6: textured quad, 15-bit, skewed, modulated by a colour
        .word   (9f - 8f) / 4
8:      .word   0x2C604080              # GP0(2Ch): textured quad, modulated by 604080h
        .word   (Y0 + 2) << 16 | 6 * 32 + 6
        .word   0x0000                  #   (no CLUT), v 0, u 0
        .word   (Y0 + 8) << 16 | 6 * 32 + 29
        .word   PAGE15 << 16 | 0x000F   #   page (768,0) 15-bit, v 0, u 15
        .word   (Y0 + 24) << 16 | 6 * 32 + 2
        .word   0x0F00                  #   v 15, u 0
        .word   (Y0 + 30) << 16 | 6 * 32 + 24
        .word   0x0F0F                  #   v 15, u 15
9:

# cell 7: raw-textured quad, 4-bit: the colour is ignored
        .word   (9f - 8f) / 4
8:      .word   0x2D123456              # GP0(2Dh): raw-textured quad
        .word   (Y0 + 2) << 16 | 7 * 32 + 2
        .word   CLUT4 << 16 | 0x0000    #   CLUT, v 0, u 0
        .word   (Y0 + 2) << 16 | 7 * 32 + 29
        .word   PAGE4 << 16 | 0x000F    #   page (640,0) 4-bit, v 0, u 15
        .word   (Y0 + 29) << 16 | 7 * 32 + 2
        .word   0x0F00                  #   v 15, u 0
        .word   (Y0 + 29) << 16 | 7 * 32 + 29
        .word   0x0F0F                  #   v 15, u 15
9:

# cells 8-11: grey under the four blend modes
        .word   (9f - 8f) / 4
8:      .word   0x02808080              # GP0(02h): fill with 808080h
        .word   Y0 << 16 | 8 * 32       #   at cell 8
        .word   32 << 16 | 128          #   cells 8-11
9:

# cells 8-11: in blend mode m, a semi-transparent rectangle (top) and Gouraud quad from black to
# white, red and blue (below)
        .repeat 4, m
        .word   (9f - 8f) / 4
8:      .word   DRAW | m << 5           # GP0(E1h): blend mode m
        .word   0x624080C0              # GP0(62h): semi-transparent rectangle, 4080C0h
        .word   (Y0 + 1) << 16 | (8 + m) * 32 + 4
        .word   6 << 16 | 24            #   24x6
        .word   0x3A000000              # GP0(3Ah): semi-transparent Gouraud quad, black
        .word   (Y0 + 8) << 16 | (8 + m) * 32 + 2
        .word   0x00FFFFFF              #   white
        .word   (Y0 + 8) << 16 | (8 + m) * 32 + 29
        .word   0x000000FF              #   red
        .word   (Y0 + 29) << 16 | (8 + m) * 32 + 2
        .word   0x00FF8000              #   blue
        .word   (Y0 + 29) << 16 | (8 + m) * 32 + 29
9:
        .endrepeat

# cell 12: dither on: a dark Gouraud quad (top) and a dark modulated textured quad (below)
        .word   (9f - 8f) / 4
8:      .word   DRAW | 1 << 9           # GP0(E1h): blend mode 0, dither
        .word   0x38100804              # GP0(38h): Gouraud quad, 100804h
        .word   (Y0 + 2) << 16 | 12 * 32 + 2
        .word   0x00302010              #   302010h
        .word   (Y0 + 2) << 16 | 12 * 32 + 29
        .word   0x00081020              #   081020h
        .word   (Y0 + 15) << 16 | 12 * 32 + 2
        .word   0x00403020              #   403020h
        .word   (Y0 + 15) << 16 | 12 * 32 + 29
        .word   0x2C505050              # GP0(2Ch): textured quad, modulated by 505050h
        .word   (Y0 + 17) << 16 | 12 * 32 + 2
        .word   CLUT4 << 16 | 0x0000    #   CLUT, v 0, u 0
        .word   (Y0 + 17) << 16 | 12 * 32 + 29
        .word   PAGE4 << 16 | 0x000F    #   page (640,0) 4-bit, v 0, u 15
        .word   (Y0 + 30) << 16 | 12 * 32 + 2
        .word   0x0D00                  #   v 13, u 0
        .word   (Y0 + 30) << 16 | 12 * 32 + 29
        .word   0x0D0F                  #   v 13, u 15
        .word   DRAW                    # GP0(E1h): no dither
9:

# cell 13: a red square that sets the mask bit, then a green one that checks it: the green only
# shows outside the red
        .word   (9f - 8f) / 4
8:      .word   0xE6000001              # GP0(E6h): set bit 15 on every pixel drawn
        .word   0x600000FF              # GP0(60h): rectangle, red
        .word   (Y0 + 4) << 16 | 13 * 32 + 4
        .word   16 << 16 | 16           #   16x16
        .word   0xE6000002              # GP0(E6h): don't draw over pixels with bit 15
        .word   0x6000FF00              # GP0(60h): rectangle, green
        .word   (Y0 + 12) << 16 | 13 * 32 + 12
        .word   16 << 16 | 16           #   16x16
        .word   0xE6000000              # GP0(E6h): no mask
9:

# cell 14: the texture window: u = (u & ~24) | 8, v = v & ~16, on a 4-bit sprite
        .word   (9f - 8f) / 4
8:      .word   DRAW | PAGE4            # GP0(E1h): page (640,0), 4-bit (for rectangles)
        .word   0xE2000443              # GP0(E2h): mask x 3, mask y 2, offset x 1, offset y 0 (8 texels)
        .word   0x64808080              # GP0(64h): textured rectangle, modulated by 808080h
        .word   (Y0 + 2) << 16 | 14 * 32 + 2
        .word   CLUT4 << 16 | 0x0000    #   CLUT, v 0, u 0
        .word   28 << 16 | 28           #   28x28
        .word   0xE2000000              # GP0(E2h): no texture window
        .word   DRAW                    # GP0(E1h): page 0
9:

# cell 15: a 16x16 sprite flipped in x and y: its texels from (15,15) backwards
        .word   (9f - 8f) / 4
8:      .word   DRAW | 3 << 12 | PAGE4  # GP0(E1h): page (640,0), 4-bit, flip x and y
        .word   0x7C808080              # GP0(7Ch): 16x16 textured rectangle, modulated by 808080h
        .word   (Y0 + 8) << 16 | 15 * 32 + 8
        .word   CLUT4 << 16 | 0x0F0F    #   CLUT, v 15, u 15
        .word   DRAW                    # GP0(E1h): page 0, no flip
9:

# cell 16: lines: flat, flat drawn backwards, Gouraud
        .word   (9f - 8f) / 4
8:      .word   0x4000FFFF              # GP0(40h): line, yellow
        .word   (Y1 + 3) << 16 | 0 * 32 + 2
        .word   (Y1 + 20) << 16 | 0 * 32 + 29
        .word   0x40FF00FF              # GP0(40h): line, magenta, from the bottom right
        .word   (Y1 + 29) << 16 | 0 * 32 + 29
        .word   (Y1 + 8) << 16 | 0 * 32 + 5
        .word   0x500000FF              # GP0(50h): Gouraud line, red
        .word   (Y1 + 28) << 16 | 0 * 32 + 2
        .word   0x00FF0000              #   to blue
        .word   (Y1 + 12) << 16 | 0 * 32 + 28
9:

# cell 17: a Gouraud polyline of four segments, and a flat one of two
        .word   (9f - 8f) / 4
8:      .word   0x58FFFFFF              # GP0(58h): Gouraud polyline, white
        .word   (Y1 + 2) << 16 | 1 * 32 + 2
        .word   0x000000FF              #   red
        .word   (Y1 + 6) << 16 | 1 * 32 + 29
        .word   0x0000FF00              #   green
        .word   (Y1 + 16) << 16 | 1 * 32 + 6
        .word   0x00FF0000              #   blue
        .word   (Y1 + 29) << 16 | 1 * 32 + 29
        .word   0x00808080              #   grey
        .word   (Y1 + 28) << 16 | 1 * 32 + 2
        .word   0x55555555              #   the end
        .word   0x480080FF              # GP0(48h): flat polyline, orange
        .word   (Y1 + 2) << 16 | 1 * 32 + 16
        .word   (Y1 + 29) << 16 | 1 * 32 + 16
        .word   (Y1 + 20) << 16 | 1 * 32 + 10
        .word   0x55555555              #   the end
9:

# cell 18: rectangles: 16x16, a dot, any size
        .word   (9f - 8f) / 4
8:      .word   0x78C04020              # GP0(78h): 16x16 rectangle, C04020h
        .word   (Y1 + 2) << 16 | 2 * 32 + 2
        .word   0x6800FFFF              # GP0(68h): dot, yellow
        .word   (Y1 + 24) << 16 | 2 * 32 + 24
        .word   0x60FF8000              # GP0(60h): rectangle, FF8000h
        .word   (Y1 + 4) << 16 | 2 * 32 + 20
        .word   6 << 16 | 10            #   10x6
9:

# cell 19: textured sprites: 8x8, 8x8 raw, a textured dot
        .word   (9f - 8f) / 4
8:      .word   DRAW | PAGE4            # GP0(E1h): page (640,0), 4-bit
        .word   0x74808080              # GP0(74h): 8x8 textured rectangle, modulated by 808080h
        .word   (Y1 + 4) << 16 | 3 * 32 + 4
        .word   CLUT4 << 16 | 0x0404    #   CLUT, v 4, u 4
        .word   0x75000000              # GP0(75h): 8x8 raw-textured rectangle
        .word   (Y1 + 4) << 16 | 3 * 32 + 16
        .word   CLUT4 << 16 | 0x0000    #   CLUT, v 0, u 0
        .word   0x6C808080              # GP0(6Ch): textured dot, modulated by 808080h
        .word   (Y1 + 20) << 16 | 3 * 32 + 20
        .word   CLUT4 << 16 | 0x0103    #   CLUT, v 1, u 3
        .word   DRAW                    # GP0(E1h): page 0
9:

# cell 20: a triangle and a rectangle clipped to a drawing area of (136,296)-(151,311)
        .word   (9f - 8f) / 4
8:      .word   0xE3000000 | (Y1 + 8) << 10 | 4 * 32 + 8    # GP0(E3h): drawing area from (136,296)
        .word   0xE4000000 | (Y1 + 23) << 10 | 4 * 32 + 23  # GP0(E4h): to (151,311)
        .word   0x20FFFF00              # GP0(20h): flat triangle, cyan
        .word   (Y1 + 0) << 16 | 4 * 32 + 0
        .word   (Y1 + 4) << 16 | 4 * 32 + 31
        .word   (Y1 + 31) << 16 | 4 * 32 + 4
        .word   0x6000FFFF              # GP0(60h): rectangle, yellow
        .word   (Y1 + 20) << 16 | 4 * 32 + 2
        .word   10 << 16 | 28           #   28x10
        .word   0xE3000000              # GP0(E3h): drawing area from (0,0)
        .word   0xE407FFFF              # GP0(E4h): to (1023,511)
9:

# cell 21: the drawing offset moved to the cell, then a triangle, a line and a rectangle at
# small coordinates
        .word   (9f - 8f) / 4
8:      .word   0xE5000000 | Y1 << 11 | 5 * 32  # GP0(E5h): drawing offset (160,288)
        .word   0x2000FF80              # GP0(20h): flat triangle, 00FF80h
        .word   2 << 16 | 2
        .word   6 << 16 | 28
        .word   28 << 16 | 8
        .word   0x40FFFFFF              # GP0(40h): line, white
        .word   30 << 16 | 0
        .word   30 << 16 | 31
        .word   0x608000FF              # GP0(60h): rectangle, 8000FFh
        .word   2 << 16 | 20
        .word   8 << 16 | 8             #   8x8
        .word   0xE5000000              # GP0(E5h): no drawing offset
9:

# cell 22: primitives too big to draw: a triangle 1300 wide, one 600 tall, a line 1200 wide. The
# drawing area is the cell, so a GPU that draws them anyway (MAME) only draws there; the tall
# triangle and the line miss the cell's middle, which the spot check reads.
        .word   (9f - 8f) / 4
8:      .word   0xE3000000 | Y1 << 10 | 6 * 32          # GP0(E3h): drawing area from (192,288)
        .word   0xE4000000 | (Y1 + 31) << 10 | 6 * 32 + 31  # GP0(E4h): to (223,319)
        .word   0x20FFFFFF              # GP0(20h): flat triangle, white, 1300 wide
        .word   (Y1 + 2) << 16 | (6 * 32 - 600) & 0xFFFF
        .word   (Y1 + 16) << 16 | 6 * 32 + 700
        .word   (Y1 + 30) << 16 | 6 * 32 + 8
        .word   0x20FFFFFF              # GP0(20h): flat triangle, white, 600 tall
        .word   (Y1 - 300) << 16 | 6 * 32 + 2
        .word   (Y1 + 16) << 16 | 6 * 32 + 4
        .word   (Y1 + 300) << 16 | 6 * 32 + 6
        .word   0x40FFFFFF              # GP0(40h): line, white, 1200 wide
        .word   (Y1 + 28) << 16 | (6 * 32 - 600) & 0xFFFF
        .word   (Y1 + 28) << 16 | 6 * 32 + 600
        .word   0xE3000000              # GP0(E3h): drawing area from (0,0)
        .word   0xE407FFFF              # GP0(E4h): to (1023,511)
9:

# cell 23: a square with the mask bit, then cell 0 copied over it with the mask checked and set
        .word   (9f - 8f) / 4
8:      .word   0xE6000001              # GP0(E6h): set bit 15 on every pixel drawn
        .word   0x60FF00FF              # GP0(60h): rectangle, magenta
        .word   (Y1 + 4) << 16 | 7 * 32 + 4
        .word   12 << 16 | 12           #   12x12
        .word   0xE6000003              # GP0(E6h): set bit 15, don't draw over pixels with it
        .word   0x80000000              # GP0(80h): VRAM to VRAM
        .word   Y0 << 16 | 0 * 32       #   from cell 0
        .word   Y1 << 16 | 7 * 32       #   to cell 23
        .word   32 << 16 | 32           #   32x32
        .word   0xE6000000              # GP0(E6h): no mask
9:

# cell 24: semi-transparent textures: a 15-bit quad in mode 1 (B + F), and a 4-bit rectangle in
# mode 1; only the texels with bit 15 blend
        .word   (9f - 8f) / 4
8:      .word   0x2E808080              # GP0(2Eh): semi-transparent textured quad, modulated by 808080h
        .word   (Y1 + 2) << 16 | 8 * 32 + 2
        .word   0x0000                  #   (no CLUT), v 0, u 0
        .word   (Y1 + 2) << 16 | 8 * 32 + 29
        .word   (PAGE15 | 1 << 5) << 16 | 0x000F   # page (768,0) 15-bit, mode 1, v 0, u 15
        .word   (Y1 + 16) << 16 | 8 * 32 + 2
        .word   0x0F00                  #   v 15, u 0
        .word   (Y1 + 16) << 16 | 8 * 32 + 29
        .word   0x0F0F                  #   v 15, u 15
        .word   DRAW | 1 << 5 | PAGE4   # GP0(E1h): page (640,0), 4-bit, mode 1
        .word   0x66808080              # GP0(66h): semi-transparent textured rectangle
        .word   (Y1 + 20) << 16 | 8 * 32 + 4
        .word   CLUT4 << 16 | 0x0000    #   CLUT, v 0, u 0
        .word   8 << 16 | 16            #   16x8
        .word   DRAW                    # GP0(E1h): page 0, mode 0
9:
        .word   0                       # the end
