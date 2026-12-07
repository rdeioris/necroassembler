; Bitmap: bouncing balls and a wave drawn pixel by pixel in mode 4, with page flipping.
; Mode 4 is a 240x160 bitmap of 8-bit pixels (indices into the 256-colour BG palette) with two
; pages. Every frame the program redraws the hidden page (background bands, a sine wave of
; dots, three shaded balls) and then shows it by flipping REG_DISPCNT bit 4, so the picture
; being drawn is never seen half done.
;
;   necro -t gba -o bitmap.gba examples/gba/bitmap.s

@ The bitmap modes:
@
@ * Mode 3: 240x160, 16-bit colour (15-bit BGR) per pixel, one page at $06000000 (75 KiB).
@ * Mode 4: 240x160, 8-bit palette indices, two pages: $06000000 and $0600A000. REG_DISPCNT
@   bit 4 picks the page displayed. The bitmap is BG2 (REG_DISPCNT bit 10).
@ * Mode 5: 160x128, 16-bit colour, two pages.
@
@ The pixel at (x, y) of a mode 4 page is the byte at page + y * 240 + x. VRAM ignores byte
@ writes for the bitmap (a byte is written to both pixels of the halfword), so plotting a
@ single pixel reads the halfword, replaces one byte and writes the halfword back.

        .cartridge
        .cartridge_title "BITMAP"

PAGE0    = VRAM
PAGE1    = VRAM + 0xa000
BALLS    = IWRAM                    @ 3 balls: X, Y, speed X, speed Y (words)
NUM_BALLS = 3
RADIUS   = 12
WAVE_COLOUR = 64

        .arm
start:
        ldr     r0, =REG_DISPCNT    @ forced blank while setting up
        mov     r1, #0x80
        strh    r1, [r0]

        @ palette: colours 1-20 the background bands, from blue to purple
        ldr     r0, =PALRAM + 2
        mov     r1, #1
.band:  mov     r2, r1, lsr #1      @ red = i / 2
        mov     r3, r1, lsr #3      @ green = i / 8
        add     r4, r1, #8          @ blue = 8 + i / 2
        mov     r4, r4, lsr #1
        add     r4, r4, #4
        orr     r2, r2, r3, lsl #5
        orr     r2, r2, r4, lsl #10
        strh    r2, [r0], #2
        add     r1, r1, #1
        cmp     r1, #21
        bne     .band
        @ colours 32-36, 40-44, 48-52: the balls, light to dark; 64: the wave
        ldr     r0, =ball_colours
        ldr     r1, =PALRAM + 32 * 2
        mov     r2, #3
