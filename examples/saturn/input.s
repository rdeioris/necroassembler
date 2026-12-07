# Input: the Saturn pad on port 1, each button lighting up its key, the D-pad moving a ball.
# Once a frame the SH-2 asks the SMPC for the controllers with its INTBACK command and reads
# the answer from the output registers: the port's status, the peripheral's ID ($02, a digital
# pad) and two bytes of buttons, a bit per button, 0 while it is held. The keys are text on NBG0
# over boxes on NBG1, each key in its own palette: lighting one up is two colour RAM writes. The
# ball is the only cell of NBG2, moved around by that layer's scroll registers.
#
#   necro -t saturn -o input.bin examples/saturn/input.s

        .saturn_title "NECRO INPUT EXAMPLE"

CHARS   = VDP2_VRAM             ! bank A: 16-colour cells, 32 bytes each
MAP0    = VDP2_VRAM + 0x40000   ! bank B: the text (NBG0), page 32
MAP1    = VDP2_VRAM + 0x42000   ! the key boxes (NBG1), page 33
MAP2    = VDP2_VRAM + 0x44000   ! the ball (NBG2), page 34
KEYS    = 13

start:
        bsr init_vdp2           ! display off, registers, VRAM and colour RAM cleared
        nop
        mov.l #fixed_colors,r1  ! palette 0 (white text) and 14 (yellow text and the ball)
        mov.l #VDP2_CRAM,r2
        mov.l @r1+,r3
        mov.l r3,@r2
        mov.l @r1+,r3
        mov.l r3,@(4,r2)
        mov.l #VDP2_CRAM + 14*32,r2
        mov #16,r3
1:      mov.w @r1+,r0
        mov.w r0,@r2
        dt r3
        bf/s 1b
        add #2,r2
        bsr make_font
        nop
        mov.l #cells,r1         ! cell 1: a box (colour 3), cell 2: the ball
        mov.l #CHARS + 1*32,r2
        mov #16,r3
2:      mov.l @r1+,r0
        mov.l r0,@r2
        dt r3
        bf/s 2b
        add #4,r2
        mov.l #MAP2,r1          ! the ball: NBG2's cell (0,0), palette 14
        mov.w #0xE002,r0
        mov.w r0,@r1

        ! the keys: their text on NBG0 and a box under it on NBG1, in palettes 1-13
        mov.l #keys,r8
        mov #1,r9               ! palette
3:      mov.b @r8+,r6           ! row
        mov.b @r8+,r5           ! column
        mov r6,r1               ! (row * 64 + column) * 2
        shll8 r1
        shlr r1
        add r5,r1
        add r5,r1
        mov.l #MAP0,r2
        add r2,r1
        mov r9,r3               ! the palette, in bits 15-12
        shll8 r3
        shll2 r3
        shll2 r3
4:      mov.b @r8+,r0
        tst r0,r0
        bt 5f
        or r3,r0                ! the character on NBG0
        mov.w r0,@r1
        mov.w #0x2000,r0        ! the box on NBG1, $2000 bytes further
        add r0,r1
        mov #1,r0
        or r3,r0
        mov.w r0,@r1
        mov.w #0x2000 - 2,r0
        bra 4b
        sub r0,r1
5:      add #1,r9
        mov #KEYS+1,r0
        cmp/ge r0,r9
        bf 3b

        mov.l #texts,r8         ! the other text
6:      mov.b @r8+,r6           ! row (0 ends the list), palette, text
        tst r6,r6
        bt 7f
        mov.b @r8+,r7
        mov.l #MAP0,r3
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
        bsr read_pad            ! r0: the buttons held, a bit each
        nop
        mov r0,r8

        ! each key: its palette's text (colour 1), shadow (2) and box (3)
        mov.l #masks,r1
        mov.l #VDP2_CRAM + 1*32 + 2,r2
        mov #KEYS,r3
8:      mov.w @r1+,r0
        tst r0,r8
        mov.l #released,r4
        bt 9f
        mov.l #held,r4
9:      mov.w @r4+,r0
        mov.w r0,@r2
        mov.w @r4+,r0
        mov.w r0,@(2,r2)
        mov.w @r4,r0
        mov.w r0,@(4,r2)
        dt r3
        bf/s 8b
        add #32,r2

        ! the ball: 2 pixels a frame for each direction held, kept on the screen
        mov.l #ball,r9
        mov.l @r9,r10           ! x
        mov.l @(4,r9),r11       ! y
        mov.w #0x8000,r0        ! right
        tst r0,r8
        bt 10f
        add #2,r10
