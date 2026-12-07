# Video: a framed title screen on two VDP2 tile layers, over a colour-per-line gradient.
# NBG0 holds the text and NBG1 the panel behind it, both made of 8x8 cells of 16 colours: the
# font is expanded at run time from 1-bit rows into 4-bit cells in VDP2 VRAM bank A, each
# layer's map (a 16-bit pattern name per cell) is in bank B, and the colours are in colour RAM.
# The panel is half transparent (colour calculation), and the back screen behind everything
# takes a colour per line from a table in VRAM: a sunset sky with no CPU work per frame.
#
#   necro -t saturn -o video.bin examples/saturn/video.s

        .saturn_title "NECRO VIDEO EXAMPLE"

CHARS   = VDP2_VRAM             ! bank A: character patterns, 32 bytes per 16-colour cell
MAP0    = VDP2_VRAM + 0x40000   ! bank B: NBG0's 64x64-cell page (page 32 of $2000 bytes)
MAP1    = VDP2_VRAM + 0x42000   ! and NBG1's (page 33)
BACK    = VDP2_VRAM + 0x7FE00   ! the back screen: 224 colours, one per line
LINES   = 224

! A colour is 15 bits: blue in bits 14-10, green 9-5, red 4-0.

start:
        bsr init_vdp2           ! display off, registers, VRAM and colour RAM cleared
        nop

        ! the colours: 4 palettes of 16 at colour RAM index 0 (palette p is colours 16p-16p+15)
        mov.l #palettes,r1
        mov.l #VDP2_CRAM,r2
        mov #64,r3
1:      mov.w @r1+,r0
        mov.w r0,@r2
        dt r3
        bf/s 1b
        add #2,r2

        ! the cells: the font at character numbers 32-90 (the ASCII codes), then the panel's
        bsr make_font
        nop
        mov.l #panel_cells,r1   ! cells 1 and 2: the frame and the inside of the panel
        mov.l #CHARS + 1*32,r2
        mov #16,r3
2:      mov.l @r1+,r0
        mov.l r0,@r2
        dt r3
        bf/s 2b
        add #4,r2

        ! NBG1: the panel, columns 3-36 and rows 4-23, with palette 3
        mov #4,r8               ! row
3:      mov #3,r9               ! column
4:      mov #2,r0               ! inside: cell 2
        mov #4,r1               ! on the edge: cell 1
        cmp/eq r1,r8
        bt 5f
        mov #23,r1
        cmp/eq r1,r8
        bt 5f
        mov #3,r1
        cmp/eq r1,r9
        bt 5f
        mov #36,r1
        cmp/eq r1,r9
        bf 6f
5:      mov #1,r0
6:      mov.w #0x3000,r1        ! pattern name: palette 3 in bits 15-12, cell number in 9-0
        or r1,r0
        mov r8,r1               ! address: MAP1 + (row * 64 + column) * 2
        shll8 r1
        shlr r1
        add r9,r1
        add r9,r1
        mov.l #MAP1,r2
        add r2,r1
        mov.w r0,@r1
        add #1,r9
        mov #37,r0
        cmp/ge r0,r9
        bf 4b
        add #1,r8
        mov #24,r0
        cmp/ge r0,r8
        bf 3b

        ! NBG0: the text, each line centred, in its palette (white, yellow or cyan)
        mov.l #texts,r8
7:      mov.b @r8+,r6           ! row (0 ends the list)
        tst r6,r6
        bt 8f
        mov.b @r8+,r7           ! palette
        bsr print_centred
        mov r8,r4
        mov r4,r8               ! past the text's 0
        bra 7b
        nop
8:
        ! the back screen: a colour per line, from deep blue at the top to orange at the bottom
        mov.l #BACK,r1
        mov #0,r2               ! line y
        mov.w #LINES,r3