.ballc: ldmia   r0!, {r3-r5}        @ 5 colours (and one spare halfword) = 3 words
        stmia   r1, {r3-r5}
        add     r1, r1, #16         @ the next ball's colours 8 entries further
        subs    r2, r2, #1
        bne     .ballc
        ldr     r0, =PALRAM + WAVE_COLOUR * 2
        ldr     r1, =0x7fff
        strh    r1, [r0]

        @ the bitmap is BG2, drawn through the rotation/scaling unit: its matrix must be the
        @ identity (PA = PD = 1.0 = $100, PB = PC = 0) and its reference point (0, 0). The
        @ real BIOS leaves them so at start-up; setting them does not depend on it.
        ldr     r0, =IO + 0x20      @ BG2PA, BG2PB, BG2PC, BG2PD, BG2X, BG2Y
        mov     r1, #0x100
        mov     r2, #0
        strh    r1, [r0]
        strh    r2, [r0, #2]
        strh    r2, [r0, #4]
        strh    r1, [r0, #6]
        str     r2, [r0, #8]
        str     r2, [r0, #12]

        ldr     r0, =ball_start     @ the balls' starting positions and speeds
        ldr     r1, =BALLS
        mov     r2, #NUM_BALLS * 4
.init:  ldr     r3, [r0], #4
        str     r3, [r1], #4
        subs    r2, r2, #1
        bne     .init

        ldr     r10, =PAGE1         @ r10 = the page being drawn (the hidden one)
        mov     r11, #0             @ r11 = frame counter
main:
        mov     r0, r10
        bl      draw_background

        @ the wave: one dot per column, y = 80 + 30 sin(...)
        mov     r4, #0              @ r4 = x
.wave:  add     r1, r4, r11, lsl #1 @ phase = x + 2 * frame...
        mov     r1, r1, lsr #2      @ ...a period every 256 pixels
        and     r1, r1, #63
        ldr     r2, =sine30
        ldrsb   r1, [r2, r1]
        add     r1, r1, #80         @ r1 = y
        mov     r0, r4
        mov     r2, #WAVE_COLOUR
        bl      plot
        add     r4, r4, #1
        cmp     r4, #240
        bne     .wave

        @ the balls: move, bounce off the edges, draw
        ldr     r9, =BALLS
        mov     r8, #32             @ r8 = first colour of this ball
.ball:  ldmia   r9, {r4-r7}         @ x, y, speed x, speed y
        add     r4, r4, r6
        cmp     r4, #RADIUS         @ bounce: at an edge, back inside and the speed reversed
        movlt   r4, #RADIUS
        rsblt   r6, r6, #0
        cmp     r4, #239 - RADIUS
        movgt   r4, #239 - RADIUS
        rsbgt   r6, r6, #0
        add     r5, r5, r7
        cmp     r5, #RADIUS
        movlt   r5, #RADIUS
        rsblt   r7, r7, #0
        cmp     r5, #159 - RADIUS
        movgt   r5, #159 - RADIUS
        rsbgt   r7, r7, #0
        stmia   r9!, {r4-r7}
        mov     r0, r4
        mov     r1, r5
        mov     r2, r8
        bl      draw_ball
        add     r8, r8, #8
        cmp     r8, #32 + NUM_BALLS * 8
        bne     .ball

        bl      wait_vblank         @ show the page just drawn: REG_DISPCNT bit 4 is 1 for
        ldr     r0, =REG_DISPCNT    @ page 1. Mode 4 (4), BG2 on (bit 10)
        ldr     r1, =4 | (1 << 10)
        ldr     r2, =PAGE1
        cmp     r10, r2
        orreq   r1, r1, #1 << 4
        strh    r1, [r0]
        ldreq   r10, =PAGE0         @ and draw on the other one next
        movne   r10, r2

        add     r11, r11, #1
        b       main

@ ---------------------------------------------------------------------------------------------
@ draw_background: r0 = page. 20 bands of 8 rows, band n all colour n + 1. A row is 240 bytes,
@ 60 words: 7 stores of 8 registers and one of 4.
draw_background:
        push    {r4-r9, lr}
        mov     r1, #0              @ r1 = row
        ldr     lr, =0x01010101
.row:   mov     r2, r1, lsr #3      @ colour = row / 8 + 1, in all 4 bytes of a word
        add     r2, r2, #1
        mul     r3, r2, lr
        mov     r2, r3
        mov     r4, r3
        mov     r5, r3
        mov     r6, r3
        mov     r7, r3
        mov     r8, r3
        mov     r9, r3
        stmia   r0!, {r2-r9}
        stmia   r0!, {r2-r9}
        stmia   r0!, {r2-r9}
        stmia   r0!, {r2-r9}
        stmia   r0!, {r2-r9}
        stmia   r0!, {r2-r9}
        stmia   r0!, {r2-r9}
        stmia   r0!, {r2-r5}
        add     r1, r1, #1
        cmp     r1, #160
        bne     .row
        pop     {r4-r9, pc}

@ draw_ball: r0 = centre x, r1 = centre y, r2 = first of its 5 colours. A filled circle, row
@ by row: half_width[dy] pixels each side; the colour darkens from top to bottom.
draw_ball:
        push    {r4-r9, lr}
        mov     r4, r0
        mov     r5, r1
        mov     r6, r2
        mov     r7, #-RADIUS        @ r7 = dy
.row:   ldr     r0, =half_width + RADIUS
        ldrb    r8, [r0, r7]        @ r8 = half width of this row
        rsb     r9, r8, #0          @ r9 = dx, from -half width to +half width
.px:    add     r0, r4, r9
        add     r1, r5, r7
        add     r2, r7, #RADIUS     @ shade = (dy + 12) / 5: 0 at the top, 4 at the bottom
        mov     r3, #0
.div5:  subs    r2, r2, #5
        addge   r3, r3, #1
        bge     .div5
        add     r2, r6, r3
        bl      plot
        add     r9, r9, #1
        cmp     r9, r8
        ble     .px
        add     r7, r7, #1
        cmp     r7, #RADIUS
        ble     .row
        pop     {r4-r9, pc}

@ plot: the pixel (r0, r1) of the page r10 in colour r2 (uses r0-r3)
plot:
        mov     r3, #240
        mla     r3, r1, r3, r10     @ r3 = page + y * 240 + x
        add     r3, r3, r0
        tst     r3, #1              @ odd address: the high byte of the halfword
        bic     r3, r3, #1
        ldrh    r1, [r3]
        andeq   r1, r1, #0xff00     @ even: replace the low byte
        orreq   r1, r1, r2
        andne   r1, r1, #0x00ff     @ odd: replace the high byte
        orrne   r1, r1, r2, lsl #8
        strh    r1, [r3]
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

@ ---------------------------------------------------------------------------------------------
.macro rgb red, green, blue
        .hword  (red) | ((green) << 5) | ((blue) << 10)
.endmacro

ball_colours:                       @ 5 shades and a spare entry for each ball
        rgb     31, 20, 20
        rgb     31, 10, 10
        rgb     26, 4, 4
        rgb     20, 2, 2
        rgb     14, 0, 0
        rgb     0, 0, 0
        rgb     20, 31, 20
        rgb     10, 31, 10
        rgb     4, 26, 4
        rgb     2, 20, 2
        rgb     0, 14, 0
        rgb     0, 0, 0
        rgb     31, 31, 20
        rgb     31, 28, 8
        rgb     26, 22, 2
        rgb     20, 16, 0
        rgb     14, 11, 0
        rgb     0, 0, 0

ball_start:                         @ x, y, speed x, speed y
        .word   40, 40, 2, 1
        .word   120, 100, -1, 2
        .word   200, 60, -2, -2

half_width:                         @ sqrt(12 * 12 - dy * dy) for dy = -12..12
        .byte   0, 5, 7, 8, 9, 10, 10, 11, 11, 12, 12, 12, 12, 12, 12, 12, 11, 11, 10, 10, 9, 8
        .byte   7, 5, 0
sine30:                             @ 30 * sin(2 * pi * n / 64)
        .byte   0, 3, 6, 9, 11, 14, 17, 19, 21, 23, 25, 26, 28, 29, 29, 30
        .byte   30, 30, 29, 29, 28, 26, 25, 23, 21, 19, 17, 14, 11, 9, 6, 3
        .byte   0, -3, -6, -9, -11, -14, -17, -19, -21, -23, -25, -26, -28, -29, -29, -30
        .byte   -30, -30, -29, -29, -28, -26, -25, -23, -21, -19, -17, -14, -11, -9, -6, -3
