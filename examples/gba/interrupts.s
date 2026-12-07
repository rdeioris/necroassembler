; Interrupts: vertical blank, V-counter and timer interrupts, each doing visible work.
; The VBlank handler counts frames and moves a colour split; the V-counter match interrupt
; changes the backdrop colour on that line; timer 1 interrupts twice a second to blink a light
; and count seconds. The main program does nothing but loop.
;
;   necro -t gba -o interrupts.gba examples/gba/interrupts.s

@ How an interrupt reaches your code:
@
@ 1. A source raises its bit in REG_IF: bit 0 VBlank, 1 HBlank, 2 V-counter match, 3-6 timers
@    0-3, ... Some sources must also be told to interrupt: REG_DISPSTAT bit 3 (VBlank) and bit 5
@    (V-counter, with the line in bits 8-15), and bit 6 of a timer's control register.
@ 2. The CPU takes the IRQ when that bit is also set in REG_IE, REG_IME bit 0 is 1 and the
@    CPSR I bit is 0 (the BIOS starts the cartridge with I = 0).
@ 3. The BIOS IRQ vector saves r0-r3, r12 and lr, and calls the ARM code whose address is in
@    the word at INTR_VECTOR ($03007FFC), in IRQ mode, on the small IRQ stack.
@ 4. That code acknowledges the interrupts it handled by writing 1s to their bits of REG_IF
@    (writing 0s changes nothing), then returns with bx lr; the BIOS restores the registers.
@
@ The handler may use r0-r3 and r12 freely; anything else, lr included if it calls a
@ subroutine, it saves on the stack.

        .cartridge
        .cartridge_title "INTERRUPTS"

MAP        = VRAM + 31 * 0x800      @ BG0 map
LED_TILE   = 64                     @ a tile of colour 3
FRAMES     = IWRAM                  @ variables: frames counted by the VBlank handler,
HALVES     = IWRAM + 4              @ timer 1 overflows (half seconds)
TOP_COLOUR    = (2) | (10 << 5) | (12 << 10)
BOTTOM_COLOUR = (12) | (3 << 5) | (14 << 10)
LED_ON     = (31) | (24 << 5) | (4 << 10)
LED_OFF    = (6) | (5 << 5) | (2 << 10)

        .arm
