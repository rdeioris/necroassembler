# VDP1: a distorted sprite, a Gouraud-shaded polygon, a polyline and a line, all turning.
# VDP1 is the Saturn's sprite and polygon processor: it walks a list of 32-byte command tables
# in its VRAM and draws each into its framebuffer, which VDP2 shows as the sprite layer. Here a
# distorted sprite maps a 32x32 texture onto four corners that wobble as they turn, a polygon
# gets its colour from its four corners (a Gouraud table: one colour per vertex, blended across),
# and a polyline and a line draw outlines. The list is copied into VDP1 VRAM once from the table
# at the end; every frame the SH-2 only rewrites the vertices, and VDP1 redraws the list by itself
# after each framebuffer swap.
#
#   necro -t saturn -o vdp1.bin examples/saturn/vdp1.s

        .saturn_title "NECRO VDP1 EXAMPLE"

CHARS   = VDP2_VRAM             ! VDP2 bank A: the font's 16-colour cells
MAP0    = VDP2_VRAM + 0x40000   ! bank B: NBG0's map
BACK    = VDP2_VRAM + 0x7FE00   ! the back screen: a colour per line
LINES   = 224

CMD     = VDP1_VRAM             ! VDP1 command tables, 32 bytes each, from offset 0
LUT     = 0x800                 ! VDP1 VRAM offsets: the texture's colour lookup table,
GOURAUD = 0x900                 ! the polygon's Gouraud table,
TEX     = 0x1000                ! the texture, 32x32 pixels of 4 bits
NCMD    = 7

! the fields of a command table
CTRL    = 0                     ! bit 15 end of list, 3-0 the command
PMOD    = 4                     ! draw mode
COLR    = 6                     ! a colour, or a lookup table address / 8
SRCA    = 8                     ! texture address / 8
SIZE    = 10                    ! texture width / 8 (bits 13-8) and height (7-0)
XA      = 12                    ! the vertices: A (12-15), B (16-19), C (20-23), D (24-27),
GRDA    = 28                    ! clockwise from the top left; the Gouraud table address / 8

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
        mov.l #texts,r8
1:      mov.b @r8+,r6           ! row (0 ends the list), column, text
        tst r6,r6
        bt 2f
        mov.b @r8+,r5
        bsr print
        mov r8,r4
        bra 1b
        mov r4,r8
2:
        ! the back screen, a colour per line: blue y / 16, green y / 32, red 2
        mov.l #BACK,r1
        mov #0,r2
        mov.w #LINES,r3
3:      mov r2,r0
        shlr2 r0
        shlr2 r0
        shlr r0
        shll2 r0
        shll2 r0
        shll r0
        mov r2,r4
        shlr2 r4
        shlr2 r4
        shll8 r4
        shll2 r4
        or r4,r0
        add #2,r0
        mov.w r0,@r1
        add #2,r1
        add #1,r2
        cmp/ge r3,r2
        bf 3b

        bsr init_vdp1
        nop

        mov.l #TVMD,r1          ! display on: 320x224
        mov.w #0x8000,r0
        mov.w r0,@r1

main:   bsr wait_vblank         ! VDP1 has just swapped its framebuffers
        nop
        bsr move
        nop
        mov.l #frame,r1
        mov.l @r1,r0
        add #1,r0
        bra main
        mov.l r0,@r1

        .pool

! VDP1: 16-bit framebuffers swapped and erased at every frame, the command list started after
! each swap
init_vdp1:
        sts.l pr,@-r15
        mov #0,r0
        mov.l #TVMR,r1          ! 16 bits a pixel, no rotation
        mov.w r0,@r1
        mov.l #FBCR,r1          ! 0: swap and erase at every frame
        mov.w r0,@r1
        mov.l #EWDR,r1          ! erase to 0: a transparent pixel for VDP2
        mov.w r0,@r1
        mov.l #EWLR,r1          ! the erased area: (0,0)
        mov.w r0,@r1
        mov.l #EWRR,r1          ! to (319,223)
        mov.w #(40 << 9) | 223,r0
        mov.w r0,@r1

        mov.l #commands,r1      ! the command list
        mov.l #CMD,r2
        mov.w #NCMD*32/4,r3
1:      mov.l @r1+,r0
        mov.l r0,@r2
        dt r3
        bf/s 1b
        add #4,r2
        mov.l #lut,r1           ! the lookup table and the Gouraud table, 20 words
        mov.l #VDP1_VRAM + LUT,r2
        mov #16,r3
