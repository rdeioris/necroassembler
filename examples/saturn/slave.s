# Slave: both SH-2s drawing a Mandelbrot zoom, the master the top half, the slave the bottom.
# The Saturn's second SH-2, the slave, is held in reset until the master asks the SMPC to let
# it go (command SSHON). It then starts like the master, from the reset vector of the BIOS: the
# real one parks it until a game gives it work, but necroassembler's stand-in BIOS starts it at
# the program's first instruction, like the master, so the program first reads the CPU's BCR1
# register, whose bit 15 tells the slave (1) from the master (0). The two CPUs then share the
# work through variables in work RAM: for each frame of the zoom the master writes the view and
# a job number, each draws its half of a 256-colour bitmap (NBG0) in its own colours, and the
# slave writes the job number back when it is done. Each CPU turns its own cache on, so what
# they share is read and written through the cache-through addresses ($20000000 up).
#
#   necro -t saturn -o slave.bin examples/saturn/slave.s

        .saturn_title "NECRO SLAVE SH-2 EXAMPLE"

CHARS   = VDP2_VRAM             ! bank A: the font's cells
MAP1    = VDP2_VRAM + 0x10000   ! bank A: NBG1's map (the text), page 8
BITMAP  = VDP2_VRAM + 0x40000   ! bank B: NBG0's 512x256 bitmap, a byte a pixel
BCR1    = 0xFFFFFFE0            ! the SH-2's bus control register 1: bit 15 = slave
CCR     = 0xFFFFFE92            ! cache control (a byte): bit 4 purge, bit 0 enable
SLAVE_STACK = 0x060FF000

! shared with the other CPU, outside the program (the stand-in BIOS copies the program again
! when it starts the slave), through the cache-through mirror
SHARED  = 0x260F0000
JOB     = 0                     ! the master's job number: a new one starts a frame
DONE    = 4                     ! the last job the slave has finished
X0      = 8                     ! the view: the top left corner and the step from a pixel to the
Y0      = 12                    ! next, in 16.16 fixed point
STEP    = 16

CENTRE_X = -48733               ! the zoom's centre, -0.7436 + 0.1318 i, in 16.16
CENTRE_Y = 8638
STEP0   = 655                   ! the first view: 0.01 a pixel, 3.2 across
MAX_ITER = 32

start:
        mov.l #BCR1,r1          ! which CPU is this?
        mov.l @r1,r0
        shlr8 r0
        tst #0x80,r0
        bf slave

        ! ---------------------------------------------------------------- the master
        bsr cache_on
        nop
        bsr init_vdp2           ! display off, registers, VRAM and colour RAM cleared
        nop
        mov.l #warm,r1          ! colours 1-32 for the master, 65-96 for the slave
        mov.l #VDP2_CRAM + 1*2,r2
        bsr copy_colors
        nop
        mov.l #VDP2_CRAM + 65*2,r2
        bsr copy_colors
        nop
        mov.l #VDP2_CRAM + 240*2,r1     ! palette 15, for the text (colours 240-255)
        mov.l #0x7FFF,r0
        mov.w r0,@(2,r1)
        mov.w #0x0842,r0
        mov.w r0,@(4,r1)
        bsr make_font
        nop
        mov.l #texts,r8
1:      mov.b @r8+,r6           ! row (0 ends the list), text
        tst r6,r6
        bt 2f
        mov #15,r7
        mov.l #MAP1,r3
        bsr print_centred
        mov r8,r4
        bra 1b
        mov r4,r8
2:
        mov.l #TVMD,r1          ! display on: 320x224
        mov.w #0x8000,r0
        mov.w r0,@r1

        mov.l #SHARED,r14       ! no job yet, and the first view
        mov #0,r0
        mov.l r0,@(JOB,r14)
        mov.l r0,@(DONE,r14)
        mov.w #STEP0,r0
        mov.l r0,@(STEP,r14)
        bsr smpc_command        ! the slave on
        mov #0x02,r4            ! (SSHON)