start:
        ldr     r0, =REG_DISPCNT    @ forced blank while loading
        mov     r1, #0x80
        strh    r1, [r0]

        ldr     r0, =PALRAM         @ colour 0 (backdrop); palette 0 colours 1 and 2 (text
        ldr     r1, =TOP_COLOUR     @ and shadow), 3 (the light)
        strh    r1, [r0]
        ldr     r1, =0x7fff
        strh    r1, [r0, #2]
        ldr     r1, =(1) | (1 << 5) | (4 << 10)
        strh    r1, [r0, #4]
        ldr     r1, =LED_OFF
        strh    r1, [r0, #6]

        ldr     r0, =font           @ the font in tiles 0-58
        ldr     r1, =VRAM
        mov     r2, #59 * 8
        bl      expand_font
        ldr     r0, =VRAM + LED_TILE * 32   @ the light's tile: every pixel colour 3
        ldr     r1, =0x33333333
        mov     r2, #8
.led:   str     r1, [r0], #4
        subs    r2, r2, #1
        bne     .led

        ldr     r0, =MAP            @ clear the map: spaces (transparent)
        mov     r1, #0
        mov     r2, #1024
.cls:   strh    r1, [r0], #2
        subs    r2, r2, #1
        bne     .cls
        ldr     r0, =text_title
        ldr     r1, =MAP + (2 * 32 + 10) * 2
        bl      print
        ldr     r0, =text_vblank
        ldr     r1, =MAP + (6 * 32 + 3) * 2
        bl      print
        ldr     r0, =text_vcount
        ldr     r1, =MAP + (9 * 32 + 3) * 2
        bl      print
        ldr     r0, =text_timer
        ldr     r1, =MAP + (12 * 32 + 3) * 2
        bl      print
        ldr     r0, =MAP + (12 * 32 + 25) * 2
        mov     r1, #LED_TILE
        strh    r1, [r0]

        mov     r0, #0              @ clear the counters
        ldr     r1, =FRAMES
        str     r0, [r1]
        str     r0, [r1, #HALVES - FRAMES]

        ldr     r0, =REG_BG0CNT     @ BG0: character block 0, screen block 31
        mov     r1, #31 << 8
        strh    r1, [r0]
        ldr     r0, =REG_DISPCNT    @ mode 0, BG0 on
        mov     r1, #1 << 8
        strh    r1, [r0]

        @ --- the interrupt set-up ---
        ldr     r0, =INTR_VECTOR    @ where the BIOS will call us
        ldr     r1, =irq_handler
        str     r1, [r0]

        ldr     r0, =REG_DISPSTAT   @ VBlank IRQ (bit 3), V-counter IRQ (bit 5) at line 80
        ldr     r1, =(1 << 3) | (1 << 5) | (80 << 8)
        strh    r1, [r0]

        ldr     r0, =REG_TM1CNT_L   @ timer 1: 16777216 / 1024 = 16384 ticks a second;
        ldr     r1, =0x10000 - 8192 @ 8192 ticks = half a second
        strh    r1, [r0]
        ldr     r1, =0x80 | 0x40 | 3    @ REG_TM1CNT_H: run, IRQ on overflow, prescaler 1024
        strh    r1, [r0, #2]

        ldr     r0, =REG_IE         @ enable VBlank (0), V-counter (2) and timer 1 (4)
        ldr     r1, =(1 << 0) | (1 << 2) | (1 << 4)
        strh    r1, [r0]
        ldr     r0, =REG_IME        @ and finally the master switch
        mov     r1, #1
        strh    r1, [r0]

main:   b       main                @ everything else happens in the interrupts

@ ---------------------------------------------------------------------------------------------
@ The IRQ handler: ARM code, called by the BIOS in IRQ mode.
irq_handler:
        push    {r4, lr}
        ldr     r0, =REG_IE         @ one 32-bit read: REG_IE in the low half, REG_IF in the
        ldr     r4, [r0]            @ high half
        and     r4, r4, r4, lsr #16 @ r4 = the interrupts both enabled and requested
        strh    r4, [r0, #2]        @ acknowledge them: write their 1s to REG_IF

        tst     r4, #1 << 2         @ V-counter match: the split line is being drawn, switch
        ldrne   r0, =PALRAM         @ the backdrop to the bottom colour. Handled first: it is
        ldrne   r1, =BOTTOM_COLOUR  @ the one that must be on time
        strneh  r1, [r0]

        tst     r4, #1 << 0         @ VBlank
        blne    vblank
        tst     r4, #1 << 4         @ timer 1
        blne    timer1
        pop     {r4, lr}
        bx      lr

@ VBlank: count the frame, restore the top colour for the next picture, move the split line
@ (16 to 143 and back), print the frame counter and the line
vblank:
        push    {lr}
        ldr     r0, =PALRAM
        ldr     r1, =TOP_COLOUR
        strh    r1, [r0]
        ldr     r1, =FRAMES
        ldr     r0, [r1]
        add     r0, r0, #1
        str     r0, [r1]

        and     r1, r0, #255        @ a triangle wave: 0-127, then 127-0
        cmp     r1, #128
        rsbhs   r1, r1, #255
        add     r1, r1, #16         @ the new line
        ldr     r2, =REG_DISPSTAT
        ldr     r3, =(1 << 3) | (1 << 5)
        orr     r3, r3, r1, lsl #8
        strh    r3, [r2]

        mov     r12, r1
        ldr     r1, =MAP + (6 * 32 + 18) * 2    @ the frame count, 4 hex digits
        mov     r2, #4
        bl      print_hex
        mov     r0, r12
        ldr     r1, =MAP + (9 * 32 + 17) * 2    @ the line, 2 hex digits
        mov     r2, #2
        bl      print_hex
        pop     {lr}
        bx      lr

@ timer 1, every half second: toggle the light; every second, print the seconds
timer1:
        push    {lr}
        ldr     r1, =HALVES
        ldr     r0, [r1]
        add     r0, r0, #1
        str     r0, [r1]
        tst     r0, #1
        ldrne   r1, =LED_ON
        ldreq   r1, =LED_OFF
        ldr     r2, =PALRAM + 6     @ colour 3
        strh    r1, [r2]
        mov     r0, r0, lsr #1      @ seconds
        ldr     r1, =MAP + (12 * 32 + 20) * 2
        mov     r2, #4
        bl      print_hex
        pop     {lr}
        bx      lr

@ print_hex: r0 = value, r1 = map address, r2 = digits; uses only r0-r3 (safe in the handler)
print_hex:
        add     r1, r1, r2, lsl #1  @ from the last digit backwards
.digit: and     r3, r0, #15
        cmp     r3, #10
        addlo   r3, r3, #'0' - 32   @ tile = character - 32
        addhs   r3, r3, #'A' - 10 - 32
        strh    r3, [r1, #-2]!
        mov     r0, r0, lsr #4
        subs    r2, r2, #1
        bne     .digit
        bx      lr

@ print: r0 = zero-terminated upper case string, r1 = map address (palette 0)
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
text_title:  .asciiz "INTERRUPTS"
text_vblank: .asciiz "VBLANK   FRAME"
text_vcount: .asciiz "VCOUNT   LINE"
text_timer:  .asciiz "TIMER 1  SECONDS"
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
