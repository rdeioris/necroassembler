; Affine: a rotating, zooming background in mode 1.
; BG2 is a rotation/scaling background: a 128x128 picture of 8bpp tiles that wraps around,
; turned and zoomed every frame by its 2x2 matrix (BG2PA-BG2PD) and reference point
; (BG2X, BG2Y). BG0, an ordinary text layer, labels it.
;
;   necro -t gba -o affine.gba examples/gba/affine.s

@ How a rotation/scaling (affine) background works:
@
@ * Mode 1 has BG0 and BG1 as text layers and BG2 as an affine layer; mode 2 has BG2 and BG3
@   affine. An affine layer always uses 256-colour (8bpp) tiles, 64 bytes each, and its map is
@   one byte per cell (a tile number 0-255, no flips or palettes), 16x16 to 128x128 cells.
@ * For every screen pixel (x, y) the hardware reads the texture at
@       tx = BG2X + PA * x + PB * y
@       ty = BG2Y + PC * x + PD * y
@   PA-PD are 8.8 fixed point (256 = 1.0), BG2X/BG2Y are 20.8 fixed point. A rotation by
@   angle a with zoom z is PA = PD = cos(a) / z, PB = -sin(a) / z, PC = sin(a) / z.
@ * To turn around the middle of the screen (120, 80) and the middle of the picture (64, 64),
@   the reference point is (64, 64) minus the matrix applied to (120, 80).
@ * REG_BG2CNT bit 13 makes the picture repeat outside its 128x128 pixels.
@ * VRAM takes no 8-bit writes for backgrounds (a byte is written to both halves of the
@   halfword), so the map's bytes are written two at a time.
@ * A lot of code writes these registers from a table during the vertical blank; the BIOS
@   function BgAffineSet (SWI $0E) computes them, but here the arithmetic is done directly.

        .cartridge
        .cartridge_title "AFFINE"

AFFINE_TILES = VRAM                 @ character block 0: 4 tiles of 64 bytes
AFFINE_MAP   = VRAM + 16 * 0x800    @ screen block 16 ($06008000): 16x16 bytes
FONT_TILES   = VRAM + 0x4000        @ character block 1: the font for BG0
TEXT_MAP     = VRAM + 31 * 0x800    @ BG0 map
TEXT_PAL     = 15                   @ BG0 uses palette 15 (colours 240-255)

BG2PA = IO + 0x20                   @ PA, PB, PC, PD: 16 bits each
BG2X  = IO + 0x28                   @ BG2X, BG2Y: 32 bits each

        .arm
start:
        ldr     r0, =REG_DISPCNT    @ forced blank while loading
        mov     r1, #0x80
        strh    r1, [r0]

        ldr     r0, =palette        @ the 8 colours of the picture: colours 0-7
        ldr     r1, =PALRAM
        mov     r2, #8
        bl      copy16
        ldr     r0, =text_palette   @ colours 1-3 of palette 15 (the text)
        ldr     r1, =PALRAM + TEXT_PAL * 32 + 2
        mov     r2, #3
        bl      copy16

        @ the 4 8bpp tiles: each a fill colour with an edge colour on the right and bottom
        @ rows, a byte a pixel
        ldr     r0, =AFFINE_TILES
        ldr     r1, =tile_colours
        ldr     r6, =0x01010101     @ multiplying a byte by this repeats it 4 times
        mov     r2, #4
.tile:  ldrb    r3, [r1], #1        @ fill
        ldrb    r4, [r1], #1        @ edge
        mul     r5, r3, r6          @ r5 = 4 fill pixels
        bic     r7, r5, #0xff000000 @ r7 = 3 fill pixels and an edge pixel on the right
        orr     r7, r7, r4, lsl #24
        mov     r8, #7
.rows:  str     r5, [r0], #4        @ rows 0-6
        str     r7, [r0], #4
        subs    r8, r8, #1
        bne     .rows
        mul     r5, r4, r6          @ row 7: all edge
        str     r5, [r0], #4
        str     r5, [r0], #4
        subs    r2, r2, #1
        bne     .tile

        @ the affine map from the ASCII picture: a digit is a tile number, '.' the
        @ checkerboard (tile 0 or 1 by (x xor y) and 1). Two cells a halfword.
        ldr     r0, =picture
        ldr     r1, =AFFINE_MAP
        mov     r2, #0              @ r2 = cell 0-255: y in bits 4-7, x in bits 0-3
