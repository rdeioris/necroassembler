# Rotation: the VDP2's rotation background RBG0 turning and zooming a bitmap, a matrix a frame.
# RBG0 shows a 512x256 bitmap of 256 colours through an affine transformation: for each screen
# pixel the VDP2 computes where to read in the bitmap from a rotation parameter table in VRAM (a
# start point, increments, a 2x3 matrix, a centre and a translation), and repeats the bitmap
# beyond its edges. The SH-2 draws a checkerboard with big letters into the bitmap once; in
# every vertical blank it writes four matrix entries, s cos a, -s sin a, s sin a and s cos a,
# with the angle a growing and the scale s swinging between 0.5 and 1.5. NBG0 shows the text,
# which does not turn.
#
#   necro -t saturn -o rotation.bin examples/saturn/rotation.s

        .saturn_title "NECRO ROTATION EXAMPLE"

BITMAP  = VDP2_VRAM             ! bank A0: RBG0's bitmap, 512x256 bytes
CHARS   = VDP2_VRAM + 0x40000   ! bank B0: the font's cells (character numbers from 8192)
MAP0    = VDP2_VRAM + 0x42000   ! bank B0: NBG0's map, page 33
TABLE   = VDP2_VRAM + 0x7FF00   ! bank B1: the rotation parameter table (A)

! rotation registers without predefined names
RPMD    = 0x25F800B0            ! rotation parameter mode: 0, parameter A only
RPTAU   = 0x25F800BC            ! rotation parameter table address / 2, bits 18-16
RPTAL   = 0x25F800BE            ! and bits 15-1

! the rotation parameter table: longwords in 16.16 fixed point (the low 6 bits are ignored),
! but for the centre and the point of view, which are words
XST     = 0x00                  ! screen start: Xst, Yst, Zst
DXST    = 0x0C                  ! the start's increment per line: dXst, dYst
DX      = 0x14                  ! the increment per dot: dX, dY
MATA    = 0x1C                  ! the matrix, A B C on the first row, D E F on the second
MATB    = 0x20
MATD    = 0x28
MATE    = 0x2C
PX      = 0x34                  ! the point of view: Px, Py, Pz (words)
CX      = 0x3C                  ! the centre of rotation: Cx, Cy, Cz (words)
MX      = 0x44                  ! the translation: Mx, My
KX      = 0x4C                  ! the scale: kx, ky

start:
        bsr init_vdp2           ! display off, registers, VRAM and colour RAM cleared
        nop
        mov.l #colors,r1        ! colours 0-15: the bitmap's (bitmap pixel n is colour n) and
        mov.l #VDP2_CRAM,r2     ! the text's palette 1 (16-31)
        mov #32,r3
1:      mov.w @r1+,r0
        mov.w r0,@r2
        dt r3
        bf/s 1b
        add #2,r2
        bsr make_font
        nop
        mov.l #texts,r8
2:      mov.b @r8+,r6           ! row (0 ends the list), palette, text
        tst r6,r6
        bt 3f
        mov.b @r8+,r7
        mov.l #MAP0,r3
        bsr print_centred
        mov r8,r4
        bra 2b
        mov r4,r8
3:
        bsr draw_bitmap
        nop

        ! the parameter table's fixed part: the screen pixel (h,v) reads the bitmap at
        !   X = A (h - Cx) + B (v - Cy) + Cx + Mx,   Y = D (h - Cx) + E (v - Cy) + Cy + My
        ! with Xst = Yst = 0, dXst = 0, dYst = 1, dX = 1, dY = 0, P = C = (160,112), k = 1: the
        ! screen's centre turns around the bitmap's, (160 + 96, 112 + 16)
        mov.l #TABLE,r1
        mov r1,r2               ! (displacements reach 60 bytes: r2 points further on)
        add #PX,r2
        mov r1,r3
        add #MX,r3
        mov.l #0x10000,r0       ! 1.0
        mov.l r0,@(DXST + 4,r1) ! dYst
        mov.l r0,@(DX,r1)       ! dX
        mov.l r0,@(KX - MX,r3)  ! kx
        mov.l r0,@(KX - MX + 4,r3)      ! ky
        mov.w #160,r0
        mov.w r0,@r2            ! Px
        mov.w r0,@(CX - PX,r2)  ! Cx
        mov #112,r0
        mov.w r0,@(2,r2)        ! Py
        mov.w r0,@(CX - PX + 2,r2)      ! Cy
        mov.l #96 << 16,r0
        mov.l r0,@r3            ! Mx
        mov.l #16 << 16,r0
        mov.l r0,@(4,r3)        ! My
        bsr turn
        nop

        mov.l #TVMD,r1          ! display on: 320x224
        mov.w #0x8000,r0
        mov.w r0,@r1