next_job:
        mov.l #SHARED,r14
        mov.l @(STEP,r14),r13   ! the view around the centre: X0 = centre - 160 step,
        mov.w #160,r0           ! Y0 = centre - 112 step
        mul.l r13,r0
        sts macl,r0
        mov.l #CENTRE_X,r1
        sub r0,r1
        mov.l r1,@(X0,r14)
        mov #112,r0
        mul.l r13,r0
        sts macl,r0
        mov.l #CENTRE_Y,r1
        sub r0,r1
        mov.l r1,@(Y0,r14)
        mov.l @(JOB,r14),r0     ! the view first, then the new job number
        add #1,r0
        mov.l r0,@(JOB,r14)

        mov #0,r4               ! rows 0-111, colours from 0
        mov #112,r5
        bsr render
        mov #0,r6

        mov.l #SHARED,r14       ! wait for the slave's half
        mov.l @(JOB,r14),r1
3:      mov.l @(DONE,r14),r0
        cmp/eq r0,r1
        bf 3b

        mov.l @(STEP,r14),r0    ! zoom in: 7/8 of the step, from the start again below 80
        mov r0,r1
        shll2 r0
        shll r0
        sub r1,r0
        shlr2 r0
        shlr r0
        mov #80,r1
        cmp/hs r1,r0
        bt 4f
        mov.w #STEP0,r0
4:      mov.l r0,@(STEP,r14)
        bra next_job
        nop

        ! ---------------------------------------------------------------- the slave
slave:  mov.l #SLAVE_STACK,r15  ! its own stack (the BIOS gave it the master's)
        bsr cache_on
        nop
        mov #0,r8               ! the last job done
5:      mov.l #SHARED,r14       ! wait for a new job
        mov.l @(JOB,r14),r0
        cmp/eq r0,r8
        bt 5b
        mov r0,r8
        mov.l r8,@-r15          ! (render uses r8)
        mov #112,r4             ! rows 112-223, colours from 64
        mov #112,r5
        bsr render
        mov #64,r6
        mov.l @r15+,r8
        mov.l #SHARED,r14       ! done
        bra 5b
        mov.l r8,@(DONE,r14)

        .pool

! this CPU's cache: purged, then on
cache_on:
        mov.l #CCR,r1
        mov #0x10,r0
        mov.b r0,@r1
        mov #0x01,r0
        rts
        mov.b r0,@r1

! 32 colours from r1 to colour RAM at r2
copy_colors:
        mov #32,r3
1:      mov.w @r1+,r0
        mov.w r0,@r2
        dt r3
        bf/s 1b
        add #2,r2
        rts
        nop

! r4 = SMPC command: wait for SF = 0, set SF, write COMREG, wait for SF = 0
smpc_command:
        mov.l #SMPC_SF,r1
1:      mov.b @r1,r0
        tst #1,r0
        bf 1b
        mov #1,r0
        mov.b r0,@r1
        mov.l #SMPC_COMREG,r2
        mov r4,r0
        mov.b r0,@r2
2:      mov.b @r1,r0
        tst #1,r0
        bf 2b
        rts
        nop

        .pool

! Draws r5 rows of the view from row r4, with the colours from r6 + 1. For each pixel,
! c = X0 + x step + (Y0 + y step) i, and z = z^2 + c from z = 0 until |z| > 2: the number of
! steps is the colour (0 if it stays inside after 32). z and c are in 4.12 fixed point, so that
! MULS.W multiplies two 16-bit numbers into 8.24. Registers: r1 cr, r2 ci, r3 zr, r4 zi,
! r5 steps left, r10 cr in 16.16, r11 the pixel, r12 the column, r13 the step, r14 the view;
! on the stack the colour base, the row and the rows left.
render: mov.l r6,@-r15          ! @(8,r15): colour base
        mov.l r4,@-r15          ! @(4,r15): row
        mov.l r5,@-r15          ! @(0,r15): rows left
        mov.l #SHARED,r14
        mov.l @(STEP,r14),r13