10:     mov.w #0x4000,r0        ! left
        tst r0,r8
        bt 11f
        add #-2,r10
11:     mov.w #0x2000,r0        ! down
        tst r0,r8
        bt 12f
        add #2,r11
12:     mov.w #0x1000,r0        ! up
        tst r0,r8
        bt 13f
        add #-2,r11
13:     mov #0,r4               ! 0 <= x <= 312, 0 <= y <= 216
        mov.w #312,r5
        mov r10,r0
        bsr clamp
        nop
        mov r0,r10
        mov.w #216,r5
        mov r11,r0
        bsr clamp
        nop
        mov r0,r11
        mov.l r10,@r9
        mov.l r11,@(4,r9)
        ! the layer's scroll is the opposite of where its cell (0,0) should appear
        neg r10,r0
        mov.l #SCXN2,r1
        mov.w r0,@r1
        neg r11,r0
        mov.l #SCYN2,r1
        mov.w r0,@r1

        ! the four bytes read, in hexadecimal on row 17
        mov.l #MAP0 + (17*64 + 14)*2,r9
        mov.l #oregs,r10
        mov #4,r11
14:     mov.b @r10+,r0
        bsr print_hex
        nop
        dt r11
        bf/s 14b
        add #6,r9
        bra main
        nop

        .pool

! r0 between r4 and r5
clamp:  cmp/gt r0,r4
        bf 1f
        mov r4,r0
1:      cmp/gt r5,r0
        bf 2f
        mov r5,r0
2:      rts
        nop

! r0 = a byte: two hexadecimal digits on NBG0 at r9
print_hex:
        extu.b r0,r1
        shlr2 r0
        shlr2 r0
        and #15,r0
        mov #10,r2
        cmp/ge r2,r0
        bf 1f
        add #7,r0               ! 'A' - '0' - 10
1:      add #'0',r0
        mov.w r0,@r9
        mov r1,r0
        and #15,r0
        cmp/ge r2,r0
        bf 2f
        add #7,r0
2:      add #'0',r0
        rts
        mov.w r0,@(2,r9)

! INTBACK, peripheral data only. An SMPC command: wait for SF = 0, set SF to 1, write the
! parameters to IREG0-IREG2 and the command code to COMREG, wait for SF to return to 0, read the
! results from OREG0 on. For a pad directly on port 1: OREG0 = $F1 (directly connected, one
! peripheral), OREG1 = $02 (a digital pad, 2 bytes of data), OREG2 = Right Left Down Up Start
! A C B, OREG3 = R X Y Z L 1 1 1 (bit 7 first), 0 while a button is held.
! Returns the buttons in r0: OREG2:OREG3 inverted, 1 while held (0 without a pad).
read_pad:
        mov.l #SMPC_SF,r1
1:      mov.b @r1,r0
        tst #1,r0
        bf 1b
        mov #1,r0
        mov.b r0,@r1
        mov.l #SMPC_IREG0,r2
        mov #0x00,r0            ! IREG0: no status data
        mov.b r0,@r2
        mov #0x0A,r0            ! IREG1: peripheral data (bit 3), the time optimised (bit 1),
        mov.b r0,@(2,r2)        ! 15-byte mode for both ports (bits 7-4 = 0)
        mov #0xF0 - 0x100,r0    ! IREG2: $F0
        mov.b r0,@(4,r2)
        mov.l #SMPC_COMREG,r2
        mov #0x10,r0            ! INTBACK
        mov.b r0,@r2
2:      mov.b @r1,r0            ! done when SF is back to 0
        tst #1,r0
        bf 2b
        mov.l #SMPC_OREG0,r2    ! OREG0-OREG3 are bytes 2 apart
        mov.l #oregs,r3
        mov.b @r2,r0
        mov.b r0,@r3
        mov.b @(2,r2),r0
        mov.b r0,@(1,r3)
        mov.b @(4,r2),r0
        mov.b r0,@(2,r3)
        mov.b @(6,r2),r0
        mov.b r0,@(3,r3)
        mov.b @r3,r0            ! a pad on port 1?
        cmp/eq #0xF1 - 0x100,r0
        bf 3f
        mov.b @(1,r3),r0
        cmp/eq #0x02,r0
        bf 3f
        mov.b @(2,r3),r0        ! the two bytes, inverted
        extu.b r0,r0
        shll8 r0
        mov r0,r4
        mov.b @(3,r3),r0
        extu.b r0,r0
        or r4,r0
        not r0,r0
        mov.l #0xFFF8,r4        ! (bits 2-0 of OREG3 are always 1)
        rts
        and r4,r0
