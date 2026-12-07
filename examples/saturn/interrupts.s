# Interrupts: the SCU's V-blank-in and timer 0 interrupts, counted, and the line timer 0 hits.
# The SH-2 finds its handlers through VBR, the vector base register, here pointed at our own
# table. The SCU raises V-blank-in (vector $40, level 15) at the end of every frame, and timer 0
# (vector $43, level 12) on the line where its count of H-blanks reaches T0C: IMS unmasks them in
# the SCU, SR bits 7-4 in the CPU. The V-blank handler counts frames, cycles the title's colour
# and moves the timer's line up and down; the timer handler counts too, and reads the line the
# display has reached (VCNT). Marks on NBG1 are scrolled to that line. The main loop only prints
# the numbers, in hexadecimal.
#
#   necro -t saturn -o interrupts.bin examples/saturn/interrupts.s

        .saturn_title "NECRO INTERRUPTS EXAMPLE"

CHARS   = VDP2_VRAM             ! bank A: 16-colour cells
MAP0    = VDP2_VRAM + 0x40000   ! bank B: NBG0's map (the text), page 32
MAP1    = VDP2_VRAM + 0x42000   ! NBG1's (the marks), page 33
ICR     = 0xFFFFFEE0            ! the SH-2's interrupt control register (a word)

start:
        bsr init_vdp2           ! display off, registers, VRAM and colour RAM cleared
        nop
        mov.l #colors,r1        ! palettes 0 (white text), 1 (the title, cycled), 2 (the marks)
        mov.l #VDP2_CRAM,r2
        mov #48,r3
1:      mov.w @r1+,r0
        mov.w r0,@r2
        dt r3
        bf/s 1b
        add #2,r2
        bsr make_font
        nop
        mov.l #bar_cell,r1      ! cell 1: a line along the top of the cell
        mov.l #CHARS + 32,r2
        mov #8,r3
2:      mov.l @r1+,r0
        mov.l r0,@r2
        dt r3
        bf/s 2b
        add #4,r2
        mov.l #MAP1,r1          ! row 0 of NBG1: the marks, columns 0-3 and 36-39,
        mov.l #MAP1 + 36*2,r2   ! palette 2
        mov #4,r3
        mov.w #0x2001,r0
3:      mov.w r0,@r1
        mov.w r0,@r2
        add #2,r1
        dt r3
        bf/s 3b
        add #2,r2
        mov.l #texts,r8         ! the text, on NBG0
4:      mov.b @r8+,r6           ! row (0 ends the list), palette, text
        tst r6,r6
        bt 6f
        mov.b @r8+,r7
        mov.l #MAP0,r3
        bsr print_centred
        mov r8,r4
        bra 4b
        mov r4,r8
6:      mov.l #VDP2_VRAM + 0x7FFFE,r1   ! the back screen's colour: dark blue
        mov.w #0x3082,r0
        mov.w r0,@r1
        mov.l #TVMD,r1          ! display on: 320x224
        mov.w #0x8000,r0
        mov.w r0,@r1

        ! the interrupts: our vector table, timer 0 on, the two sources unmasked, SR lowered
        mov.l #vectors,r0       ! VBR: the CPU reads vector n at VBR + 4n
        ldc r0,vbr
        mov.l #ICR,r1           ! ICR bit 0 (VECMD): take the vector number from the SCU. At 0,
        mov #1,r0               ! as after a reset, the SH-2 makes one up from the level instead
        mov.w r0,@r1            ! ($40 + level / 2: $47 for V-blank-in)
        mov.l #T1MD,r1          ! bit 0: the SCU timers on (the first T0C is 0)
        mov #1,r0
        mov.l r0,@r1
        mov.l #IMS,r1           ! SCU mask: 0 lets a source through; V-blank-in is bit 0,
        mov.l #0xBFFF & ~(1 | 8),r0     ! timer 0 bit 3
        mov.l r0,@r1
        mov #0,r0               ! SR: interrupt mask 0, every level accepted
        ldc r0,sr

main:   mov.l #vblanks,r10      ! the numbers, printed over and over
        mov.l #MAP0 + (7*64 + 16)*2,r9
        mov #8,r2
        bsr print_hex
        mov.l @r10,r0
        mov.l #timers,r10
        mov.l #MAP0 + (11*64 + 16)*2,r9
        mov #8,r2
        bsr print_hex
        mov.l @r10,r0
        mov.l #asked,r10
        mov.l #MAP0 + (17*64 + 12)*2,r9
        mov #3,r2
        bsr print_hex
        mov.l @r10,r0
        mov.l #reached,r10
        mov.l #MAP0 + (17*64 + 20)*2,r9
        mov #3,r2
        bsr print_hex
        mov.l @r10,r0
        bra main
        nop

        .pool

