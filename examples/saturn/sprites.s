# Sprites: chompers crossing the screen, animated over four frames, and a big one that grows.
# VDP1 draws the sprites into its framebuffer from a list of 32-byte command tables in its VRAM:
# normal sprites (command 0) for the small ones, flipped when they go left, and a scaled sprite
# (command 1) for the big one. The four 16x16 frames are drawn by the program at start-up, in
# 4 bits a pixel with three colour lookup tables. Every frame the SH-2 rewrites the positions
# and the frame numbers, and VDP1 redraws the list by itself after each framebuffer swap. VDP2
# shows the framebuffer as its sprite layer, between the night sky and the text.
#
#   necro -t saturn -o sprites.bin examples/saturn/sprites.s

        .saturn_title "NECRO SPRITES EXAMPLE"

CHARS   = VDP2_VRAM             ! VDP2 bank A: the font's 16-colour cells
MAP0    = VDP2_VRAM + 0x40000   ! bank B: NBG0's map
BACK    = VDP2_VRAM + 0x7FE00   ! the back screen: a colour per line
LINES   = 224

CMD     = VDP1_VRAM             ! VDP1 command tables, 32 bytes each, from offset 0
LUT     = 0x800                 ! VDP1 VRAM offsets: three lookup tables of 16 colours
TEX     = 0x1000                ! the 4 frames of the chomper, 128 bytes each (16x16, 4 bits)
NSPR    = 6                     ! small sprites

! the fields of a command table
CTRL    = 0                     ! bit 15 end of list, 5-4 flip (bit 4 horizontal), 3-0 command
PMOD    = 4                     ! draw mode
COLR    = 6                     ! colour bank or lookup table address / 8
SRCA    = 8                     ! texture address / 8
SIZE    = 10                    ! texture width / 8 (bits 13-8) and height (7-0)
XA      = 12                    ! vertices A, B, C, D (only A for a normal sprite, A and C for
YA      = 14                    ! a scaled one: the top-left and bottom-right corners)
XC      = 20
YC      = 22

start:
        bsr init_vdp2           ! display off, registers, VRAM and colour RAM cleared
        nop
        mov.l #VDP2_CRAM,r1     ! palette 0 for the text: transparent, white, shadow
        mov.l #0x7FFF,r0
        mov.w r0,@(2,r1)
        mov.w #0x0842,r0
        mov.w r0,@(4,r1)
        bsr make_font
        nop
        mov.l #title,r4
        mov #1,r6
        bsr print_centred
        mov #0,r7
        mov.l #subtitle,r4
        mov #26,r6
        bsr print_centred
        mov #0,r7

        ! the night sky, a colour per line: red y / 16, green y / 32, blue 12
        mov.l #BACK,r1
        mov #0,r2
        mov.w #LINES,r3
1:      mov r2,r0
        shlr2 r0
        shlr2 r0
        mov r2,r4
        shlr2 r4
        shlr2 r4
        shlr r4
        shll2 r4
        shll2 r4
        shll r4
        or r4,r0
        mov.w #12 << 10,r4
        or r4,r0
        mov.w r0,@r1
        add #2,r1
        add #1,r2
        cmp/ge r3,r2
        bf 1b

        bsr init_vdp1
        nop
        bsr make_frames
        nop

        mov.l #TVMD,r1          ! display on: 320x224
        mov.w #0x8000,r0
        mov.w r0,@r1

main:   bsr wait_vblank         ! VDP1 has just swapped its framebuffers
        nop
        bsr move_sprites
        nop
        mov.l #frame,r1
        mov.l @r1,r0
        add #1,r0
        bra main
        mov.l r0,@r1

        .pool

! VDP1: 16-bit framebuffers swapped and erased at every frame, and the command list started
! after each swap. The list: system clipping, local coordinates, the sprites, the end.
init_vdp1:
        sts.l pr,@-r15
        mov #0,r0
        mov.l #TVMR,r1          ! 16 bits a pixel, no rotation
        mov.w r0,@r1
        mov.l #FBCR,r1          ! 0: swap and erase at every frame (automatic mode)
        mov.w r0,@r1
        mov.l #EWDR,r1          ! erase to 0: a transparent pixel for VDP2
        mov.w r0,@r1
        mov.l #EWLR,r1          ! the erased area: from (0,0)
        mov.w r0,@r1
        mov.l #EWRR,r1          ! to (319,223): (319+1)/8 in bits 15-9, 223 in bits 8-0
        mov.w #(40 << 9) | 223,r0
        mov.w r0,@r1

        mov.l #VDP1_VRAM,r1     ! clear the first 8 KiB of VDP1 VRAM
        mov.w #0x2000/4,r2
        mov #0,r0
1:      mov.l r0,@r1
        dt r2
        bf/s 1b
        add #4,r1

        mov.l #luts,r1          ! the three lookup tables
        mov.l #VDP1_VRAM + LUT,r2
        mov #48,r3
