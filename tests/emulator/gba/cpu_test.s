; PLATFORM gba
; DRIVER gba
; BIOS arm gba_bios.s gba/gba.bin
; FRAMES 30
; EXPECT $03000000 37
; EXPECT $03000004 34 FF 34 FF 00 78 56 34 12
; EXPECT $0300000E 34 92 21 03 A5 5A
; EXPECT $0300001F 42
; EXPECT $03000020 4A
; EXPECT $03000024 EF BE AD DE DE
;
@ ARM and Thumb code on the Game Boy Advance, started by tests/emulator/support/gba_bios.s.
@ Results go to IWRAM at 0x03000000.

        .cartridge
        .cartridge_title "NECRO TEST"
        .cartridge_game_code "TEST"

        .arm
start:
        ldr     r10, =IWRAM             @ r10 = results

        mov     r0, #10                 @ conditions and flags: 10 + 9 + ... + 1
        mov     r1, #0
.loop:  add     r1, r1, r0
        subs    r0, r0, #1
        bne     .loop
        strb    r1, [r10]               @ 37

        mov     r2, #0xff000000         @ rotated immediates and the barrel shifter
        orr     r2, r2, #0x00340000
        add     r2, r2, r2, lsr #16
        str     r2, [r10, #4]           @ 34 FF 34 FF

        ldr     r0, =0x12345678         @ long multiply, literal pool
        ldr     r1, =0x100
        umull   r3, r4, r0, r1
        str     r3, [r10, #8]           @ 00 78 56 34
        strb    r4, [r10, #12]          @ 12

        adr     r5, table               @ signed halfword load, post-indexed
        ldrsh   r6, [r5], #2            @ 0xffff8000
        ldrh    r7, [r5]                @ 0x1234
        add     r6, r6, r7
        strh    r6, [r10, #14]          @ 34 92

        mov     r0, #1                  @ block transfers on the stack
        mov     r1, #2
        mov     r2, #3
        stmfd   sp!, {r0-r2}
        ldmfd   sp!, {r3-r5}
        add     r3, r3, r4, lsl #4
        add     r3, r3, r5, lsl #8
        strh    r3, [r10, #16]          @ 21 03

        add     r2, r10, #18            @ swap
        mov     r1, #0x5a
        strb    r1, [r2]
        mov     r1, #0xa5
        swpb    r0, r1, [r2]
        strb    r0, [r10, #19]          @ A5 5A

        adr     r0, thumb_code + 1      @ call Thumb code
        mov     lr, pc
        bx      r0

        mov     r0, #0x42               @ done
        strb    r0, [r10, #31]
        ldr     r0, =PALRAM             @ green backdrop
        ldr     r1, =0x03e0
        strh    r1, [r0]
halt:   b       halt

table:  .hword  0x8000, 0x1234

        .thumb
thumb_code:
        push    {r4, lr}
        mov     r4, #0
        mov     r0, #5
        bl      square
        add     r4, r0
        mov     r0, #7
        bl      square
        add     r4, r0                  @ 25 + 49
        ldr     r1, =IWRAM + 0x20       @ Thumb literal pool
        strb    r4, [r1]                @ 4A
        ldr     r2, =0xdeadbeef
        str     r2, [r1, #4]            @ EF BE AD DE
        mov     r8, r2                  @ high registers
        mov     r3, r8
        lsr     r3, r3, #24
        strb    r3, [r1, #8]            @ DE
        pop     {r4}
        pop     {r3}
        bx      r3                      @ back to ARM

square: mov     r1, r0
        mul     r0, r1
        bx      lr