3:      rts
        mov #0,r0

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
ball:   .long 156, 150          ! the ball's x and y
oregs:  .byte 0, 0, 0, 0        ! OREG0-OREG3 as last read

! (register, value) pairs for VDP2, 0 at the end; every other register stays 0
vdp2_setup:
        .long CYCA0L, 0x456F    ! bank A reads, slots T0-T2: the characters of NBG0-NBG2
        .long CYCA0U, 0xFFFF
        .long CYCB0L, 0x012F    ! bank B: their pattern names
        .long CYCB0U, 0xFFFF
        .long BGON, 0x0007      ! NBG0-NBG2 on; 1x1 cells of 16 colours (CHCTLA/B 0)
        .long PNCN0, 0x8000     ! one-word pattern names: palette 15-12, flips 11-10, cell 9-0
        .long PNCN1, 0x8000
        .long PNCN2, 0x8000
        .long MPABN0, 0x2020    ! each layer's four planes show one page
        .long MPCDN0, 0x2020
        .long MPABN1, 0x2121
        .long MPCDN1, 0x2121
        .long MPABN2, 0x2222
        .long MPCDN2, 0x2222
        .long ZMXIN0, 1         ! no zoom
        .long ZMYIN0, 1
        .long ZMXIN1, 1
        .long ZMYIN1, 1
        .long PRINA, 0x0506     ! the text (6) over the boxes (5),
        .long PRINB, 0x0007     ! the ball (7) over both
        .long BKTAU, 0x0003     ! the back screen: one colour, at VRAM $7FFFE
        .long BKTAL, 0xFFFF
        .long 0

! palette 0's first colours, then palette 14: yellow text (1-2) and the ball (4-6)
fixed_colors:
        .word 0, 0x7FFF, 0x0842, 0
        .word 0, 0x1B9F, 0x0842, 0, 0x18DF, 0x7FFF, 0x084E, 0, 0, 0, 0, 0, 0, 0, 0, 0

! colours 1-3 of a key's palette: its text, the text's shadow and the box
released: .word 0x6318, 0x0421, 0x2108
held:     .word 0x0421, 0x0A1F, 0x0A1F

! the bit of each key in the buttons word (bits 15-3: Right Left Down Up Start A C B,
! R X Y Z L)
masks:  .word 0x1000, 0x4000, 0x8000, 0x2000, 0x0800, 0x0400, 0x0100, 0x0200
        .word 0x0040, 0x0020, 0x0010, 0x0008, 0x0080

! the keys, in the order of masks: row, column, text
keys:   .byte 7, 7
        .asciz " UP "
        .byte 9, 2
        .asciz " LEFT "
        .byte 9, 10
        .asciz " RIGHT "
        .byte 11, 6
        .asciz " DOWN "
        .byte 9, 17
        .asciz " START "
        .byte 11, 26
        .asciz " A "
        .byte 11, 30
        .asciz " B "
        .byte 11, 34
        .asciz " C "
        .byte 7, 26
        .asciz " X "
        .byte 7, 30
        .asciz " Y "
        .byte 7, 34
        .asciz " Z "
        .byte 4, 2
        .asciz "  L  "
        .byte 4, 33
        .asciz "  R  "

! row, palette, text
texts:  .byte 1, 14
        .asciz "INPUT: THE PAD ON PORT 1"
        .byte 15, 0
        .asciz "SMPC INTBACK, OREG0-OREG3:"
        .byte 25, 0
        .asciz "THE D-PAD MOVES THE BALL"
        .byte 0

        .align 2
! cell 1: a box of colour 3, cell 2: the ball (colours 4-6)
cells:  .long 0x33333333, 0x33333333, 0x33333333, 0x33333333
        .long 0x33333333, 0x33333333, 0x33333333, 0x33333333
        .long 0x00444400, 0x04554440, 0x45544444, 0x45444444
        .long 0x44444446, 0x44444466, 0x04446660, 0x00666600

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