2:      mov.w @r1+,r0
        mov.w r0,@r2
        dt r3
        bf/s 2b
        add #2,r2

        mov.l #CMD,r1
        mov #9,r0               ! command 9: system clipping, to (319,223) in vertex C
        mov.w r0,@(CTRL,r1)
        mov.w #319,r0
        mov.w r0,@(XC,r1)
        mov.w #LINES-1,r0
        mov.w r0,@(YC,r1)
        add #32,r1
        mov #10,r0              ! command 10: local coordinates, (0,0) in vertex A
        mov.w r0,@(CTRL,r1)
        mov.l #CMD + (3 + NSPR)*32,r1
        mov.w #0x8000,r0        ! the end of the list
        mov.w r0,@(CTRL,r1)
        bsr move_sprites        ! the sprites' commands
        nop
        mov.l #PTMR,r1          ! 2: draw the list after every framebuffer change
        mov #2,r0
        mov.w r0,@r1
        lds.l @r15+,pr
        rts
        nop

! The chomper's four frames, mouth closed to wide open, at TEX: 16 rows of 8 bytes, the left
! pixel of each pair in the high nibble. Pixel (x,y) is measured from the centre in half pixels
! (dx = 2x - 15, dy = 2y - 15): it is inside the body if dx^2 + dy^2 <= 225, inside frame f's
! mouth if dx > 0 and 4|dy| < f dx. Colours: 1 the body, 2 its rim, 3 the eye, 0 transparent.
make_frames:
        mov.l #VDP1_VRAM + TEX,r1
        mov #0,r2               ! f
1:      mov #0,r3               ! y
2:      mov #0,r4               ! x
        mov #0,r10              ! the pixels, 4 bits each, 8 to a longword
3:      mov r4,r5               ! dx
        add r5,r5
        add #-15,r5
        mov r3,r6               ! dy
        add r6,r6
        add #-15,r6
        muls.w r5,r5
        sts macl,r7
        muls.w r6,r6
        sts macl,r0
        add r0,r7               ! dx^2 + dy^2
        mov #0,r0               ! outside: transparent
        mov.w #225,r11
        cmp/hi r11,r7
        bt 6f
        cmp/pl r5               ! the mouth
        bf 4f
        mov r6,r11              ! 4 |dy|
        cmp/pz r11
        bt 7f
        neg r11,r11
7:      shll2 r11
        mulu.w r2,r5            ! f dx
        sts macl,r12
        cmp/gt r11,r12
        bt 6f
4:      mov r4,r11              ! the eye: x 8-9, y 3-4
        add #-8,r11
        mov #2,r12
        cmp/hs r12,r11
        bt 5f
        mov r3,r11
        add #-3,r11
        cmp/hs r12,r11
        bt 5f
        bra 6f
        mov #3,r0
5:      mov #1,r0               ! the body, or its rim
        mov.w #150,r11
        cmp/hi r11,r7
        bf 6f
        mov #2,r0
6:      shll2 r10               ! in the next nibble
        shll2 r10
        or r0,r10
        mov r4,r0               ! every 8 pixels, a longword
        and #7,r0
        cmp/eq #7,r0
        bf 8f
        mov.l r10,@r1
        add #4,r1
8:      add #1,r4
        mov #16,r0
        cmp/ge r0,r4
        bf 3b
        add #1,r3
        cmp/ge r0,r3
        bf 2b
        add #1,r2
        mov #4,r0
        cmp/ge r0,r2
        bf 1b
        rts
        nop

        .pool

! Writes the commands of the six chompers and of the big one for the current frame.
move_sprites:
        mov.l #frame,r1
        mov.l @r1,r8
        mov.l #sprites,r9
        mov.l #CMD + 2*32,r10   ! after the clipping and the local coordinates
        mov #0,r11              ! sprite number
1:      mov.w @(8,r9),r0        ! command 0, a normal sprite: flipped (bit 4) if it goes left
        mov.w r0,@(CTRL,r10)
        mov r0,r13
        mov.w #0x0088,r0        ! draw mode: end codes off (bit 7), 4 bits with a lookup table
        mov.w r0,@(PMOD,r10)    ! (bits 5-3 = 1), colour 0 transparent
        mov.w @(6,r9),r0        ! the lookup table / 8
        mov.w r0,@(COLR,r10)
        mov.w #0x0210,r0        ! 16 pixels wide (2 x 8), 16 high
        mov.w r0,@(SIZE,r10)
        mov r8,r0               ! the frame: 0 1 2 3 3 2 1 0, a step every 4 frames, each
        shlr2 r0                ! chomper a step apart
        add r11,r0
        and #7,r0
        mov.l #chomp,r1
        mov.b @(r0,r1),r0
        add #TEX/128,r0         ! 128 bytes a frame: TEX / 8 + f * 16 = (TEX / 128 + f) * 16
        shll2 r0
        shll2 r0
        mov.w r0,@(SRCA,r10)
        mov.w @(4,r9),r0        ! x = (frame * speed + start) mod 512 - 96
        mov r0,r2
        mov.w @(2,r9),r0
        mulu.w r8,r0
        sts macl,r0
        add r2,r0
        mov.w #511,r2
        and r2,r0
        add #-96,r0
        tst r13,r13             ! going left: from the right edge
        bt 2f
        neg r0,r0
        mov.w #304,r2
        add r2,r0