1:      mov.l @(4,r15),r0       ! a row: ci = Y0 + y step
        mul.l r13,r0
        sts macl,r2
        mov.l @(Y0,r14),r1
        add r1,r2
        shar r2                 ! 16.16 to 4.12
        shar r2
        shar r2
        shar r2
        mov.l @(4,r15),r11      ! the pixel: BITMAP + y x 512
        shll8 r11
        shll r11
        mov.l #BITMAP,r0
        add r0,r11
        mov.l @(X0,r14),r10
        mov.w #320,r12
2:      mov r10,r1              ! a pixel: cr in 4.12
        shar r1
        shar r1
        shar r1
        shar r1
        mov #0,r3
        mov #0,r4
        mov #MAX_ITER,r5
        mov.l #4 << 24,r6       ! 4.0 in 8.24
3:      muls.w r3,r3            ! zr^2
        sts macl,r7
        muls.w r4,r4            ! zi^2
        sts macl,r8
        mov r7,r0
        add r8,r0
        cmp/hs r6,r0            ! |z|^2 >= 4: out
        bt 4f
        muls.w r3,r4            ! zr zi
        sts macl,r9
        sub r8,r7               ! zr = (zr^2 - zi^2) / 4096 + cr: shifting left 4 then
        shll2 r7                ! keeping the top 16 bits divides by 4096
        shll2 r7
        swap.w r7,r7
        exts.w r7,r3
        add r1,r3
        shll2 r9                ! zi = 2 zr zi / 4096 + ci
        shll2 r9
        shll r9
        swap.w r9,r9
        exts.w r9,r4
        dt r5
        bf/s 3b
        add r2,r4
        bra 5f                  ! inside: colour 0
        mov #0,r0
4:      mov #MAX_ITER,r0        ! out after 32 - r5 steps
        sub r5,r0
        mov.l @(8,r15),r7
        add r7,r0
5:      mov.b r0,@r11
        add #1,r11
        dt r12
        bf/s 2b
        add r13,r10
        mov.l @(4,r15),r0       ! the next row
        add #1,r0
        mov.l r0,@(4,r15)
        mov.l @r15,r0
        dt r0
        bf/s 1b
        mov.l r0,@r15
        rts
        add #12,r15

        .pool

! Sets every VDP2 register to 0 (display off), clears the VRAM and the colour RAM, then
! writes the (register, value) pairs of vdp2_setup.
init_vdp2:
        mov.l #TVMD,r1
        mov.w #0x120/2,r2
        mov #0,r0
1:      mov.w r0,@r1            ! VDP2 registers take word or longword writes only
        dt r2
        bf/s 1b
        add #2,r1
        mov.l #VDP2_VRAM,r1     ! 512 KiB of VRAM
        mov.l #0x80000/4,r2
2:      mov.l r0,@r1
        dt r2
        bf/s 2b
        add #4,r1
        mov.l #VDP2_CRAM,r1     ! 4 KiB of colour RAM
        mov.w #0x1000/4,r2
3:      mov.l r0,@r1
        dt r2
        bf/s 3b
        add #4,r1
        mov.l #vdp2_setup,r1
4:      mov.l @r1+,r2           ! a register, 0 at the end
        tst r2,r2
        bt 5f
        mov.l @r1+,r0
        bra 4b
        mov.w r0,@r2
5:      rts
        nop

! The 1-bit font (a byte per row, bit 7 on the left) becomes 16-colour cells (4 bits per pixel,
! the left pixel in the high nibble): a set pixel is colour 1, and a pixel below and to the right
! of a set one is colour 2, a drop shadow.
make_font:
        mov.l #font,r1
        mov.l #CHARS + 32*32,r2 ! character number n is at n * 32 bytes
        mov #59,r3              ! characters 32-90
1:      mov #8,r4               ! 8 rows
        mov #0,r5               ! the row above (none for the first)
2:      mov.b @r1+,r6
        extu.b r6,r6
        mov r5,r7               ! the shadow: the row above moved a pixel right
        shlr r7
        mov r6,r5
        mov #0,r10              ! the row's 8 pixels, 4 bits each
        mov.w #0x80,r9          ! the pixel's bit
3:      shll2 r10
        shll2 r10
        tst r9,r6
        bt 4f
        bra 5f
        add #1,r10              ! colour 1
