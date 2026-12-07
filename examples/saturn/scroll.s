# Scroll: two tile layers scrolling smoothly in both directions at different speeds (parallax).
# NBG0, the front layer of platforms and labels, moves 1.5 pixels a frame to the left while it
# bobs up and down; NBG1, a checkerboard behind it, moves at half the speed. The VDP2 does all
# of it from its scroll registers: an integer part (SCXINn, SCYINn) and a fraction in 1/256ths
# (SCXDNn, SCYDNn), written as one 16.16 longword per axis in the vertical blank. Their maps are
# 64x64 cells, repeated in the four planes, so the picture wraps around every 512 pixels. NBG2
# holds the text that stays put.
#
#   necro -t saturn -o scroll.bin examples/saturn/scroll.s

        .saturn_title "NECRO SCROLL EXAMPLE"

CHARS   = VDP2_VRAM             ! bank A: 16-colour cells, 32 bytes each, numbered from 0
MAP0    = VDP2_VRAM + 0x40000   ! bank B: NBG0's 64x64-cell page (page 32 of $2000 bytes)
MAP1    = VDP2_VRAM + 0x42000   ! NBG1's (page 33)
MAP2    = VDP2_VRAM + 0x44000   ! NBG2's (page 34)

start:
        bsr init_vdp2           ! display off, registers, VRAM and colour RAM cleared
        nop

        mov.l #palettes,r1      ! 4 palettes of 16 colours
        mov.l #VDP2_CRAM,r2
        mov #64,r3
1:      mov.w @r1+,r0
        mov.w r0,@r2
        dt r3
        bf/s 1b
        add #2,r2
        bsr make_font           ! cells 32-90: the font
        nop
        mov.l #cells,r1         ! cells 1-3: a block, and the checkerboard's two squares
        mov.l #CHARS + 1*32,r2
        mov #24,r3
2:      mov.l @r1+,r0
        mov.l r0,@r2
        dt r3
        bf/s 2b
        add #4,r2

        ! the two maps, cell by cell
        mov.l #MAP0,r10
        mov.l #MAP1,r11
        mov #0,r8               ! row
3:      mov #0,r9               ! column
4:      mov r8,r0               ! NBG1: squares of 4x4 cells, cell 2 or 3 in palette 2
        shlr2 r0
        mov r9,r1
        shlr2 r1
        xor r1,r0
        and #1,r0
        add #2,r0
        mov.w #0x2000,r1
        or r1,r0
        mov.w r0,@r11
        add #2,r11
        mov #0,r1               ! NBG0: platforms of 9 blocks on every 8th row, each row's
        mov r8,r0               ! shifted along: (column + 3 row) mod 16 < 9
        and #7,r0
        cmp/eq #7,r0
        bf 5f
        mov r8,r0
        add r8,r0
        add r8,r0
        add r9,r0
        and #15,r0
        mov #9,r2
        cmp/hs r2,r0
        bt 5f
        mov.w #0x1001,r1        ! the block, palette 1
5:      mov.w r1,@r10
        add #2,r10
        add #1,r9
        mov #64,r0
        cmp/ge r0,r9
        bf 4b
        add #1,r8
        cmp/ge r0,r8
        bf 3b

        ! labels in NBG0's map, which scroll with it, and the fixed text of NBG2
        mov.l #labels,r8
6:      mov.b @r8+,r6           ! map (0 or 2), row, palette, text; -1 ends the list
        mov r6,r0
        cmp/eq #-1,r0
        bt 7f
        mov.l #MAP0,r3
        tst r6,r6
        bt 8f
        mov.l #MAP2,r3
8:      mov.b @r8+,r6
        mov.b @r8+,r7
        bsr print_centred
        mov r8,r4
        bra 6b
        mov r4,r8
7:
        mov.l #TVMD,r1          ! display on: 320x224
        mov.w #0x8000,r0
        mov.w r0,@r1

