; Input: the ten buttons on screen, each lighting up while it is held; the D-pad moves a ball.
; Reads REG_KEYINPUT once a frame. Every button's box is drawn with its own 16-colour palette,
; so lighting a box up is a single palette write; the ball is a sprite.
;
;   necro -t gba -o input.gba examples/gba/input.s

@ The keypad:
@
@ * REG_KEYINPUT ($04000130) has a bit for each of the ten buttons, 0 while it is pressed:
@   bit 0 A, 1 B, 2 Select, 3 Start, 4 Right, 5 Left, 6 Up, 7 Down, 8 R, 9 L. Inverting it
@   gives the usual 1 = pressed.
@ * Reading it once a frame is enough (REG_KEYCNT can also raise an interrupt on a key, to
@   wake the console from sleep).
@
@ The boxes: a tile's pixels are colour numbers 0-15, and the map entry's palette number (bits
@ 12-15) picks which 16 colours they mean. Box n uses palette n; changing colour 1 of palette n
@ (the box's background) in palette RAM recolours every tile of that box at once.

        .cartridge
        .cartridge_title "INPUT"

MAP         = VRAM + 31 * 0x800     @ BG0 map
SCREEN_PAL  = 15                    @ the palette of everything that is not a box
BALL_TILE   = 0                     @ in OBJ VRAM

        .arm
start:
        ldr     r0, =REG_DISPCNT    @ forced blank while loading
        mov     r1, #0x80
        strh    r1, [r0]

        @ palettes 0-9 (the boxes) and 15 (the screen): colour 1 background, 2 letters,
        @ 3 shadow. Palette RAM is not cleared at power on, so every colour is written.
        ldr     r1, =PALRAM
        mov     r2, #0              @ r2 = palette number
.pal:   ldr     r3, =RELEASED       @ colour 1: the box when released
        cmp     r2, #SCREEN_PAL
        ldreq   r3, =SCREEN         @ (or the screen's colour)
        strh    r3, [r1, #2]
        ldr     r3, =LETTERS
        strh    r3, [r1, #4]
        ldr     r3, =SHADOW
        strh    r3, [r1, #6]
        add     r1, r1, #32
        add     r2, r2, #1
        cmp     r2, #16
        bne     .pal
        ldr     r0, =PALRAM         @ colour 0 of palette 0: the backdrop
        ldr     r1, =SCREEN
        strh    r1, [r0]
        ldr     r0, =PALRAM + 0x200 @ the ball's colours: OBJ palette 0
        ldr     r1, =ball_palette
        ldmia   r1, {r1-r2}
        stmia   r0, {r1-r2}

        @ the font: characters 32-90 in tiles 0-58
        ldr     r0, =font
        ldr     r1, =VRAM
        mov     r2, #59 * 8
        bl      expand_font

        @ the ball: one 8x8 tile in OBJ VRAM
        ldr     r0, =ball_art
        ldr     r1, =VRAM + 0x10000 + BALL_TILE * 32
        mov     r2, #8
.ball:  mov     r4, #0
        mov     r5, #0
.bpx:   ldrb    r3, [r0], #1
        subs    r3, r3, #'0'        @ '.' becomes 0, a digit its value
        movlt   r3, #0
        orr     r4, r4, r3, lsl r5
        add     r5, r5, #4
        cmp     r5, #32
        bne     .bpx
        str     r4, [r1], #4
        subs    r2, r2, #1
        bne     .ball

        @ the whole map: spaces in the screen's palette
        ldr     r0, =MAP
        mov     r1, #SCREEN_PAL << 12   @ tile 0 = space
        mov     r2, #1024
.cls:   strh    r1, [r0], #2
        subs    r2, r2, #1
        bne     .cls

        ldr     r0, =title          @ the title, centred on row 1
        ldr     r1, =MAP + (1 * 32 + 6) * 2
        mov     r2, #SCREEN_PAL << 12
        bl      print

        @ the ten boxes: a row of spaces, the label, a row of spaces, in palette n
        ldr     r4, =boxes
        mov     r5, #0              @ r5 = button number = palette number
.box:   ldrb    r6, [r4], #1        @ column
        ldrb    r7, [r4], #1        @ row
        ldr     r8, =MAP            @ r8 = the map address of the label's row
        add     r7, r6, r7, lsl #5
        add     r8, r8, r7, lsl #1
        mov     r9, #0              @ r9 = the label's length
.len:   ldrb    r0, [r4, r9]
        cmp     r0, #0
        addne   r9, r9, #1
        bne     .len
        mov     r2, r5, lsl #12     @ the rows above and below: spaces of the same width
        mov     r0, #0
.edge:  strh    r2, [r8, #-64]      @ one row up is 32 entries, 64 bytes, before
        strh    r2, [r8, #64]
        add     r8, r8, #2
        add     r0, r0, #1
        cmp     r0, r9
        bne     .edge
        sub     r1, r8, r9, lsl #1  @ the label itself
        mov     r0, r4
        bl      print
        add     r4, r4, r9          @ next entry, after the label's terminating zero
        add     r4, r4, #1
        add     r5, r5, #1
        cmp     r5, #10
        bne     .box

        ldr     r0, =REG_BG0CNT     @ BG0: character block 0, screen block 31
        mov     r1, #31 << 8
        strh    r1, [r0]
        ldr     r0, =REG_DISPCNT    @ mode 0, 1D sprites, BG0 and sprites on
        ldr     r1, =(1 << 6) | (1 << 8) | (1 << 12)
        strh    r1, [r0]

        ldr     r0, =OAM            @ hide the 127 sprites after the ball
        add     r0, r0, #8
        mov     r1, #0x200          @ attribute 0 bit 9: hide
        mov     r2, #127
.hide:  strh    r1, [r0], #8
        subs    r2, r2, #1
        bne     .hide

        mov     r10, #116           @ r10, r11 = the ball's X and Y
        mov     r11, #120

main:
        ldr     r0, =REG_KEYINPUT   @ r9 = the buttons held, 1 = pressed
        ldrh    r9, [r0]
        mvn     r9, r9
        ldr     r0, =0x3ff
        and     r9, r9, r0

        tst     r9, #1 << 4         @ the D-pad moves the ball, inside the screen
        addne   r10, r10, #1
        tst     r9, #1 << 5
        subne   r10, r10, #1
        tst     r9, #1 << 6
        subne   r11, r11, #1
        tst     r9, #1 << 7
        addne   r11, r11, #1
        cmp     r10, #0
        movlt   r10, #0
        cmp     r10, #232
        movgt   r10, #232
        cmp     r11, #24
        movlt   r11, #24
        cmp     r11, #152
        movgt   r11, #152

        bl      wait_vblank

        @ colour 1 of palette n: lit while button n is held
        ldr     r1, =PALRAM + 2
        ldr     r2, =lit
        ldr     r3, =RELEASED
        mov     r0, #0
.lite:  ldrh    r4, [r2], #2        @ this button's lit colour
        tst     r9, #1
        moveq   r4, r3              @ released
        strh    r4, [r1], #32       @ next palette
        mov     r9, r9, lsr #1
        add     r0, r0, #1
        cmp     r0, #10
        bne     .lite

        ldr     r0, =OAM            @ the ball: sprite 0, 8x8, at (r10, r11)
        strh    r11, [r0]           @ attribute 0: Y
        strh    r10, [r0, #2]       @ attribute 1: X, size 0
        mov     r1, #BALL_TILE
        strh    r1, [r0, #4]        @ attribute 2: tile
        b       main

@ ---------------------------------------------------------------------------------------------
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

@ expand_font: r0 = 1bpp font (a byte a row, bit 7 the left pixel), r1 = 4bpp tiles,
@ r2 = rows. A set pixel becomes colour 2, a clear pixel below and to the right of a set pixel
@ of the row above colour 3 (the shadow), any other pixel colour 1 (the background).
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
.px:    mov     r8, #1              @ background
        tst     r9, #0x80
        movne   r8, #3              @ shadow
        tst     r3, #0x80
        movne   r8, #2              @ letter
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
.macro rgb red, green, blue
        .hword  (red) | ((green) << 5) | ((blue) << 10)
.endmacro

SCREEN   = (3) | (4 << 5) | (8 << 10)       @ dark blue
RELEASED = (8) | (9 << 5) | (12 << 10)      @ grey
LETTERS  = (31) | (31 << 5) | (31 << 10)    @ white
SHADOW   = (1) | (1 << 5) | (3 << 10)       @ near black

lit:                                @ each button's colour while held, in REG_KEYINPUT order
        rgb     29, 6, 6            @ A: red
        rgb     28, 22, 2           @ B: yellow
        rgb     18, 6, 26           @ Select: purple
        rgb     18, 6, 26           @ Start: purple
        rgb     4, 14, 30           @ Right: blue
        rgb     4, 14, 30           @ Left
        rgb     4, 14, 30           @ Up
        rgb     4, 14, 30           @ Down
        rgb     4, 22, 8            @ R: green
        rgb     4, 22, 8            @ L

        .align  2
ball_palette:
        rgb     0, 0, 0             @ 0: transparent
        rgb     31, 24, 4           @ 1: ball
        rgb     31, 31, 24          @ 2: highlight
        rgb     20, 10, 0           @ 3: edge

ball_art:
        .ascii  "..3333.."
        .ascii  ".311113."
        .ascii  "31221113"
        .ascii  "31211113"
        .ascii  "31111113"
        .ascii  "31111113"
        .ascii  ".311113."
        .ascii  "..3333.."

title:  .asciiz "PRESS THE BUTTONS"
boxes:                              @ column, row, label; in REG_KEYINPUT order
        .byte   24, 9
        .asciiz " A "
        .byte   20, 11
        .asciiz " B "
        .byte   9, 16
        .asciiz " SELECT "
        .byte   18, 16
        .asciiz " START "
        .byte   8, 10
        .asciiz " RIGHT "
        .byte   1, 10
        .asciiz " LEFT "
        .byte   5, 7
        .asciiz " UP "
        .byte   4, 13
        .asciiz " DOWN "
        .byte   26, 4
        .asciiz " R "
        .byte   1, 4
        .asciiz " L "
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