main:   bsr wait_vblank
        nop
        mov.l #frame,r1
        mov.l @r1,r0
        add #1,r0
        mov.l r0,@r1
        bsr turn
        nop
        bra main
        nop

        .pool

! The matrix for the frame: angle a = frame (256 to a turn, about 4 seconds), scale
! s = 1 + sin(frame / 2) / 2. A reads s pixels of the bitmap per pixel of the screen: s > 1
! shrinks the picture.
turn:   mov.l #frame,r1
        mov.l @r1,r2
        mov.l #sine,r3
        mov r2,r0               ! s in 8.8 fixed point: 256 + sin(frame / 2) x 128
        shlr r0
        extu.b r0,r0
        add r0,r0
        mov.w @(r0,r3),r4       ! sine, 2.14 fixed point
        shar r4
        shar r4
        shar r4
        shar r4
        shar r4
        shar r4
        shar r4
        mov.w #256,r0
        add r0,r4
        mov r2,r0               ! cos a
        add #64,r0
        extu.b r0,r0
        add r0,r0
        mov.w @(r0,r3),r5
        mov r2,r0               ! sin a
        extu.b r0,r0
        add r0,r0
        mov.w @(r0,r3),r6
        muls.w r4,r5            ! s cos a: 8.8 x 2.14 = 10.22, shifted to 16.16
        sts macl,r5
        shar r5
        shar r5
        shar r5
        shar r5
        shar r5
        shar r5
        muls.w r4,r6            ! s sin a
        sts macl,r6
        shar r6
        shar r6
        shar r6
        shar r6
        shar r6
        shar r6
        mov.l #TABLE,r1
        mov.l r5,@(MATA,r1)     ! A = s cos a
        neg r6,r0
        mov.l r0,@(MATB,r1)     ! B = -s sin a
        mov.l r6,@(MATD,r1)     ! D = s sin a
        rts
        mov.l r5,@(MATE,r1)     ! E = s cos a

! The bitmap: squares of 32x32 pixels (colours 1 and 2), and "RBG0" four times as large as
! the font in the middle, with a shadow (colours 3 and 4)
draw_bitmap:
        sts.l pr,@-r15
        mov.l #BITMAP,r1
        mov #0,r3               ! y
1:      mov #0,r4               ! x, 4 pixels at a time
2:      mov r4,r0
        xor r3,r0
        shlr2 r0
        shlr2 r0
        shlr r0
        tst #1,r0
        mov.l #0x01010101,r0
        bt 3f
        add r0,r0               ! $02020202
3:      mov.l r0,@r1
        add #4,r1
        add #4,r4
        mov.w #512,r0
        cmp/ge r0,r4
        bf 2b
        add #1,r3
        mov.w #256,r0
        cmp/ge r0,r3
        bf 1b

        mov.l #BITMAP + 114*512 + 194,r8        ! the shadow, 2 pixels lower right
        bsr big_text
        mov #4,r7
        mov.l #BITMAP + 112*512 + 192,r8        ! the letters, centred on (256,128)
        bsr big_text
        mov #3,r7
        lds.l @r15+,pr
        rts
        nop

! "RBG0" at r8 in colour r7, each font pixel a 4x4 block
big_text:
        mov.l #big,r9
1:      mov.b @r9+,r0           ! the next character (0 at the end)
        tst r0,r0
        bt 6f
        add #-32,r0             ! its 8 rows
        shll2 r0
        add r0,r0
        mov.l #font,r10
        add r0,r10
        mov r8,r11              ! the top left of its first row
        mov #8,r12
2:      mov.b @r10+,r13         ! a row: 8 pixels, bit 7 on the left
        mov r11,r1
        mov #8,r2
3:      mov r13,r0
        tst #0x80,r0
        bt 5f
        mov r1,r3               ! a 4x4 block
        mov #4,r4
        mov.w #512,r5
4:      mov r7,r0
        mov.b r0,@r3
        mov.b r0,@(1,r3)
        mov.b r0,@(2,r3)
        mov.b r0,@(3,r3)
        dt r4
        bf/s 4b
        add r5,r3
5:      shll r13
        dt r2
        bf/s 3b
        add #4,r1
        mov.w #4*512,r0         ! 4 lines down
        dt r12
        bf/s 2b
        add r0,r11
        mov #32,r0              ! the next character, 32 pixels right
        bra 1b
        add r0,r8