2:      mov.w @r1+,r0
        mov.w r0,@r2
        dt r3
        bf/s 2b
        add #2,r2
        mov.l #VDP1_VRAM + GOURAUD,r2
        mov #4,r3
3:      mov.w @r1+,r0
        mov.w r0,@r2
        dt r3
        bf/s 3b
        add #2,r2

        ! the texture: a border (colour 3) around a checkerboard of 8x8 squares (1 and 2),
        ! 16 bytes a row, the left pixel of each pair in the high nibble
        mov.l #VDP1_VRAM + TEX,r1
        mov #0,r3               ! y
4:      mov #0,r4               ! x
5:      mov r4,r0
        add #-2,r0
        mov #28,r2
        cmp/hs r2,r0            ! x outside 2..29
        bt 6f
        mov r3,r0
        add #-2,r0
        cmp/hs r2,r0            ! y outside 2..29
        bt 6f
        mov r4,r0               ! the checkerboard
        xor r3,r0
        shlr2 r0
        shlr r0
        and #1,r0
        bra 7f
        add #1,r0
6:      mov #3,r0
7:      shll2 r10
        shll2 r10
        or r0,r10
        mov r4,r0               ! every 8 pixels, a longword
        and #7,r0
        cmp/eq #7,r0
        bf 8f
        mov.l r10,@r1
        add #4,r1
8:      add #1,r4
        mov #32,r0
        cmp/ge r0,r4
        bf 5b
        add #1,r3
        cmp/ge r0,r3
        bf 4b

        bsr move                ! the first vertices
        nop
        mov.l #PTMR,r1          ! 2: draw the list after every framebuffer change
        mov #2,r0
        mov.w r0,@r1
        lds.l @r15+,pr
        rts
        nop

        .pool

