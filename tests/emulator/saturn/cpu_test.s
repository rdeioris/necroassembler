# PLATFORM saturn
# DRIVER saturn
# FRAMES 30
# BIOS sh2 saturn_bios.s saturn/mpr-17933.bin
# EXPECT $06080000 2A 01 37 03 00 6A E9 BC
# EXPECT $06080008 FF FF FF FF FF FF FF EB
# EXPECT $06080010 56 78 12 34 00 48 D1 58
# EXPECT $06080018 00 51 5A 91 CA FE BA BE
# EXPECT $06080020 FF FF FF FE FF FF FF 99
#
# The master SH-2, started by our own stand-in BIOS (tests/emulator/support/saturn_bios.s):
# arithmetic and the T bit, multiplies, shifts, a loop, delay slots, a subroutine, GBR and
# PC-relative addressing, and the literal pool.

        .saturn_title "NECRO CPU TEST"

start:  mov.l #0x06080000,r14   ! the results

        ! arithmetic and the T bit
        mov #100,r0
        add #-58,r0
        mov.b r0,@r14           ! 2A
        mov #-1,r1
        mov #1,r2
        clrt
        addc r2,r1              ! 0, with a carry
        movt r3
        mov r3,r0
        mov.b r0,@(1,r14)       ! 01

        ! multiplies
        mov.l #1234,r1
        mov.l #5678,r2
        mul.l r1,r2
        sts macl,r0
        mov.l r0,@(4,r14)       ! 006AE9BC
        mov #-3,r1
        mov #7,r2
        dmuls.l r1,r2           ! -21 in 64 bits
        sts mach,r0
        mov.l r0,@(8,r14)
        sts macl,r0
        mov.l r0,@(12,r14)

        ! shifts
        mov.l #0x12345678,r1
        swap.w r1,r2
        mov.l r2,@(16,r14)      ! 56781234
        mov r1,r3
        shlr8 r3
        shll2 r3
        mov.l r3,@(20,r14)      ! 0048D158

        ! 10 + 9 + ... + 1
        mov #10,r1
        mov #0,r0
loop:   add r1,r0
        dt r1
        bf loop
        mov.b r0,@(2,r14)       ! 37

        ! the delay slot runs before the branch is taken
        mov #1,r0
        bra 1f
        add #2,r0
        add #100,r0             ! skipped
1:      mov.b r0,@(3,r14)       ! 03

        ! a subroutine, with its argument set in the delay slot
        bsr square
        mov #9,r4
        mov.w r0,@(24,r14)      ! 0051

        ! GBR addressing
        ldc r14,gbr
        mov #0x5A,r0
        mov.b r0,@(26,gbr)      ! 5A
        mov #0x11,r1
        mov #27,r0
        mov.b r1,@(r0,r14)
        or.b #0x80,@(r0,gbr)    ! 91

        ! PC-relative: mova and the literal pool
        mova table,r0
        mov.l @(4,r0),r1
        mov.l r1,@(28,r14)      ! CAFEBABE
        mov.w #-2,r1
        mov.l r1,@(32,r14)      ! FFFFFFFE

        mov #0x99,r0
        mov.l r0,@(36,r14)      ! FFFFFF99
forever:
        bra forever
        nop

square: mul.l r4,r4
        rts
        sts macl,r0

        .align 2
table:  .long 0x01020304, 0xCAFEBABE
        .pool