main:   bsr wait_vblank
        nop
        mov.l #frame,r1
        mov.l @r1,r8
        add #1,r8
        mov.l r8,@r1

        ! x: 1.5 pixels a frame, in 16.16 fixed point: frame * $18000, the layer moving left
        mov.l #0x18000,r0
        mul.l r8,r0
        sts macl,r2
        ! y: 40 sin(frame), in 16.16: sine (-31..31) * 1.3 * 65536
        mov r8,r0
        extu.b r0,r0
        mov.l #sine,r1
        mov.b @(r0,r1),r3
        mov.l #0x14CCC,r0
        mul.l r0,r3
        sts macl,r3
        ! a longword write to SCXIN0 sets SCXIN0 (integer, high word) and SCXDN0 (fraction,
        ! low word) together: the integer part wraps at 2048, the map at 512 anyway
        mov.l #SCXIN0,r1
        mov.l r2,@r1
        mov.l #SCYIN0,r1
        mov.l r3,@r1
        ! NBG1: half of both
        shar r2
        shar r3
        mov.l #SCXIN1,r1
        mov.l r2,@r1
        mov.l #SCYIN1,r1
        bra main
        mov.l r3,@r1

        .pool

! waits for the start of the next vertical blank (TVSTAT bit 3)
wait_vblank:
        mov.l #TVSTAT,r1
1:      mov.w @r1,r0            ! the end of the current one
        tst #8,r0
        bf 1b
2:      mov.w @r1,r0            ! then the start of the next
        tst #8,r0
        bt 2b
        rts
        nop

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
frame:  .long 0

! (register, value) pairs for VDP2, 0 at the end; every other register stays 0
vdp2_setup:
        .long CYCA0L, 0x456F    ! bank A reads, slots T0-T2: the characters of NBG0-NBG2
        .long CYCA0U, 0xFFFF
        .long CYCB0L, 0x012F    ! bank B: their pattern names
        .long CYCB0U, 0xFFFF
        .long BGON, 0x0007      ! NBG0, NBG1 and NBG2 on; 1x1 cells of 16 colours (CHCTLA/B 0)
        .long PNCN0, 0x8000     ! one-word pattern names: palette 15-12, flips 11-10, cell 9-0
        .long PNCN1, 0x8000
        .long PNCN2, 0x8000
        .long MPABN0, 0x2020    ! each layer's four planes show the same page
        .long MPCDN0, 0x2020
        .long MPABN1, 0x2121
        .long MPCDN1, 0x2121
        .long MPABN2, 0x2222
        .long MPCDN2, 0x2222
        .long ZMXIN0, 1         ! no zoom on NBG0 and NBG1
        .long ZMYIN0, 1
        .long ZMXIN1, 1
        .long ZMYIN1, 1
        .long PRINA, 0x0506     ! NBG0 6 in front of NBG1 5,
        .long PRINB, 0x0007     ! and NBG2 7 in front of both
        .long 0

palettes:
        .word 0, 0x7FFF, 0x0842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0     ! white text
        .word 0, 0, 0, 0x2B8C, 0x1A86, 0x1142, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0 ! the blocks
        .word 0, 0, 0, 0, 0, 0, 0x38C4, 0x4906, 0, 0, 0, 0, 0, 0, 0, 0      ! the squares
        .word 0, 0x1B9F, 0x0842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0     ! yellow text

! cells 1-3, a 32-bit row of 8 pixels per line: a green block lit at the top left (colours
! 3-5), then two plain squares (colours 6 and 7)
cells:  .long 0x33333333, 0x34444445, 0x34444445, 0x34444445
        .long 0x34444445, 0x34444445, 0x34444445, 0x35555555
        .long 0x66666666, 0x66666666, 0x66666666, 0x66666666
        .long 0x66666666, 0x66666666, 0x66666666, 0x66666666
        .long 0x77777777, 0x77777777, 0x77777777, 0x77777777
        .long 0x77777777, 0x77777777, 0x77777777, 0x77777777

! map (0: NBG0, 2: NBG2), row, palette, text
labels: .byte 0, 3, 0
        .asciz "NBG0 MOVES 1.5 PIXELS A FRAME"
        .byte 0, 19, 0
        .asciz "NBG1 BEHIND IT AT HALF SPEED"
        .byte 0, 35, 0
        .asciz "SCROLLING NEEDS NO REDRAWING"
        .byte 0, 51, 0
        .asciz "THE MAP WRAPS EVERY 512 PIXELS"
        .byte 2, 1, 3
        .asciz "SCROLL: NBG0 AND NBG1"
        .byte 2, 26, 3
        .asciz "SCXIN/SCXDN AND SCYIN/SCYDN"
        .byte -1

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