.cell:  ldrb    r3, [r0], #1
        subs    r3, r3, #'0'
        bge     .got
        eor     r3, r2, r2, lsr #4  @ '.': the checkerboard
        and     r3, r3, #1
.got:   tst     r2, #1
        orrne   r4, r4, r3, lsl #8  @ odd cell: the high byte, then store the pair
        strneh  r4, [r1], #2
        moveq   r4, r3              @ even cell: the low byte
        add     r2, r2, #1
        cmp     r2, #256
        bne     .cell

        @ BG0: the font (palette 15, background colour 3) and two bars of text
        ldr     r0, =font
        ldr     r1, =FONT_TILES
        mov     r2, #59 * 8
        bl      expand_font
        ldr     r0, =TEXT_MAP       @ transparent everywhere: tile 64 of block 1, all 0
        mov     r1, #64
        mov     r2, #1024
        bl      fill16
        ldr     r0, =TEXT_MAP       @ the bars: rows 0 and 19 of spaces (opaque, colour 3)
        mov     r1, #TEXT_PAL << 12
        mov     r2, #30
        bl      fill16
        ldr     r0, =TEXT_MAP + 19 * 64
        mov     r2, #30
        bl      fill16
        ldr     r0, =FONT_TILES + 64 * 32   @ and tile 64 itself cleared
        mov     r1, #0
        mov     r2, #16
        bl      fill16
        ldr     r0, =title
        ldr     r1, =TEXT_MAP + 5 * 2
        bl      print
        ldr     r0, =subtitle
        ldr     r1, =TEXT_MAP + (19 * 32 + 6) * 2
        bl      print

        @ BG2: priority 1, character block 0, screen block 16, wrap around (13), 128x128
        ldr     r0, =REG_BG2CNT
        ldr     r1, =1 | (0 << 2) | (16 << 8) | (1 << 13)
        strh    r1, [r0]
        @ BG0: priority 0, character block 1, screen block 31
        ldr     r0, =REG_BG0CNT
        ldr     r1, =0 | (1 << 2) | (31 << 8)
        strh    r1, [r0]
        ldr     r0, =REG_DISPCNT    @ mode 1, BG0 and BG2 on
        ldr     r1, =1 | (1 << 8) | (1 << 10)
        strh    r1, [r0]

        mov     r11, #0             @ r11 = frame counter