6:      rts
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
        .long RAMCTL, 0x0303    ! banks A and B split in two (bits 9-8), and A0 read by the
                                ! rotation screen for its character data / bitmap (bits 1-0 = 3)
        .long CYCB0L, 0x04FF    ! bank B0, slots T0-T1: NBG0's pattern names and characters
        .long CYCB0U, 0xFFFF
        .long BGON, 0x0011      ! RBG0 (bit 4) and NBG0 on
        .long CHCTLB, 0x1200    ! RBG0: a 512x256 bitmap (bits 10-9) of 256 colours (14-12)
        .long PNCN0, 0x8008     ! NBG0: one-word pattern names; their cell numbers start at
                                ! 8 x 1024 (bits 4-0): the font is at 8192 x 32 = $40000
        .long MPABN0, 0x2121    ! NBG0's four planes: page 33 ($42000)
        .long MPCDN0, 0x2121
        .long ZMXIN0, 1         ! no zoom on NBG0
        .long ZMYIN0, 1
        .long RPMD, 0           ! rotation parameter A for the whole screen
        .long RPTAU, 0x0003     ! its table at $7FF00: $3FF80 in words
        .long RPTAL, 0xFF80
        .long MPOFR, 0x0000     ! RBG0's bitmap at 0 x $20000
        .long PRIR, 0x0006      ! RBG0 behind
        .long PRINA, 0x0007     ! the text in front
        .long 0

! colours 0-15: the bitmap's; 16-31: palette 1, the text (white, with a shadow)
colors: .word 0, 0x3D42, 0x2483, 0x1B9F, 0x0842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        .word 0, 0x7FFF, 0x0842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0

big:    .asciz "RBG0"

! row, palette, text
texts:  .byte 1, 1
        .asciz "ROTATION: THE VDP2 ROTATION SCREEN"
        .byte 26, 1
        .asciz "A NEW MATRIX EVERY FRAME"
        .byte 0

        .align 2
! sine, 256 steps, in 2.14 fixed point (16384 = 1.0)
sine:
        .word 0, 402, 804, 1205, 1606, 2006, 2404, 2801, 3196, 3590, 3981, 4370, 4756, 5139, 5520, 5897
        .word 6270, 6639, 7005, 7366, 7723, 8076, 8423, 8765, 9102, 9434, 9760, 10080, 10394, 10702, 11003, 11297
        .word 11585, 11866, 12140, 12406, 12665, 12916, 13160, 13395, 13623, 13842, 14053, 14256, 14449, 14635, 14811, 14978
        .word 15137, 15286, 15426, 15557, 15679, 15791, 15893, 15986, 16069, 16143, 16207, 16261, 16305, 16340, 16364, 16379
        .word 16384, 16379, 16364, 16340, 16305, 16261, 16207, 16143, 16069, 15986, 15893, 15791, 15679, 15557, 15426, 15286
        .word 15137, 14978, 14811, 14635, 14449, 14256, 14053, 13842, 13623, 13395, 13160, 12916, 12665, 12406, 12140, 11866
        .word 11585, 11297, 11003, 10702, 10394, 10080, 9760, 9434, 9102, 8765, 8423, 8076, 7723, 7366, 7005, 6639
        .word 6270, 5897, 5520, 5139, 4756, 4370, 3981, 3590, 3196, 2801, 2404, 2006, 1606, 1205, 804, 402
        .word 0, -402, -804, -1205, -1606, -2006, -2404, -2801, -3196, -3590, -3981, -4370, -4756, -5139, -5520, -5897
        .word -6270, -6639, -7005, -7366, -7723, -8076, -8423, -8765, -9102, -9434, -9760, -10080, -10394, -10702, -11003, -11297
        .word -11585, -11866, -12140, -12406, -12665, -12916, -13160, -13395, -13623, -13842, -14053, -14256, -14449, -14635, -14811, -14978
        .word -15137, -15286, -15426, -15557, -15679, -15791, -15893, -15986, -16069, -16143, -16207, -16261, -16305, -16340, -16364, -16379
        .word -16384, -16379, -16364, -16340, -16305, -16261, -16207, -16143, -16069, -15986, -15893, -15791, -15679, -15557, -15426, -15286
        .word -15137, -14978, -14811, -14635, -14449, -14256, -14053, -13842, -13623, -13395, -13160, -12916, -12665, -12406, -12140, -11866
        .word -11585, -11297, -11003, -10702, -10394, -10080, -9760, -9434, -9102, -8765, -8423, -8076, -7723, -7366, -7005, -6639
        .word -6270, -5897, -5520, -5139, -4756, -4370, -3981, -3590, -3196, -2801, -2404, -2006, -1606, -1205, -804, -402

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