4:      tst r9,r7
        bt 5f
        add #2,r10              ! colour 2
5:      shlr r9
        tst r9,r9
        bf 3b
        mov.l r10,@r2
        dt r4
        bf/s 2b
        add #4,r2
        dt r3
        bf 1b
        rts
        nop

! r4 = text (0 at the end), r3 = map, r6 = row, r7 = palette: writes the text centred on a
! 40-column row of the map (64 cells a row, 2 bytes a cell); returns the address past its 0 in r4
print_centred:
        mov r4,r1               ! its length
1:      mov.b @r1+,r0
        tst r0,r0
        bf 1b
        sub r4,r1
        add #-1,r1
        mov #40,r5              ! column: (40 - length) / 2
        sub r1,r5
        shlr r5
        mov r6,r1               ! map + (row * 64 + column) * 2
        shll8 r1
        shlr r1
        add r5,r1
        add r5,r1
        add r3,r1
        shll8 r7                ! the palette goes in bits 15-12
        shll2 r7
        shll2 r7
2:      mov.b @r4+,r0
        tst r0,r0
        bt 3f
        or r7,r0                ! the cell number is the character's code
        mov.w r0,@r1
        bra 2b
        add #2,r1
3:      rts
        nop

        .pool

! ------------------------------------------------------------------------------- data

        .align 2
! (register, value) pairs for VDP2, 0 at the end; every other register stays 0
vdp2_setup:
        .long CYCA0L, 0x15FF    ! bank A, slots T0-T1: NBG1's pattern names and characters
        .long CYCA0U, 0xFFFF
        .long CYCB0L, 0x44FF    ! bank B: NBG0's bitmap, two slots for 256 colours
        .long CYCB0U, 0xFFFF
        .long BGON, 0x0003      ! NBG0 and NBG1 on
        .long CHCTLA, 0x0012    ! NBG0: a 512x256 bitmap of 256 colours; NBG1: 16-colour cells
        .long PNCN1, 0x8000     ! one-word pattern names
        .long MPOFN, 0x0002     ! NBG0's bitmap at 2 x $20000 = $40000
        .long MPABN1, 0x0808    ! NBG1's four planes: page 8 ($10000)
        .long MPCDN1, 0x0808
        .long ZMXIN0, 1         ! no zoom
        .long ZMYIN0, 1
        .long ZMXIN1, 1
        .long ZMYIN1, 1
        .long PRINA, 0x0706     ! the text (NBG1, 7) over the picture (NBG0, 6)
        .long BKTAU, 0x0003     ! the back screen: one colour, the word at VRAM $7FFFE (0)
        .long BKTAL, 0xFFFF
        .long 0

! row, text (palette 15)
texts:  .byte 1
        .asciz "MASTER SH-2: THE TOP HALF"
        .byte 26
        .asciz "SLAVE SH-2: THE BOTTOM HALF"
        .byte 0

        .align 2
! the master's colours, 1-32 (0 is the set itself: transparent, the back screen shows)
warm:
        .word 0x0804, 0x0807, 0x0429, 0x042C, 0x042E, 0x0431, 0x0053, 0x0056, 0x0058, 0x0099, 0x00DA, 0x011B, 0x015C, 0x017D, 0x01BE, 0x01FF
        .word 0x063F, 0x0A7F, 0x0EBF, 0x12FF, 0x173F, 0x1B7F, 0x1FBF, 0x23FF, 0x2BFF, 0x37FF, 0x43FF, 0x4FFF, 0x5BFF, 0x67FF, 0x73FF, 0x7FFF
! the slave's, 65-96
cool:
        .word 0x1840, 0x2060, 0x2C80, 0x3480, 0x3CA0, 0x48C0, 0x50E0, 0x58E0, 0x6120, 0x6560, 0x69A1, 0x6DE1, 0x7221, 0x7661, 0x7AA2, 0x7EE2
        .word 0x7F03, 0x7F25, 0x7F47, 0x7F68, 0x7F8A, 0x7FAC, 0x7FCE, 0x7FF0, 0x7FF1, 0x7FF3, 0x7FF5, 0x7FF7, 0x7FF9, 0x7FFB, 0x7FFD, 0x7FFF