main:
        ldr     r9, =sine
        mov     r0, r11, lsr #1     @ angle: a 64th of a turn every 2 frames
        and     r0, r0, #63
        mov     r0, r0, lsl #1
        ldrsh   r1, [r9, r0]        @ r1 = sin(angle), 8.8
        add     r0, r0, #16 * 2     @ cos = sin a quarter turn later
        and     r0, r0, #63 * 2
        ldrsh   r2, [r9, r0]        @ r2 = cos(angle)

        mov     r0, r11, lsr #2     @ 1 / zoom = 1 + 0.5 sin(t): from 0.5 to 1.5
        and     r0, r0, #63
        mov     r0, r0, lsl #1
        ldrsh   r3, [r9, r0]
        mov     r3, r3, asr #1
        add     r3, r3, #256        @ r3 = 1 / zoom, 8.8

        mul     r4, r2, r3          @ PA = PD = cos / zoom (8.8 * 8.8 = 16.16: >> 8)
        mov     r4, r4, asr #8
        mul     r5, r1, r3          @ PC = sin / zoom, PB = -PC
        mov     r5, r5, asr #8
        rsb     r6, r5, #0

        @ reference point: (64, 64) << 8 minus (PA * 120 + PB * 80, PC * 120 + PD * 80)
        mov     r7, #120
        mov     r8, #80
        mul     r0, r4, r7          @ X
        mla     r0, r6, r8, r0
        rsb     r0, r0, #64 << 8
        mul     r1, r5, r7          @ Y
        mla     r1, r4, r8, r1
        rsb     r1, r1, #64 << 8

        bl      wait_vblank_keep    @ (keeps r0-r8)
        ldr     r9, =BG2PA
        strh    r4, [r9]            @ PA
        strh    r6, [r9, #2]        @ PB
        strh    r5, [r9, #4]        @ PC
        strh    r4, [r9, #6]        @ PD
        str     r0, [r9, #8]        @ BG2X
        str     r1, [r9, #12]       @ BG2Y

        add     r11, r11, #1
        b       main

@ ---------------------------------------------------------------------------------------------
@ wait_vblank_keep: returns at the start of the vertical blank; uses only r9 and r10
wait_vblank_keep:
        ldr     r9, =REG_VCOUNT
.in:    ldrh    r10, [r9]
        cmp     r10, #160
        bhs     .in
.out:   ldrh    r10, [r9]
        cmp     r10, #160
        blo     .out
        bx      lr

@ copy16: r0 = source, r1 = destination, r2 = halfwords
copy16:
        ldrh    r3, [r0], #2
        strh    r3, [r1], #2
        subs    r2, r2, #1
        bne     copy16
        bx      lr

@ fill16: r0 = destination, r1 = halfword, r2 = count
fill16:
        strh    r1, [r0], #2
        subs    r2, r2, #1
        bne     fill16
        bx      lr

@ print: r0 = zero-terminated upper case string, r1 = map address (palette 15)
print:
        ldrb    r3, [r0], #1
        cmp     r3, #0
        bxeq    lr
        sub     r3, r3, #32
        orr     r3, r3, #TEXT_PAL << 12
        strh    r3, [r1], #2
        b       print

@ expand_font: r0 = 1bpp font (a byte a row, bit 7 the left pixel), r1 = 4bpp tiles,
@ r2 = rows. A set pixel becomes colour 1, a clear pixel below and to the right of a set pixel
@ of the row above colour 2 (the shadow), any other pixel colour 3 (the bar).
expand_font:
        push    {r4-r9}
        mov     r6, #0              @ r6 = the row above (0 for a glyph's first row)
        mov     r7, #0              @ r7 = row number in the glyph
.row:   ldrb    r3, [r0], #1
        mvn     r9, r3
        and     r9, r9, r6, lsr #1  @ r9 = shadow: the row above moved right, minus this row
        mov     r6, r3
        mov     r4, #0
        mov     r5, #0
.px:    mov     r8, #3              @ bar
        tst     r9, #0x80
        movne   r8, #2              @ shadow
        tst     r3, #0x80
        movne   r8, #1              @ letter
        orr     r4, r4, r8, lsl r5
        mov     r3, r3, lsl #1
        mov     r9, r9, lsl #1
        add     r5, r5, #4
        cmp     r5, #32
        bne     .px
        str     r4, [r1], #4
        add     r7, r7, #1
        cmp     r7, #8              @ a new glyph starts with an empty row above
        moveq   r7, #0
        moveq   r6, #0
        subs    r2, r2, #1
        bne     .row
        pop     {r4-r9}
        bx      lr

@ ---------------------------------------------------------------------------------------------
.macro rgb red, green, blue
        .hword  (red) | ((green) << 5) | ((blue) << 10)
.endmacro

palette:
        rgb     0, 0, 0             @ 0: backdrop
        rgb     10, 18, 26          @ 1: light square
        rgb     8, 14, 22           @ 2: its edge
        rgb     4, 8, 16            @ 3: dark square
        rgb     3, 6, 13            @ 4: its edge
        rgb     31, 26, 4           @ 5: face
        rgb     2, 2, 4             @ 6: eyes and mouth
        rgb     0, 0, 0
text_palette:
        rgb     31, 31, 31          @ 1: letters
        rgb     0, 0, 0             @ 2: shadow
        rgb     4, 4, 10            @ 3: bar

tile_colours:                       @ fill and edge colour of tiles 0-3
        .byte   1, 2                @ 0: light square
        .byte   3, 4                @ 1: dark square
        .byte   5, 5                @ 2: face
        .byte   6, 6                @ 3: eyes and mouth

picture:                            @ 16x16 cells: a tile number, or '.' for the checkerboard
        .ascii  "................"
        .ascii  "................"
        .ascii  ".....222222....."
        .ascii  "...2222222222..."
        .ascii  "..222222222222.."
        .ascii  "..222332233222.."
        .ascii  ".22223322332222."
        .ascii  ".22222222222222."
        .ascii  ".22222222222222."
        .ascii  ".22322222222322."
        .ascii  "..222322223222.."
        .ascii  "..222233332222.."
        .ascii  "...2222222222..."
        .ascii  ".....222222....."
        .ascii  "................"
        .ascii  "................"

title:    .asciiz "ROTATION AND SCALING"
subtitle: .asciiz "MODE 1, BG2 AFFINE"

        .align  2
sine:                               @ 256 * sin(2 * pi * n / 64): 8.8 fixed point
        .hword  0, 25, 50, 74, 98, 121, 142, 162, 181, 198, 213, 226, 237, 245, 251, 255
        .hword  256, 255, 251, 245, 237, 226, 213, 198, 181, 162, 142, 121, 98, 74, 50, 25
        .hword  0, -25, -50, -74, -98, -121, -142, -162, -181, -198, -213, -226, -237, -245, -251, -255
        .hword  -256, -255, -251, -245, -237, -226, -213, -198, -181, -162, -142, -121, -98, -74, -50, -25

@ 8x8 font, characters 32 (space) to 90 (Z), a byte a row, bit 7 the left pixel
font:
        .byte   0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00 @ space
        .byte   0x10, 0x10, 0x10, 0x10, 0x10, 0x00, 0x10, 0x00 @ !
        .byte   0x28, 0x28, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00 @ "
        .byte   0x28, 0x7C, 0x28, 0x28, 0x7C, 0x28, 0x00, 0x00 @ #
        .byte   0x10, 0x3C, 0x50, 0x38, 0x14, 0x78, 0x10, 0x00 @ $
        .byte   0x64, 0x64, 0x08, 0x10, 0x20, 0x4C, 0x4C, 0x00 @ %
        .byte   0x30, 0x48, 0x50, 0x20, 0x54, 0x48, 0x34, 0x00 @ &
        .byte   0x10, 0x10, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00 @ '
        .byte   0x08, 0x10, 0x20, 0x20, 0x20, 0x10, 0x08, 0x00 @ (
        .byte   0x20, 0x10, 0x08, 0x08, 0x08, 0x10, 0x20, 0x00 @ )
        .byte   0x00, 0x10, 0x54, 0x38, 0x54, 0x10, 0x00, 0x00 @ *
        .byte   0x00, 0x10, 0x10, 0x7C, 0x10, 0x10, 0x00, 0x00 @ +
        .byte   0x00, 0x00, 0x00, 0x00, 0x30, 0x10, 0x20, 0x00 @ ,
        .byte   0x00, 0x00, 0x00, 0x7C, 0x00, 0x00, 0x00, 0x00 @ -
        .byte   0x00, 0x00, 0x00, 0x00, 0x00, 0x30, 0x30, 0x00 @ .
        .byte   0x00, 0x04, 0x08, 0x10, 0x20, 0x40, 0x00, 0x00 @ /
        .byte   0x38, 0x44, 0x4C, 0x54, 0x64, 0x44, 0x38, 0x00 @ 0
        .byte   0x10, 0x30, 0x10, 0x10, 0x10, 0x10, 0x38, 0x00 @ 1
        .byte   0x38, 0x44, 0x04, 0x08, 0x10, 0x20, 0x7C, 0x00 @ 2
        .byte   0x7C, 0x08, 0x10, 0x08, 0x04, 0x44, 0x38, 0x00 @ 3
        .byte   0x08, 0x18, 0x28, 0x48, 0x7C, 0x08, 0x08, 0x00 @ 4
        .byte   0x7C, 0x40, 0x78, 0x04, 0x04, 0x44, 0x38, 0x00 @ 5
        .byte   0x18, 0x20, 0x40, 0x78, 0x44, 0x44, 0x38, 0x00 @ 6
        .byte   0x7C, 0x04, 0x08, 0x10, 0x20, 0x20, 0x20, 0x00 @ 7
        .byte   0x38, 0x44, 0x44, 0x38, 0x44, 0x44, 0x38, 0x00 @ 8
        .byte   0x38, 0x44, 0x44, 0x3C, 0x04, 0x08, 0x30, 0x00 @ 9
        .byte   0x00, 0x30, 0x30, 0x00, 0x30, 0x30, 0x00, 0x00 @ :
        .byte   0x00, 0x30, 0x30, 0x00, 0x30, 0x10, 0x20, 0x00 @ ;
        .byte   0x08, 0x10, 0x20, 0x40, 0x20, 0x10, 0x08, 0x00 @ <
        .byte   0x00, 0x00, 0x7C, 0x00, 0x7C, 0x00, 0x00, 0x00 @ =
        .byte   0x20, 0x10, 0x08, 0x04, 0x08, 0x10, 0x20, 0x00 @ >
        .byte   0x38, 0x44, 0x04, 0x08, 0x10, 0x00, 0x10, 0x00 @ ?
        .byte   0x38, 0x44, 0x5C, 0x54, 0x5C, 0x40, 0x38, 0x00 @ @
        .byte   0x38, 0x44, 0x44, 0x7C, 0x44, 0x44, 0x44, 0x00 @ A
        .byte   0x78, 0x44, 0x44, 0x78, 0x44, 0x44, 0x78, 0x00 @ B
        .byte   0x38, 0x44, 0x40, 0x40, 0x40, 0x44, 0x38, 0x00 @ C
        .byte   0x78, 0x44, 0x44, 0x44, 0x44, 0x44, 0x78, 0x00 @ D
        .byte   0x7C, 0x40, 0x40, 0x78, 0x40, 0x40, 0x7C, 0x00 @ E
        .byte   0x7C, 0x40, 0x40, 0x78, 0x40, 0x40, 0x40, 0x00 @ F
        .byte   0x38, 0x44, 0x40, 0x5C, 0x44, 0x44, 0x3C, 0x00 @ G
        .byte   0x44, 0x44, 0x44, 0x7C, 0x44, 0x44, 0x44, 0x00 @ H
        .byte   0x38, 0x10, 0x10, 0x10, 0x10, 0x10, 0x38, 0x00 @ I
        .byte   0x1C, 0x08, 0x08, 0x08, 0x08, 0x48, 0x30, 0x00 @ J
        .byte   0x44, 0x48, 0x50, 0x60, 0x50, 0x48, 0x44, 0x00 @ K
        .byte   0x40, 0x40, 0x40, 0x40, 0x40, 0x40, 0x7C, 0x00 @ L
        .byte   0x44, 0x6C, 0x54, 0x54, 0x44, 0x44, 0x44, 0x00 @ M
        .byte   0x44, 0x44, 0x64, 0x54, 0x4C, 0x44, 0x44, 0x00 @ N
        .byte   0x38, 0x44, 0x44, 0x44, 0x44, 0x44, 0x38, 0x00 @ O
        .byte   0x78, 0x44, 0x44, 0x78, 0x40, 0x40, 0x40, 0x00 @ P
        .byte   0x38, 0x44, 0x44, 0x44, 0x54, 0x48, 0x34, 0x00 @ Q
        .byte   0x78, 0x44, 0x44, 0x78, 0x50, 0x48, 0x44, 0x00 @ R
        .byte   0x3C, 0x40, 0x40, 0x38, 0x04, 0x04, 0x78, 0x00 @ S
        .byte   0x7C, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x00 @ T
        .byte   0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x38, 0x00 @ U
        .byte   0x44, 0x44, 0x44, 0x44, 0x44, 0x28, 0x10, 0x00 @ V
        .byte   0x44, 0x44, 0x44, 0x54, 0x54, 0x54, 0x28, 0x00 @ W
        .byte   0x44, 0x44, 0x28, 0x10, 0x28, 0x44, 0x44, 0x00 @ X
        .byte   0x44, 0x44, 0x28, 0x10, 0x10, 0x10, 0x10, 0x00 @ Y
        .byte   0x7C, 0x04, 0x08, 0x10, 0x20, 0x40, 0x7C, 0x00 @ Z