! r0: its last r2 hexadecimal digits, on NBG0 at r9
print_hex:
        mov #8,r1               ! skip the first 8 - r2
        sub r2,r1
        tst r1,r1
        bt 1f
0:      shll2 r0
        dt r1
        bf/s 0b
        shll2 r0
1:      mov r0,r1               ! the top 4 bits
        shlr8 r1
        shlr8 r1
        shlr8 r1
        shlr2 r1
        shlr2 r1
        mov #10,r3
        cmp/ge r3,r1
        bf 2f
        add #7,r1               ! 'A' - '0' - 10
2:      add #'0',r1
        mov.w r1,@r9
        add #2,r9
        shll2 r0                ! the next 4 bits
        dt r2
        bf/s 1b
        shll2 r0
        rts
        nop

! A handler is entered with SR and the return address pushed on the stack and SR's mask raised
! to the interrupt's level; it saves the registers it uses and ends with RTE, which pops both.
! The SCU drops the request when the CPU acknowledges it.

! V-blank-in, every frame: count it, cycle the title's colour, move the marks to the line timer 0
! reached in this frame, and give timer 0 its next line: 112 + 2 sine(2 frame), 50 to 174
vblank_in:
        mov.l r0,@-r15
        mov.l r1,@-r15
        mov.l r2,@-r15
        mov.l #vblanks,r1
        mov.l @r1,r2
        add #1,r2
        mov.l r2,@r1
        mov r2,r0               ! the title: a colour from the rainbow, a new one every 4 frames
        shlr2 r0
        and #15,r0
        add r0,r0
        mov.l #rainbow,r1
        mov.w @(r0,r1),r0
        mov.l #VDP2_CRAM + 32 + 2,r1
        mov.w r0,@r1
        mov.l #reached,r1       ! the marks: NBG1 scrolled by -line puts its row 0 there
        mov.l @r1,r0
        neg r0,r0
        mov.l #SCYIN1,r1
        mov.w r0,@r1
        mov r2,r0               ! timer 0's next line
        add r0,r0
        extu.b r0,r0
        mov.l #sine,r1
        mov.b @(r0,r1),r0
        add r0,r0
        add #112,r0
        mov.l #T0C,r1
        mov.l r0,@r1
        mov.l #asked,r1
        mov.l r0,@r1
        mov.l @r15+,r2
        mov.l @r15+,r1
        mov.l @r15+,r0
        rte                     ! pops the return address and SR
        nop

! timer 0, on line T0C: count it, and note the line: reading EXTEN latches the VDP2's H and V
! counters into HCNT and VCNT
timer0:
        mov.l r0,@-r15
        mov.l r1,@-r15
        mov.l #timers,r1
        mov.l @r1,r0
        add #1,r0
        mov.l r0,@r1
        mov.l #EXTEN,r1
        mov.w @r1,r0
        mov.l #VCNT,r1
        mov.w @r1,r0
        mov.w #0x3FF,r1         ! 10 bits
        and r1,r0
        mov.l #reached,r1
        mov.l r0,@r1
        mov.l @r15+,r1
        mov.l @r15+,r0
        rte
        nop

! anything else: return at once
ignore: rte
        nop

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
vblanks: .long 0                ! V-blank-in interrupts
timers:  .long 0                ! timer 0 interrupts
asked:   .long 0                ! timer 0's line (T0C is write-only)
reached: .long 0                ! VCNT in the timer 0 handler

! The vector table: the CPU's exceptions up to $3F (unused here), then the SCU's interrupts.
vectors:
        .rept 0x40
        .long ignore
        .endr
        .long vblank_in         ! $40 V-blank-in
        .long ignore            ! $41 V-blank-out
        .long ignore            ! $42 H-blank-in
        .long timer0            ! $43 timer 0
        .rept 0x7F - 0x43
        .long ignore            ! $44-$7F: timer 1, DSP, sound, SMPC, pad, DMA, VDP1, A-bus
        .endr