! a 5x7 font in 8x8 cells, ASCII 32 to 90, two characters per line
font:
        .byte 0, 0, 0, 0, 0, 0, 0, 0, 16, 16, 16, 16, 16, 0, 16, 0      ! space !
        .byte 40, 40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0          ! quote #
        .byte 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0            ! $ %
        .byte 0, 0, 0, 0, 0, 0, 0, 0, 16, 16, 32, 0, 0, 0, 0, 0         ! & apostrophe
        .byte 8, 16, 32, 32, 32, 16, 8, 0, 32, 16, 8, 8, 8, 16, 32, 0   ! ( )
        .byte 0, 0, 0, 0, 0, 0, 0, 0, 0, 16, 16, 124, 16, 16, 0, 0      ! * +
        .byte 0, 0, 0, 0, 48, 16, 32, 0, 0, 0, 0, 124, 0, 0, 0, 0       ! , -
        .byte 0, 0, 0, 0, 0, 48, 48, 0, 0, 4, 8, 16, 32, 64, 0, 0       ! . /
        .byte 56, 68, 76, 84, 100, 68, 56, 0, 16, 48, 16, 16, 16, 16, 56, 0 ! 0 1
        .byte 56, 68, 4, 8, 16, 32, 124, 0, 124, 8, 16, 8, 4, 68, 56, 0 ! 2 3
        .byte 8, 24, 40, 72, 124, 8, 8, 0, 124, 64, 120, 4, 4, 68, 56, 0 ! 4 5
        .byte 24, 32, 64, 120, 68, 68, 56, 0, 124, 4, 8, 16, 32, 32, 32, 0 ! 6 7
        .byte 56, 68, 68, 56, 68, 68, 56, 0, 56, 68, 68, 60, 4, 8, 48, 0 ! 8 9
        .byte 0, 48, 48, 0, 48, 48, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0        ! : semicolon
        .byte 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 124, 0, 124, 0, 0, 0        ! < =
        .byte 0, 0, 0, 0, 0, 0, 0, 0, 56, 68, 4, 8, 16, 0, 16, 0        ! > ?
        .byte 0, 0, 0, 0, 0, 0, 0, 0, 56, 68, 68, 124, 68, 68, 68, 0    ! @ A
        .byte 120, 68, 68, 120, 68, 68, 120, 0, 56, 68, 64, 64, 64, 68, 56, 0 ! B C
        .byte 120, 68, 68, 68, 68, 68, 120, 0, 124, 64, 64, 120, 64, 64, 124, 0 ! D E
        .byte 124, 64, 64, 120, 64, 64, 64, 0, 56, 68, 64, 92, 68, 68, 60, 0 ! F G
        .byte 68, 68, 68, 124, 68, 68, 68, 0, 56, 16, 16, 16, 16, 16, 56, 0 ! H I
        .byte 28, 8, 8, 8, 8, 72, 48, 0, 68, 72, 80, 96, 80, 72, 68, 0  ! J K
        .byte 64, 64, 64, 64, 64, 64, 124, 0, 68, 108, 84, 84, 68, 68, 68, 0 ! L M
        .byte 68, 68, 100, 84, 76, 68, 68, 0, 56, 68, 68, 68, 68, 68, 56, 0 ! N O
        .byte 120, 68, 68, 120, 64, 64, 64, 0, 56, 68, 68, 68, 84, 72, 52, 0 ! P Q
        .byte 120, 68, 68, 120, 80, 72, 68, 0, 60, 64, 64, 56, 4, 4, 120, 0 ! R S
        .byte 124, 16, 16, 16, 16, 16, 16, 0, 68, 68, 68, 68, 68, 68, 56, 0 ! T U
        .byte 68, 68, 68, 68, 68, 40, 16, 0, 68, 68, 68, 84, 84, 84, 40, 0 ! V W
        .byte 68, 68, 40, 16, 40, 68, 68, 0, 68, 68, 40, 16, 16, 16, 16, 0 ! X Y
        .byte 124, 4, 8, 16, 32, 64, 124, 0                             ! Z