2:      mov.w r0,@(XA,r10)
        mov.w @r9,r0            ! y
        mov.w r0,@(YA,r10)
        add #10,r9
        add #32,r10
        add #1,r11
        mov #NSPR,r0
        cmp/ge r0,r11
        bf 1b

        mov #1,r0               ! command 1: the scaled sprite, stretched from A to C
        mov.w r0,@(CTRL,r10)
        mov.w #0x0088,r0
        mov.w r0,@(PMOD,r10)
        mov.w #LUT/8,r0         ! the yellow lookup table
        mov.w r0,@(COLR,r10)
        mov.w #0x0210,r0
        mov.w r0,@(SIZE,r10)
        mov r8,r0               ! its frame, a step every 8 frames
        shlr2 r0
        shlr r0
        and #7,r0
        mov.l #chomp,r1
        mov.b @(r0,r1),r0
        add #TEX/128,r0
        shll2 r0
        shll2 r0
        mov.w r0,@(SRCA,r10)
        mov r8,r0               ! its size: 64 + 31 sin(2 frame), 33 to 95 pixels
        add r0,r0
        extu.b r0,r0
        mov.l #sine,r1
        mov.b @(r0,r1),r2
        add #64,r2
        mov r2,r3               ! half of it
        shlr r3
        mov.w #160,r0           ! A = centre - half
        sub r3,r0
        mov.w r0,@(XA,r10)
        add r2,r0               ! C = A + size - 1
        add #-1,r0
        mov.w r0,@(XC,r10)
        mov #116,r0
        sub r3,r0
        mov.w r0,@(YA,r10)
        add r2,r0
        add #-1,r0
        rts
        mov.w r0,@(YC,r10)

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

! r4 = text (0 at the end), r6 = row, r7 = palette: writes it centred on the row of NBG0's map
! and returns the address past its 0 in r4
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
        mov r6,r1               ! MAP0 + (row * 64 + column) * 2
        shll8 r1
        shlr r1
        add r5,r1
        add r5,r1
        mov.l #MAP0,r2
        add r2,r1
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

! the small sprites: y, speed (pixels a frame), start, lookup table / 8, CTRL (0 going right,
! $10 flipped horizontally, going left)
sprites:
        .word 36, 2, 0, LUT/8, 0
        .word 36, 2, 256, LUT/8, 0
        .word 64, 3, 100, (LUT + 64)/8, 0x10
        .word 168, 1, 50, (LUT + 32)/8, 0
        .word 168, 1, 300, (LUT + 32)/8, 0
        .word 196, 2, 400, (LUT + 64)/8, 0x10

! the lookup tables: 16-bit RGB colours (bit 15 set: VDP2 shows them as RGB, not palette)
luts:   .word 0, 0x839F, 0x825C, 0x9842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0     ! yellow
        .word 0, 0xFF88, 0xEA44, 0x9842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0     ! cyan
        .word 0, 0xD19F, 0xB8D8, 0x9842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0     ! pink

chomp:  .byte 0, 1, 2, 3, 3, 2, 1, 0

title:    .asciz "SPRITES: VDP1"
subtitle: .asciz "NORMAL SPRITES AND A SCALED ONE"

        .align 2
! (register, value) pairs for VDP2, 0 at the end; every other register stays 0
vdp2_setup:
        .long CYCA0L, 0x4FFF    ! bank A, slot T0: NBG0's character patterns
        .long CYCA0U, 0xFFFF
        .long CYCB0L, 0x0FFF    ! bank B, slot T0: NBG0's pattern names
        .long CYCB0U, 0xFFFF
        .long BGON, 0x0001      ! NBG0 on: 1x1 cells of 16 colours (CHCTLA 0)
        .long PNCN0, 0x8000     ! one-word pattern names
        .long MPABN0, 0x2020    ! all four planes: page 32 ($40000)
        .long MPCDN0, 0x2020
        .long ZMXIN0, 1         ! no zoom
        .long ZMYIN0, 1
        .long SPCTL, 0x0020     ! sprite layer: type 0, palette and RGB pixels (bit 5)
        .long PRISA, 0x0505     ! sprite priority 5 (RGB pixels use register 0)
        .long PRISB, 0x0505
        .long PRISC, 0x0505
        .long PRISD, 0x0505
        .long PRINA, 0x0006     ! the text in front (6)
        .long BKTAU, 0x8003     ! back screen: a colour per line, from VRAM $7FE00
        .long BKTAL, 0xFF00
        .long 0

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
