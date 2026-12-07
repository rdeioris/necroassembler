; Thumb: a program written in Thumb code that calls a fast ARM routine to fill rectangles.
; Starts in ARM, switches to Thumb with BX, draws a gradient pixel by pixel in Thumb, and calls
; an ARM routine (STM, conditional execution) through a BX veneer to draw six squares and a box
; whose colour changes every frame, on a mode 3 bitmap.
;
;   necro -t gba -o thumb.gba examples/gba/thumb.s

@ ARM and Thumb on the ARM7TDMI:
@
@ * ARM instructions are 32 bits, Thumb instructions 16 bits. The cartridge ROM is on a 16-bit
@   bus, so from ROM a Thumb instruction is fetched in one access and an ARM one in two: most
@   GBA code is Thumb. ARM code does more per instruction (conditions, shifts for free, STM of
@   many registers) and is the choice for hot loops, ideally copied to IWRAM (32-bit bus).
@ * The CPU state is the CPSR T bit, changed only by BX (and exception returns): BX to an
@   address with bit 0 set goes to Thumb, with bit 0 clear to ARM. So a Thumb routine's
@   address is written label + 1.
@ * `.arm` and `.thumb` only tell the assembler how to encode the lines that follow; the CPU
@   must be switched with BX at the same place.
@ * On the ARMv4T, BL does not switch state, and neither does POP {pc} in Thumb. To call ARM
@   code from Thumb: BL to a Thumb veneer that does BX to the ARM routine; BL has put the
@   return address, with bit 0 set, in lr, so the ARM routine returns to Thumb with BX lr.
@ * Thumb instructions mostly reach only r0-r7, take two operands (add r0, #2) and small
@   immediates (mov r0, #0-255); `ldr r0, =value` loads the rest from a literal pool.

        .cartridge
        .cartridge_title "THUMB"

        .arm
start:
        @ mode 3's bitmap is BG2 drawn through the rotation/scaling unit: identity matrix
        @ (the real BIOS sets it so; set it here so as not to depend on that)
        ldr     r0, =IO + 0x20      @ BG2PA, BG2PB, BG2PC, BG2PD, BG2X, BG2Y
        mov     r1, #0x100
        mov     r2, #0
        strh    r1, [r0]
        strh    r2, [r0, #2]
        strh    r2, [r0, #4]
        strh    r1, [r0, #6]
        str     r2, [r0, #8]
        str     r2, [r0, #12]

        adr     r0, main + 1        @ bit 0 set: BX switches to Thumb
        bx      r0

@ ---------------------------------------------------------------------------------------------
        .thumb
main:
        bl      draw_gradient       @ BL from Thumb to Thumb: no state change

        @ six squares, 28x28 pixels, 36 pixels apart, drawn by the ARM routine
        mov     r6, #0              @ r6 = square number
.square:
        ldr     r0, =VRAM + (112 * 240 + 24) * 2    @ the first square's top left pixel
        mov     r1, #72             @ + 36 pixels (72 bytes) per square
        mul     r1, r6
        add     r0, r1
        lsl     r3, r6, #1          @ r3 = its colour
        ldr     r4, =square_colours
        ldrh    r3, [r4, r3]
        mov     r1, #28             @ width
        mov     r2, #28             @ height
        bl      call_fill_rect
        add     r6, #1
        cmp     r6, #6
        bne     .square

        ldr     r0, =REG_DISPCNT    @ mode 3, BG2 (the bitmap) on
        ldr     r1, =3 | (1 << 10)
        strh    r1, [r0]

        mov     r7, #0              @ r7 = frame counter
.frame: bl      wait_vblank
        add     r7, #1
        mov     r3, #63             @ red: a triangle wave 0-31-0 over 64 frames
        and     r3, r7
        cmp     r3, #32
        blo     .up
        mov     r4, #63
        sub     r3, r4, r3
.up:    mov     r4, #31             @ blue = 31 - red, green 8
        sub     r4, r4, r3
        lsl     r4, r4, #10
        orr     r3, r4
        mov     r4, #8
        lsl     r4, r4, #5
        orr     r3, r4
        ldr     r0, =VRAM + (24 * 240 + 60) * 2     @ a 120x72 box at (60, 24)
        mov     r1, #120
        mov     r2, #72
        bl      call_fill_rect
        b       .frame

@ call_fill_rect: the veneer. BL got here (lr = return address + 1); BX goes to ARM.
call_fill_rect:
        ldr     r4, =fill_rect      @ an ARM routine: bit 0 clear
        bx      r4

@ draw_gradient: fills the screen, a pixel at a time, with a colour per row
draw_gradient:
        push    {r4, lr}
        ldr     r0, =VRAM
        mov     r1, #0              @ r1 = row
.row:   lsr     r2, r1, #3          @ red = row / 8 (0-19)
        lsr     r3, r1, #4          @ green = row / 16 + 2
        add     r3, #2
        lsl     r3, r3, #5
        orr     r2, r3
        lsr     r3, r1, #3          @ blue = row / 8 + 8
        add     r3, #8
        lsl     r3, r3, #10
        orr     r2, r3
        mov     r4, #240            @ 240 pixels of 2 bytes
.px:    strh    r2, [r0]
        add     r0, #2
        sub     r4, #1
        bne     .px
        add     r1, #1
        cmp     r1, #160
        bne     .row
        pop     {r4, pc}            @ back to the Thumb caller (POP pc stays in Thumb)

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

        .ltorg                      @ the Thumb code's literal pool, within its reach
square_colours:
        .hword  (31) | (6 << 5) | (6 << 10)     @ red
        .hword  (31) | (20 << 5) | (2 << 10)    @ orange
        .hword  (30) | (30 << 5) | (4 << 10)    @ yellow
        .hword  (6) | (28 << 5) | (8 << 10)     @ green
        .hword  (6) | (16 << 5) | (31 << 10)    @ blue
        .hword  (22) | (8 << 5) | (30 << 10)    @ purple

@ ---------------------------------------------------------------------------------------------
        .arm
        .align  2                   @ ARM code must be word aligned
@ fill_rect: r0 = top left pixel's address (word aligned), r1 = width (even), r2 = height,
@ r3 = colour. ARM code: 8 pixels per STM, conditional instructions instead of branches.
@ Returns with BX lr, to Thumb or ARM, whichever called.
fill_rect:
        push    {r4-r7}
        orr     r3, r3, r3, lsl #16 @ two pixels in a word
        mov     r4, r3
        mov     r5, r3
        mov     r6, r3
.row:   mov     r7, r0              @ r7 = where to write, r12 = pixels left in the row
        mov     r12, r1
.eight: cmp     r12, #8             @ while at least 8 are left: 4 words at once
        stmhsia r7!, {r3-r6}
        subhs   r12, r12, #8
        bhs     .eight
.two:   subs    r12, r12, #2        @ then 2 at a time
        strpl   r3, [r7], #4
        bpl     .two
        add     r0, r0, #240 * 2    @ next row
        subs    r2, r2, #1
        bne     .row
        pop     {r4-r7}
        bx      lr
