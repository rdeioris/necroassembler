; Video: text and a tiled pattern on two background layers in mode 0.
; Sets up mode 0 with BG0 (text with a drop shadow, on a panel) over BG1 (a repeating pattern),
; loads 16-colour palettes and builds the 4bpp tiles in VRAM from a 1bpp font and ASCII art.
;
;   necro -t gba -o video.gba examples/gba/video.s

@ How the tiled modes work:
@
@ * Palette RAM (PALRAM, $05000000) holds 256 background colours, 15-bit BGR (bits 0-4 red,
@   5-9 green, 10-14 blue). In 16-colour (4bpp) mode they are 16 palettes of 16 colours; colour 0
@   of every palette is transparent, and BG colour 0 of palette 0 is the backdrop.
@ * VRAM ($06000000) is split into four 16 KiB character blocks (tiles) and, overlapping them,
@   32 screen blocks of 2 KiB (maps). A 4bpp tile is 32 bytes: 8 rows of 4 bytes, two pixels a
@   byte, the left pixel in the low nibble.
@ * A map is 32x32 halfword entries: bits 0-9 the tile number, 10 and 11 flip, 12-15 the palette.
@ * REG_BGxCNT says where a layer's tiles (character base) and map (screen base) are.
@
@ Here BG0 and BG1 share the tiles in character block 0; BG0's map is screen block 31
@ ($0600F800) and BG1's is screen block 30 ($0600F000), well above the tiles.

        .cartridge
        .cartridge_title "VIDEO"

TEXT_MAP    = VRAM + 31 * 0x800     @ BG0 map: screen block 31
PATTERN_MAP = VRAM + 30 * 0x800     @ BG1 map: screen block 30
FONT_TILES  = VRAM                  @ tiles 0-58: the characters 32 to 90
BLANK_TILE  = 64                    @ all colour 0: transparent
PATTERN_TILE = 65                   @ tiles 65 and 66: the background pattern

        .arm
start:
        ldr     r0, =REG_DISPCNT    @ forced blank while loading: VRAM is fast and nothing
        mov     r1, #0x80           @ half-drawn is shown
        strh    r1, [r0]

        ldr     r0, =VRAM           @ VRAM is not cleared at power on: clear all 96 KiB
        mov     r1, #0x18000
        bl      clear

        @ palettes: 16 colours of palette 0 for the pattern, then palettes 1-3 for the text
        ldr     r0, =palette
        ldr     r1, =PALRAM
        mov     r2, #64             @ 4 palettes of 16 halfwords
.pal:   ldrh    r3, [r0], #2
        strh    r3, [r1], #2
        subs    r2, r2, #1
        bne     .pal

        @ the font, 59 characters of 8 rows: tiles 0-58
        ldr     r0, =font
        ldr     r1, =FONT_TILES
        mov     r2, #59 * 8
        bl      expand_font

        @ the two pattern tiles, from ASCII art
        ldr     r0, =pattern_art
        ldr     r1, =VRAM + PATTERN_TILE * 32
        mov     r2, #16             @ 2 tiles of 8 rows
        bl      ascii_to_4bpp

        @ BG1's map: the two pattern tiles as a checkerboard, palette 0
        ldr     r0, =PATTERN_MAP
        mov     r1, #0              @ r1 = row
.prow:  mov     r2, #0              @ r2 = column
.pcol:  eor     r3, r1, r2          @ (row xor column) and 1 picks the tile
        and     r3, r3, #1
        add     r3, r3, #PATTERN_TILE
        strh    r3, [r0], #2
        add     r2, r2, #1
        cmp     r2, #32
        bne     .pcol
        add     r1, r1, #1
        cmp     r1, #32
        bne     .prow

        @ BG0's map: transparent everywhere...
        ldr     r0, =TEXT_MAP
        mov     r1, #BLANK_TILE
        mov     r2, #32 * 32
.blank: strh    r1, [r0], #2
        subs    r2, r2, #1
        bne     .blank

        @ ...except a panel of spaces (the space tile is all colour 3, the panel colour):
        @ 26x10 cells from column 2, row 5
        ldr     r0, =TEXT_MAP + (5 * 32 + 2) * 2
        mov     r1, #0x1000         @ tile 0 (space), palette 1
        mov     r2, #10             @ rows
.panr:  mov     r3, #26             @ columns
.panc:  strh    r1, [r0], #2
        subs    r3, r3, #1
        bne     .panc
        add     r0, r0, #(32 - 26) * 2
        subs    r2, r2, #1
        bne     .panr

        @ the text, each line with its own palette: the same tiles in other colours
        ldr     r0, =line1
        ldr     r1, =TEXT_MAP + (7 * 32 + 8) * 2
        mov     r2, #1 << 12        @ palette 1: yellow
        bl      print
        ldr     r0, =line2
        ldr     r1, =TEXT_MAP + (10 * 32 + 3) * 2
        mov     r2, #2 << 12        @ palette 2: white
        bl      print
        ldr     r0, =line3
        ldr     r1, =TEXT_MAP + (12 * 32 + 6) * 2
        mov     r2, #3 << 12        @ palette 3: light blue
        bl      print

        @ BG0: priority 0 (in front), character block 0, 16 colours, screen block 31, 256x256
        ldr     r0, =REG_BG0CNT
        ldr     r1, =(0 << 0) | (0 << 2) | (31 << 8)
        strh    r1, [r0]
        @ BG1: priority 1 (behind BG0), character block 0, screen block 30
        ldr     r0, =REG_BG1CNT
        ldr     r1, =(1 << 0) | (0 << 2) | (30 << 8)
        strh    r1, [r0]

        @ mode 0, BG0 and BG1 on (bits 8 and 9), forced blank off: the picture appears
        ldr     r0, =REG_DISPCNT
        ldr     r1, =0 | (1 << 8) | (1 << 9)
        strh    r1, [r0]

