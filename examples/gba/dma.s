; DMA: DMA3 copies and fills the graphics, HBlank DMA paints a colour and a scroll per line.
; DMA3 copies the palette from ROM and the font from EWRAM to VRAM, and fills the map. Then two
; HBlank DMA channels run every scanline: DMA0 writes the backdrop colour (a moving rainbow)
; and DMA2 the horizontal scroll of the text layer (a wave), both from tables in IWRAM.
;
;   necro -t gba -o dma.gba examples/gba/dma.s

@ The four DMA channels each have a source (SAD), a destination (DAD) and a 32-bit control
@ word (CNT), at $040000B0 (DMA0), $BC (DMA1), $C8 (DMA2) and $D4 (DMA3):
@
@   bits 0-15  count of units to transfer          bits 23-24 source: 0 increment, 2 fixed
@   bits 21-22 destination: 0 increment, 2 fixed,   bit 25     repeat at every start event
@              3 increment and reload on repeat     bit 26     32-bit units (else 16-bit)
@   bits 28-29 start: 0 now, 1 VBlank, 2 HBlank     bit 31     enable
@
@ The CPU stops while a transfer runs: a DMA3 copy is the fastest way to move a block. A fixed
@ source turns a copy into a fill. Only DMA3 can read the cartridge ROM, and DMA0 can reach
@ internal memory only, so the per-line tables are in IWRAM.
@
@ An HBlank DMA with repeat and a count of 1 copies one unit at the end of every visible line,
@ the source advancing and the destination fixed: the next line gets the next table entry.
@ It does not run in the vertical blank, where this program restarts it, writing line 0's
@ values itself and pointing the source at line 1's entries.

        .cartridge
        .cartridge_title "DMA"

MAP         = VRAM + 31 * 0x800     @ BG0 map
FONT_BUFFER = EWRAM                 @ the font's tiles, made by the CPU before the DMA copy
RAINBOW     = IWRAM                 @ 224 colours: 160 lines + 64 for the moving start
WAVE        = IWRAM + 0x200         @ 224 scroll values

DMA0SAD = IO + 0xb0
DMA2SAD = IO + 0xc8
DMA3SAD = IO + 0xd4
@ DADs are SAD + 4, CNTs SAD + 8

DMA_NOW_32  = 0x84000000            @ enable, start now, 32-bit units
DMA_FILL_32 = 0x85000000            @ the same with a fixed source
DMA_HBLANK  = 0xa2400000            @ enable, at HBlank, repeat, 16-bit, fixed destination

        .arm
start:
        ldr     r0, =REG_DISPCNT    @ forced blank while loading
        mov     r1, #0x80
        strh    r1, [r0]

        @ DMA3 fill: clear the first 64 KiB of VRAM (16384 words of 0)
        ldr     r0, =zero
        ldr     r1, =VRAM
        ldr     r2, =DMA_FILL_32 | 16384
        bl      dma3

        @ DMA3 copy from ROM: the colours of palettes 0 and 1 (18 halfwords = 9 words)
        ldr     r0, =palettes
        ldr     r1, =PALRAM
        ldr     r2, =DMA_NOW_32 | 9
        bl      dma3

        @ the CPU expands the font into EWRAM, then DMA3 copies all 59 tiles to VRAM at once
        ldr     r0, =font
        ldr     r1, =FONT_BUFFER
        mov     r2, #59 * 8
        bl      expand_font
        ldr     r0, =FONT_BUFFER
        ldr     r1, =VRAM
        ldr     r2, =DMA_NOW_32 | (59 * 32 / 4)
        bl      dma3

        @ DMA3 fill of the map: every entry the '.' tile in palette 1, a grid of grey dots
        ldr     r0, =dots
        ldr     r1, =MAP
        ldr     r2, =DMA_FILL_32 | 512  @ 1024 halfword entries = 512 words
        bl      dma3

        ldr     r4, =lines          @ the text, printed by the CPU
.text:  ldrb    r1, [r4], #1        @ row (0 = the end)
        cmp     r1, #0
        beq     .tables
        ldrb    r2, [r4], #1        @ column
        ldr     r0, =MAP
        add     r1, r2, r1, lsl #5
        add     r1, r0, r1, lsl #1
        mov     r0, r4
        bl      print
        mov     r4, r0
        b       .text

        @ the per-line tables: entry i of the rainbow is a colour whose red, green and blue
        @ follow sines a third of a period apart; the wave is the same sine
.tables:
        ldr     r0, =RAINBOW
        ldr     r1, =WAVE
        ldr     r2, =sine
        mov     r3, #0              @ r3 = entry 0-223
