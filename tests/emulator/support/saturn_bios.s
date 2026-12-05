# A stand-in for the Sega Saturn BIOS (512 KB at address 0 of the master SH-2), written for
# necroassembler (necro -t sh2). It starts programs built for the saturn target, which come
# as a cartridge image with an IP.BIN-style header:
#
#  1. the cartridge at $02000000 must start with "SEGA SEGASATURN ";
#  2. the longwords at $E8, $F0 and $F4 of the header give the master stack, the load
#     address and the size of the program, which follows the 256-byte header;
#  3. the program is copied to the load address and started there, with every interrupt
#     masked (in the SH-2 and in the SCU) and the vector base still at 0.
#
# The slave SH-2 and the sound CPU stay off until the program turns them on (SMPC SSHON and
# SNDON), as with the real BIOS.

        .org 0
        .long reset             ! power-on reset: PC and SP
        .long 0x06004000
        .long reset             ! manual reset
        .long 0x06004000
        .rept 252
        .long hang              ! exceptions and interrupts
        .endr

reset:  mov.l #0x000000F0,r0    ! SR: interrupt mask 15
        ldc r0,sr
        mov.l #0x25FE00A0,r1    ! SCU: mask every interrupt
        mov.l #0x0000BFFF,r0
        mov.l r0,@r1
        mov.l #0x02000000,r8    ! the cartridge
        mov.l @r8,r0
        mov.l #0x53454741,r1    ! "SEGA"
        cmp/eq r1,r0
        bf hang
        mov.l @(4,r8),r0
        mov.l #0x20534547,r1    ! " SEG"
        cmp/eq r1,r0
        bf hang
        mov.l #0x020000E8,r1
        mov.l @r1,r15           ! master stack
        mov.l #0x020000F0,r1
        mov.l @r1+,r4           ! load address
        mov.l @r1,r5            ! size in bytes
        mov.l #0x02000100,r6    ! the program
        mov r4,r7
        add #3,r5
        shlr2 r5
        tst r5,r5
        bt start
copy:   mov.l @r6+,r0
        mov.l r0,@r7
        dt r5
        bf/s copy
        add #4,r7
start:  jmp @r4
        nop

hang:   bra hang
        nop

        .pool

        .goto 0x7FFFC
        .long 0