forever:
        b       forever

@ ---------------------------------------------------------------------------------------------
@ clear: r0 = address, r1 = bytes (a multiple of 32); zeroes them 32 bytes at a time
clear:
        mov     r2, #0
        mov     r3, #0
        mov     r4, #0
        mov     r5, #0
        mov     r6, #0
        mov     r7, #0
        mov     r8, #0
        mov     r9, #0
.loop:  stmia   r0!, {r2-r9}
        subs    r1, r1, #32
        bne     .loop
        bx      lr

@ expand_font: r0 = 1bpp font (a byte a row, bit 7 the left pixel), r1 = 4bpp tiles,
@ r2 = rows. A set pixel becomes colour 1, a clear pixel just below and to the right of a set
@ pixel in the row above becomes colour 2 (the shadow), any other pixel colour 3 (the panel).
expand_font:
        mov     r6, #0              @ r6 = the row above (0 for a glyph's first row)
        mov     r7, #0              @ r7 = row number in the glyph
.row:   ldrb    r3, [r0], #1        @ r3 = this row
        mvn     r9, r3
        and     r9, r9, r6, lsr #1  @ r9 = shadow: the row above moved right, minus this row
        mov     r4, #0              @ r4 = the 8 pixels being built
        mov     r5, #0              @ r5 = shift of this pixel's nibble
.px:    tst     r3, #0x80
        movne   r8, #1              @ letter
        bne     .put
        tst     r9, #0x80
        movne   r8, #2              @ shadow
        moveq   r8, #3              @ panel
.put:   orr     r4, r4, r8, lsl r5
        mov     r3, r3, lsl #1
        mov     r9, r9, lsl #1
        add     r5, r5, #4
        cmp     r5, #32
        bne     .px
        str     r4, [r1], #4
        mov     r6, r3, lsr #8      @ remember this row (shifted out by 8 above)
        add     r7, r7, #1
        cmp     r7, #8              @ a new glyph starts with an empty row above
        moveq   r7, #0
        moveq   r6, #0
        subs    r2, r2, #1
        bne     .row
        bx      lr

@ ascii_to_4bpp: r0 = ASCII art, 8 characters a row ('.' = colour 0, '1'-'9' = colours 1-9),
@ r1 = 4bpp tiles, r2 = rows
ascii_to_4bpp:
.row:   mov     r4, #0
        mov     r5, #0
.px:    ldrb    r3, [r0], #1
        subs    r3, r3, #'0'        @ a digit becomes its value, '.' (below '0') becomes 0
        movlt   r3, #0
        orr     r4, r4, r3, lsl r5
        add     r5, r5, #4
        cmp     r5, #32
        bne     .px
        str     r4, [r1], #4
        subs    r2, r2, #1
        bne     .row
        bx      lr

@ print: r0 = zero-terminated upper case string, r1 = map address, r2 = palette << 12.
@ The font starts at character 32, so a character's tile number is its code minus 32.
print:
        ldrb    r3, [r0], #1
        cmp     r3, #0
        bxeq    lr
        sub     r3, r3, #32
        orr     r3, r3, r2
        strh    r3, [r1], #2
        b       print

@ ---------------------------------------------------------------------------------------------
@ RGB15(r, g, b) with each component 0-31
.macro rgb red, green, blue
        .hword  (red) | ((green) << 5) | ((blue) << 10)
.endmacro

palette:
        @ palette 0: the backdrop and the pattern
        rgb     2, 3, 10            @ 0: backdrop (also behind everything transparent)
        rgb     4, 6, 16            @ 1: pattern, dark blue
        rgb     7, 10, 22           @ 2: pattern, blue
        rgb     12, 16, 27          @ 3: pattern, light blue
        .fill   12 * 2, 0
        @ palette 1: yellow text; 2: white text; 3: light blue text. Colour 2 is the shadow and
        @ colour 3 the panel in all three
        rgb     0, 0, 0
        rgb     31, 27, 8
        rgb     1, 1, 4
        rgb     5, 5, 12
        .fill   12 * 2, 0
        rgb     0, 0, 0
        rgb     31, 31, 31
        rgb     1, 1, 4
        rgb     5, 5, 12
        .fill   12 * 2, 0
        rgb     0, 0, 0
        rgb     16, 26, 31
        rgb     1, 1, 4
        rgb     5, 5, 12
        .fill   12 * 2, 0

pattern_art:
        .ascii  "11111111"          @ tile 65: a diamond
        .ascii  "11122111"
        .ascii  "11233211"
        .ascii  "12333321"
        .ascii  "12333321"
        .ascii  "11233211"
        .ascii  "11122111"
        .ascii  "11111111"
        .ascii  "22222222"          @ tile 66: a small dot
        .ascii  "22222222"
        .ascii  "22211222"
        .ascii  "22111122"
        .ascii  "22111122"
        .ascii  "22211222"
        .ascii  "22222222"
        .ascii  "22222222"

line1:  .asciiz "NECROASSEMBLER"
line2:  .asciiz "HELLO, GAME BOY ADVANCE!"
line3:  .asciiz "MODE 0, TWO LAYERS"
        .align  2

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