! (register, value) pairs for VDP2, 0 at the end; every other register stays 0
vdp2_setup:
        .long CYCA0L, 0x45FF    ! bank A, slots T0-T1: NBG0's and NBG1's character patterns
        .long CYCA0U, 0xFFFF
        .long CYCB0L, 0x01FF    ! bank B: their pattern names
        .long CYCB0U, 0xFFFF
        .long BGON, 0x0003      ! NBG0 and NBG1 on: 1x1 cells of 16 colours
        .long PNCN0, 0x8000     ! one-word pattern names
        .long PNCN1, 0x8000
        .long MPABN0, 0x2020    ! NBG0's four planes: page 32 ($40000)
        .long MPCDN0, 0x2020
        .long MPABN1, 0x2121    ! NBG1's: page 33
        .long MPCDN1, 0x2121
        .long ZMXIN0, 1         ! no zoom
        .long ZMYIN0, 1
        .long ZMXIN1, 1
        .long ZMYIN1, 1
        .long PRINA, 0x0607     ! the text in front of the marks
        .long BKTAU, 0x0003     ! the back screen: one colour, the word at VRAM $7FFFE
        .long BKTAL, 0xFFFF
        .long 0

rainbow:
        .word 0x001F, 0x015F, 0x029F, 0x03DF, 0x03F4, 0x03E8, 0x2BE0, 0x53E0
        .word 0x7FE0, 0x7EA0, 0x7D40, 0x7C0A, 0x7C15, 0x5C1F, 0x341F, 0x0C1F

! row, palette, text
texts:  .byte 2, 1
        .asciz "INTERRUPTS: SCU V-BLANK AND TIMER 0"
        .byte 6, 0
        .asciz "V-BLANK-IN, VECTOR 40H:"
        .byte 10, 0
        .asciz "TIMER 0, VECTOR 43H:"
        .byte 14, 0
        .asciz "TIMER 0 LINE: ASKED AND REACHED"
        .byte 16, 0
        .asciz "T0C     VCNT    "
        .byte 23, 0
        .asciz "THE MARKS AT THE EDGES SHOW THE LINE"
        .byte 24, 0
        .asciz "WHERE TIMER 0 INTERRUPTED THE CPU"
        .byte 26, 0
        .asciz "THE MAIN LOOP ONLY PRINTS"
        .byte 0

        .align 2
! palettes 0-2, colours 0-15
colors: .word 0, 0x7FFF, 0x0842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        .word 0, 0x7FFF, 0x0842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        .word 0, 0x0A1F, 0x0842, 0x0A1F, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0

! the marks' cell: its top two rows in colour 3
bar_cell:
        .long 0x33333333, 0x33333333, 0, 0, 0, 0, 0, 0

        .align 2
! sine, 256 steps, amplitude 31
sine:
        .byte 0, 1, 2, 2, 3, 4, 5, 5, 6, 7, 8, 8, 9, 10, 10, 11
        .byte 12, 13, 13, 14, 15, 15, 16, 17, 17, 18, 18, 19, 20, 20, 21, 21
        .byte 22, 22, 23, 23, 24, 24, 25, 25, 26, 26, 27, 27, 27, 28, 28, 28
        .byte 29, 29, 29, 29, 30, 30, 30, 30, 30, 31, 31, 31, 31, 31, 31, 31
        .byte 31, 31, 31, 31, 31, 31, 31, 31, 30, 30, 30, 30, 30, 29, 29, 29
        .byte 29, 28, 28, 28, 27, 27, 27, 26, 26, 25, 25, 24, 24, 23, 23, 22
        .byte 22, 21, 21, 20, 20, 19, 18, 18, 17, 17, 16, 15, 15, 14, 13, 13
        .byte 12, 11, 10, 10, 9, 8, 8, 7, 6, 5, 5, 4, 3, 2, 2, 1
        .byte 0, -1, -2, -2, -3, -4, -5, -5, -6, -7, -8, -8, -9, -10, -10, -11
        .byte -12, -13, -13, -14, -15, -15, -16, -17, -17, -18, -18, -19, -20, -20, -21, -21
        .byte -22, -22, -23, -23, -24, -24, -25, -25, -26, -26, -27, -27, -27, -28, -28, -28
        .byte -29, -29, -29, -29, -30, -30, -30, -30, -30, -31, -31, -31, -31, -31, -31, -31
        .byte -31, -31, -31, -31, -31, -31, -31, -31, -30, -30, -30, -30, -30, -29, -29, -29
        .byte -29, -28, -28, -28, -27, -27, -27, -26, -26, -25, -25, -24, -24, -23, -23, -22
        .byte -22, -21, -21, -20, -20, -19, -18, -18, -17, -17, -16, -15, -15, -14, -13, -13
        .byte -12, -11, -10, -10, -9, -8, -8, -7, -6, -5, -5, -4, -3, -2, -2, -1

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