.entry: and     r4, r3, #63
        ldrsb   r5, [r2, r4]        @ red = 9 + 7 sin
        add     r5, r5, #9
        add     r4, r3, #21
        and     r4, r4, #63
        ldrsb   r6, [r2, r4]        @ green: a third of a period later
        add     r6, r6, #9
        add     r4, r3, #42
        and     r4, r4, #63
        ldrsb   r7, [r2, r4]        @ blue: two thirds
        add     r7, r7, #9
        orr     r5, r5, r6, lsl #5
        orr     r5, r5, r7, lsl #10
        strh    r5, [r0], #2
        and     r4, r3, #63         @ the wave: 3 sin, a period every 64 lines
        ldrsb   r5, [r2, r4]
        mov     r5, r5, asr #1
        strh    r5, [r1], #2
        add     r3, r3, #1
        cmp     r3, #224
        bne     .entry

        ldr     r0, =REG_BG0CNT     @ BG0: character block 0, screen block 31
        mov     r1, #31 << 8
        strh    r1, [r0]
        ldr     r0, =REG_DISPCNT    @ mode 0, BG0 on
        mov     r1, #1 << 8
        strh    r1, [r0]

        mov     r11, #0             @ r11 = frame counter
main:
        bl      wait_vblank
        and     r10, r11, #63       @ r10 = this frame's starting entry (both tables repeat
        mov     r10, r10, lsl #1    @ every 64 entries), in bytes

        @ DMA0: the backdrop colour (palette RAM entry 0)
        ldr     r0, =DMA0SAD
        mov     r1, #0
        str     r1, [r0, #8]        @ stop it (control word 0)
        ldr     r2, =RAINBOW
        add     r2, r2, r10
        ldrh    r1, [r2], #2        @ line 0's colour, written now...
        ldr     r3, =PALRAM
        strh    r1, [r3]
        str     r2, [r0]            @ ...the DMA does lines 1-159
        str     r3, [r0, #4]
        ldr     r1, =DMA_HBLANK | 1
        str     r1, [r0, #8]

        @ DMA2: BG0's horizontal scroll
        ldr     r0, =DMA2SAD
        mov     r1, #0
        str     r1, [r0, #8]
        ldr     r2, =WAVE
        add     r2, r2, r10
        ldrh    r1, [r2], #2
        ldr     r3, =REG_BG0HOFS
        strh    r1, [r3]
        str     r2, [r0]
        str     r3, [r0, #4]
        ldr     r1, =DMA_HBLANK | 1
        str     r1, [r0, #8]

        add     r11, r11, #1
        b       main

@ ---------------------------------------------------------------------------------------------
@ dma3: r0 = source, r1 = destination, r2 = control word (count in the low half). Writing the
@ control word with bit 31 set starts the transfer; the CPU waits until it is done.
dma3:
        ldr     r3, =DMA3SAD
        str     r0, [r3]
        str     r1, [r3, #4]
        str     r2, [r3, #8]
        bx      lr

@ wait_vblank: returns at the start of the vertical blank (VCOUNT reaches 160)
wait_vblank:
        ldr     r0, =REG_VCOUNT
.in:    ldrh    r1, [r0]
        cmp     r1, #160
        bhs     .in
.out:   ldrh    r1, [r0]
        cmp     r1, #160
        blo     .out
        bx      lr

@ print: r0 = zero-terminated upper case string, r1 = map address; returns r0 past the zero
print:
        ldrb    r3, [r0], #1
        cmp     r3, #0
        bxeq    lr
        sub     r3, r3, #32
        strh    r3, [r1], #2
        b       print

@ expand_font: r0 = 1bpp font (a byte a row, bit 7 the left pixel), r1 = 4bpp tiles,
@ r2 = rows. A set pixel becomes colour 1, a clear pixel below and to the right of a set pixel
@ of the row above colour 2 (the shadow), any other pixel colour 0 (transparent).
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
.px:    mov     r8, #0              @ transparent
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
        .align  2
zero:   .word   0
DOT = (46 - 32) | (1 << 12)         @ the '.' tile, palette 1
dots:   .hword  DOT, DOT            @ two map entries: one word for a 32-bit fill
palettes:
        .hword  0                   @ palette 0, colour 0: backdrop (rewritten every line)
        .hword  0x7fff              @ 1: white letters
        .hword  (1) | (1 << 5) | (4 << 10)  @ 2: shadow
        .fill   13 * 2, 0
        .hword  0                   @ palette 1, colour 0: transparent
        .hword  (6) | (6 << 5) | (8 << 10)  @ 1: the dots, dark grey

lines:                              @ row, column, text; row 0 ends the list
        .byte   3, 5
        .asciiz "DIRECT MEMORY ACCESS"
        .byte   7, 3
        .asciiz "DMA3: COPIES AND FILLS"
        .byte   10, 3
        .asciiz "DMA0: A COLOUR PER LINE"
        .byte   13, 3
        .asciiz "DMA2: A SCROLL PER LINE"
        .byte   0

sine:                               @ 7 * sin(2 * pi * n / 64)
        .byte   0, 1, 1, 2, 3, 3, 4, 4, 5, 5, 6, 6, 6, 7, 7, 7
        .byte   7, 7, 7, 7, 6, 6, 6, 5, 5, 4, 4, 3, 3, 2, 1, 1
        .byte   0, -1, -1, -2, -3, -3, -4, -4, -5, -5, -6, -6, -6, -7, -7, -7
        .byte   -7, -7, -7, -7, -6, -6, -6, -5, -5, -4, -4, -3, -3, -2, -1, -1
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