9:      mov r2,r0               ! red = y / 8 (0-27)
        shlr2 r0
        shlr r0
        mov r2,r4               ! green = y / 16 (0-13)
        shlr2 r4
        shlr2 r4
        mov r4,r5               ! blue = 16 - y / 16
        neg r5,r5
        add #16,r5
        shll2 r4                ! green << 5
        shll2 r4
        shll r4
        or r4,r0
        shll8 r5                ! blue << 10
        shll2 r5
        or r5,r0
        mov.w r0,@r1
        add #2,r1
        add #1,r2
        cmp/ge r3,r2
        bf 9b

        mov.l #TVMD,r1          ! display on: 320x224, non-interlaced
        mov.w #0x8000,r0
        mov.w r0,@r1

forever:
        bra forever             ! the picture needs nothing more from the CPU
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

        .align 2
! (register, value) pairs, 0 at the end; every other register stays 0
vdp2_setup:
        .long CYCA0L, 0x45FF    ! bank A reads, slots T0-T3: NBG0 (4) and NBG1 (5) characters
        .long CYCA0U, 0xFFFF    ! F: no access
        .long CYCB0L, 0x01FF    ! bank B: NBG0 (0) and NBG1 (1) pattern names
        .long CYCB0U, 0xFFFF
        .long BGON, 0x0003      ! NBG0 and NBG1 on
        .long CHCTLA, 0x0000    ! both: 1x1-cell characters of 16 colours
        .long PNCN0, 0x8000     ! one-word pattern names: palette 15-12, flips 11-10, cell 9-0
        .long PNCN1, 0x8000
        .long PLSZ, 0x0000      ! a plane is one page of 64x64 cells
        .long MPABN0, 0x2020    ! NBG0: planes A, B, C and D are all page 32 ($40000)
        .long MPCDN0, 0x2020
        .long MPABN1, 0x2121    ! NBG1: page 33 ($42000)
        .long MPCDN1, 0x2121
        .long ZMXIN0, 1         ! coordinate increments of 1.0: no zoom
        .long ZMYIN0, 1
        .long ZMXIN1, 1
        .long ZMYIN1, 1
        .long PRINA, 0x0607     ! the text (NBG0, 7) in front of the panel (NBG1, 6)
        .long CCCTL, 0x0002     ! colour calculation on NBG1: blended with what is behind
        .long CCRNA, 0x0A00     ! NBG1's ratio: 10/32 of the gradient shows through
        .long BKTAU, 0x8003     ! the back screen: a colour per line (bit 15), from VRAM word
        .long BKTAL, 0xFF00     ! address $3FF00 (byte address $7FE00)
        .long 0

! palettes 0-3: colour 0 is transparent in every palette
palettes:
        .word 0, 0x7FFF, 0x0842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0     ! white text
        .word 0, 0x1B9F, 0x0842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0     ! yellow
        .word 0, 0x7F8C, 0x0842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0     ! cyan
        .word 0, 0, 0, 0x6290, 0x4988, 0x2082, 0x28C4, 0x2CE5, 0, 0, 0, 0, 0, 0, 0, 0 ! panel

! the panel's cells, a 32-bit row of 8 pixels per line: 1 is the frame (lit at the top and
! left, shaded at the bottom and right), 2 the inside (a fine dither of two dark blues)
panel_cells:
        .long 0x33333333, 0x34444445, 0x34444445, 0x34444445
        .long 0x34444445, 0x34444445, 0x34444445, 0x35555555
        .long 0x67676767, 0x76767676, 0x67676767, 0x76767676
        .long 0x67676767, 0x76767676, 0x67676767, 0x76767676

! row, palette, text
texts:  .byte 6, 1
        .asciz "SEGA SATURN"
        .byte 9, 0
        .asciz "VDP2 TILE LAYERS: NBG0 AND NBG1"
        .byte 11, 0
        .asciz "8X8 CELLS OF 16 COLOURS"
        .byte 13, 0
        .asciz "THE FONT IS MADE FROM 1-BIT ROWS"
        .byte 15, 0
        .asciz "THE PANEL IS HALF TRANSPARENT"
        .byte 17, 0
        .asciz "THE SKY: A COLOUR PER LINE"
        .byte 20, 2
        .asciz "NECROASSEMBLER"
        .byte 0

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