! the vertices of the frame (relative to the local coordinates' origin, the centre)
move:   sts.l pr,@-r15
        mov.l #frame,r1
        mov.l @r1,r11
        mov.l #CMD + 2*32 + XA,r1       ! the distorted sprite: left, turning, wobbling
        mov #-80,r2
        mov #-12,r3
        mov r11,r4
        mov #40,r5
        bsr quad
        mov #1,r6
        mov.l #CMD + 3*32 + XA,r1       ! the polygon: right, turning the other way
        mov #80,r2
        mov #-12,r3
        neg r11,r4
        mov #40,r5
        bsr quad
        mov #0,r6
        mov.l #CMD + 4*32 + XA,r1       ! the polyline: below, slowly
        mov #0,r2
        mov #50,r3
        mov r11,r4
        shlr r4
        mov #32,r5
        bsr quad
        mov #0,r6
        mov.l #CMD + 5*32 + XA,r1       ! the line: from the centre of the polyline,
        mov #0,r0                       ! a hand turning backwards
        mov.w r0,@r1
        mov #50,r0
        mov.w r0,@(2,r1)
        mov r11,r4
        shll r4
        neg r4,r4
        mov #0,r2
        mov #50,r3
        mov #24,r5
        add #4,r1
        bsr vertex
        mov #0,r6
        lds.l @r15+,pr
        rts
        nop

! r1 = vertex A of a command, (r2,r3) = centre, r4 = angle (256 to a turn), r5 = radius,
! r6 = 1 to wobble: four vertices, a quarter of a turn apart, from the top left (225 degrees)
! clockwise. When wobbling, each corner's distance changes with 2 x its angle, so that opposite
! corners move in and out together.
quad:   sts.l pr,@-r15
        mov #4,r12
        mov.w #160,r0           ! 160/256 of a turn: the top left
        add r0,r4
1:      bsr vertex
        nop
        add #4,r1
        dt r12
        bf/s 1b
        add #64,r4
        lds.l @r15+,pr
        rts
        nop

! one vertex at r1: (r2,r3) + (r5 + wobble) (cos r4, sin r4)
vertex: mov.l #sine,r7
        mov r5,r9               ! the radius
        tst r6,r6
        bt 1f
        mov r4,r0               ! + sine(2 angle) / 4: up to 8 pixels in or out
        add r0,r0
        extu.b r0,r0
        mov.b @(r0,r7),r0
        shar r0
        shar r0
        add r0,r9
1:      mov r4,r0               ! x = centre + radius x cos / 32 (the sine table goes to 31)
        add #64,r0
        extu.b r0,r0
        mov.b @(r0,r7),r8
        muls.w r9,r8
        sts macl,r8
        shar r8
        shar r8
        shar r8
        shar r8
        shar r8
        add r2,r8
        mov r8,r0
        mov.w r0,@r1
        mov r4,r0               ! y = centre + radius x sin / 32
        extu.b r0,r0
        mov.b @(r0,r7),r8
        muls.w r9,r8
        sts macl,r8
        shar r8
        shar r8
        shar r8
        shar r8
        shar r8
        add r3,r8
        mov r8,r0
        rts
        mov.w r0,@(2,r1)

        .pool

! r4 = text (0 at the end), r5 = column, r6 = row: writes it on NBG0 in palette 0 and returns
! the address past its 0 in r4
print:  mov r6,r1               ! MAP0 + (row * 64 + column) * 2
        shll8 r1
        shlr r1
        add r5,r1
        add r5,r1
        mov.l #MAP0,r2
        add r2,r1
1:      mov.b @r4+,r0
        tst r0,r0
        bt 2f
        mov.w r0,@r1            ! the cell number is the character's code
        bra 1b
        add #2,r1
2:      rts
        nop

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

        .pool

! ------------------------------------------------------------------------------- data

        .align 2
frame:  .long 0

! The command list, copied into VDP1 VRAM: 16 words per command (CTRL LINK PMOD COLR SRCA
! SIZE XA YA XB YB XC YC XD YD GRDA, one unused). The vertices are filled in every frame.
commands:
        ! 0, command 9, system clipping: nothing is drawn beyond (319,223), vertex C
        .word 0x0009, 0, 0, 0, 0, 0, 0, 0, 0, 0, 319, 223, 0, 0, 0, 0
        ! 1, command 10, local coordinates: the vertices that follow are from (160,120)
        .word 0x000A, 0, 0, 0, 0, 0, 160, 120, 0, 0, 0, 0, 0, 0, 0, 0
        ! 2, command 2, distorted sprite: the texture (4 bits with a lookup table, PMOD bits
        ! 5-3 = 1, end codes off, bit 7) stretched over four corners
        .word 0x0002, 0, 0x0088, LUT/8, TEX/8, 0x0420, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ! 3, command 4, polygon: one RGB colour, mid-grey (16,16,16), changed at each corner by
        ! the Gouraud table (PMOD bits 2-0 = 4): a table value of 16 leaves a component as it is
        .word 0x0004, 0, 0x00C4, 0xC210, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, GOURAUD/8, 0
        ! 4, command 5, polyline: the outline through the four vertices, white
        .word 0x0005, 0, 0x00C0, 0xFFFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ! 5, command 6, line: from A to B, yellow
        .word 0x0006, 0, 0x00C0, 0x83FF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ! 6: the end of the list (CTRL bit 15)
        .word 0x8000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0

! the texture's lookup table: RGB colours (bit 15 set), 0 transparent
lut:    .word 0, 0x821F, 0xC04A, 0xFFFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
! the Gouraud table: a 5-bit blue, green, red per vertex, A to D: red, green, blue, yellow
        .word 0x001F, 0x03E0, 0x7C00, 0x03FF

! row, column, text
texts:  .byte 1, 6
        .asciz "VDP1: POLYGONS AND DISTORTION"
        .byte 21, 5
        .asciz "DISTORTED"
        .byte 22, 7
        .asciz "SPRITE"
        .byte 21, 26
        .asciz "GOURAUD"
        .byte 22, 26
        .asciz "POLYGON"
        .byte 26, 10
        .asciz "POLYLINE AND LINE"
        .byte 0

! (register, value) pairs for VDP2, 0 at the end; every other register stays 0
        .align 2
vdp2_setup:
        .long CYCA0L, 0x4FFF    ! bank A, slot T0: NBG0's character patterns
        .long CYCA0U, 0xFFFF
        .long CYCB0L, 0x0FFF    ! bank B, slot T0: NBG0's pattern names
        .long CYCB0U, 0xFFFF
        .long BGON, 0x0001      ! NBG0 on: 1x1 cells of 16 colours
        .long PNCN0, 0x8000     ! one-word pattern names
        .long MPABN0, 0x2020    ! all four planes: page 32 ($40000)
        .long MPCDN0, 0x2020
        .long ZMXIN0, 1         ! no zoom
        .long ZMYIN0, 1
        .long SPCTL, 0x0020     ! sprite layer: type 0, palette and RGB pixels
        .long PRISA, 0x0505     ! sprite priority 5
        .long PRISB, 0x0505
        .long PRISC, 0x0505
        .long PRISD, 0x0505
        .long PRINA, 0x0006     ! the text in front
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
