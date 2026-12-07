# DMA: the SCU copies a picture into VDP2 VRAM, and 64 colours into colour RAM every frame.
# The SH-2 draws rings into a 512x224 bitmap in work RAM; SCU DMA level 0, started by the
# program, copies all 112 KiB of it to VRAM, where NBG0 shows it as a 256-colour bitmap. Level 1
# is started by the SCU itself at every V-blank-in: it copies 64 colours from a gradient table
# into the colours the rings use, and the CPU only moves its source address along the table
# once a frame, so the colours flow through the rings. The SH-2 also has its own two-channel DMA
# controller (DMAC, $FFFFFF80); the SCU's has the advantage of the start factors.
#
#   necro -t saturn -o dma.bin examples/saturn/dma.s

        .saturn_title "NECRO DMA EXAMPLE"

PICTURE = 0x06040000            ! the picture as the CPU draws it, in high work RAM
CHARS   = VDP2_VRAM             ! bank A: the font's cells
MAP1    = VDP2_VRAM + 0x10000   ! bank A: NBG1's map (the text), page 8
BITMAP  = 0x40000               ! bank B: NBG0's bitmap, 512x256, a byte a pixel
RINGS   = 64                    ! the rings' 64 colours, cycled
BAND    = 3                     ! the dark bands under the text

! The SCU sees the bus without the SH-2's cache-through bit ($20000000): its addresses are
! physical ones.
VRAM_BUS = VDP2_VRAM - CACHE_THROUGH    ! $05E00000
CRAM_BUS = VDP2_CRAM - CACHE_THROUGH    ! $05F00000

start:
        bsr init_vdp2           ! display off, registers, VRAM and colour RAM cleared
        nop
        mov.l #VDP2_CRAM,r1     ! colours 1-3: the text, its shadow, the bands
        mov.l #0x7FFF,r0
        mov.w r0,@(2,r1)
        mov.w #0x0842,r0
        mov.w r0,@(4,r1)
        mov.w #0x2041,r0
        mov.w r0,@(6,r1)
        bsr make_font
        nop
        mov.l #texts,r8
1:      mov.b @r8+,r6           ! row (0 ends the list), palette, text
        tst r6,r6
        bt 2f
        mov.b @r8+,r7
        mov.l #MAP1,r3
        bsr print_centred
        mov r8,r4
        bra 1b
        mov r4,r8
2:
        bsr draw_picture        ! into work RAM
        nop

        ! level 0, once: the picture from work RAM to VRAM
        mov.l #D0R,r1
        mov.l #PICTURE,r0       ! D0R: read from
        mov.l r0,@r1
        mov.l #VRAM_BUS + BITMAP,r0
        mov.l r0,@(4,r1)        ! D0W: write to
        mov.l #512*224,r0
        mov.l r0,@(8,r1)        ! D0C: so many bytes
        mov.w #0x0101,r0        ! D0AD: read address +4 (bit 8), write address +2 (bits 2-0 = 1),
        mov.l r0,@(12,r1)       ! as VDP2 is on the 16-bit B-bus
        mov #7,r0               ! D0MD: started by the program (start factor 7), the
        mov.l r0,@(20,r1)       ! registers left as they are
        mov.w #0x0101,r0        ! D0EN: enable (bit 8) and start (bit 0)
        mov.l r0,@(16,r1)
        mov.l #DSTA,r1          ! wait while level 0 runs (DSTA bit 4)
3:      mov.l @r1,r0
        tst #0x10,r0
        bf 3b

        ! level 1, at every V-blank-in: 64 colours into colour RAM 64-127
        mov.l #D1R,r1
        mov.l #gradient,r0      ! D1R: moved along by the main loop
        mov.l r0,@r1
        mov.l #CRAM_BUS + RINGS*2,r0
        mov.l r0,@(4,r1)        ! D1W
        mov.w #RINGS*2,r0
        mov.l r0,@(8,r1)        ! D1C: 128 bytes
        mov.w #0x0101,r0
        mov.l r0,@(12,r1)       ! D1AD: +4 and +2, as for level 0
        mov #0,r0               ! D1MD: start factor 0, V-blank-in; the addresses not updated,
        mov.l r0,@(20,r1)       ! so that every transfer starts from D1R and D1W again
        mov.w #0x0100,r0        ! D1EN: enabled; the SCU starts it
        mov.l r0,@(16,r1)

        mov.l #IMS,r1           ! the V-blank-in interrupt unmasked in the SCU (IMS bit 0): MAME
        mov.l #0xBFFE,r0        ! starts a DMA on V-blank-in only then. The SH-2 never takes
        mov.l r0,@r1            ! the interrupt: its SR mask stays at 15, as the BIOS left it
        mov.l #TVMD,r1          ! display on: 320x224
        mov.w #0x8000,r0
        mov.w r0,@r1

main:   bsr wait_vblank         ! the SCU has just copied the colours
        nop
        mov.l #frame,r1
        mov.l @r1,r0
        add #1,r0
        mov.l r0,@r1
        shlr r0                 ! the next source: 2 colours further every 2 frames (the table
        and #31,r0              ! holds the 64 colours twice, so that 64 follow any of them).
        shll2 r0                ! The SCU reads longwords: keep the address a multiple of 4
        mov.l #gradient,r2
        add r2,r0
        mov.l #D1R,r1
        bra main
        mov.l r0,@r1

        .pool

! Rings around the centre of the screen, (160,112): colour 64 + (dx^2 + dy^2) / 128 mod 64, so
! they get thinner outwards; dark bands under the text. 320 pixels of each 512-byte line.
draw_picture:
        mov.l #PICTURE,r1
        mov #0,r3               ! y
1:      mov r1,r8
        mov r3,r6               ! dy^2
        add #-112,r6
        muls.w r6,r6
        sts macl,r6
        mov #BAND,r9            ! a band: lines 4-27 and 188-211
        mov r3,r0
        add #-4,r0
        mov #24,r2
        cmp/hs r2,r0
        bf 2f
        mov.w #188,r2
        mov r3,r0
        sub r2,r0
        mov #24,r2
        cmp/hs r2,r0
        bf 2f
        mov #0,r9               ! no band
2:      mov #0,r4               ! x
3:      mov r9,r0
        tst r0,r0
        bf 4f
        mov r4,r7               ! dx^2 + dy^2
        mov.w #-160,r0
        add r0,r7
        muls.w r7,r7
        sts macl,r7
        add r6,r7
        shll r7                 ! / 128
        shlr8 r7
        mov r7,r0
        and #63,r0
        add #RINGS,r0
4:      mov.b r0,@r8
        add #1,r8
        add #1,r4
        mov.w #320,r0
        cmp/ge r0,r4
        bf 3b
        mov.w #512,r0
        add r0,r1
        add #1,r3
        mov.w #224,r0
        cmp/ge r0,r3
        bf 1b
        rts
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
        .long CYCA0L, 0x15FF    ! bank A, slots T0-T1: NBG1's pattern names and characters
        .long CYCA0U, 0xFFFF
        .long CYCB0L, 0x44FF    ! bank B: NBG0's bitmap, two slots for 256 colours
        .long CYCB0U, 0xFFFF
        .long BGON, 0x0003      ! NBG0 and NBG1 on
        .long CHCTLA, 0x0012    ! NBG0: a 512x256 bitmap (bits 3-1) of 256 colours (6-4);
                                ! NBG1: 1x1 cells of 16 colours
        .long PNCN1, 0x8000     ! one-word pattern names
        .long MPOFN, 0x0002     ! NBG0's bitmap at 2 x $20000 = $40000
        .long MPABN1, 0x0808    ! NBG1's four planes: page 8 ($10000)
        .long MPCDN1, 0x0808
        .long ZMXIN0, 1         ! no zoom
        .long ZMYIN0, 1
        .long ZMXIN1, 1
        .long ZMYIN1, 1
        .long PRINA, 0x0706     ! the text (NBG1, 7) over the picture (NBG0, 6)
        .long 0

! row, palette, text
texts:  .byte 1, 0
        .asciz "DMA: SCU LEVEL 0 COPIED THIS PICTURE"
        .byte 2, 0
        .asciz "FROM WORK RAM TO VDP2 VRAM (112 KIB)"
        .byte 24, 0
        .asciz "LEVEL 1 COPIES 64 COLOURS TO COLOUR"
        .byte 25, 0
        .asciz "RAM AT EVERY V-BLANK: THEY FLOW"
        .byte 0

        .align 2
! 64 colours of a smooth cycle through the hues, twice
gradient:
        .word 0x0BB0, 0x0791, 0x0773, 0x0354, 0x0335, 0x0317, 0x02D8, 0x02B9, 0x069A, 0x065B, 0x0A3C, 0x09FD, 0x0DBE, 0x119E, 0x157F, 0x193F
        .word 0x211F, 0x24DF, 0x2CBF, 0x309E, 0x347E, 0x3C5D, 0x445C, 0x483B, 0x503A, 0x5419, 0x5818, 0x6017, 0x6415, 0x6814, 0x6C33, 0x7031
        .word 0x7450, 0x786E, 0x788C, 0x7CAB, 0x7CCA, 0x7CE8, 0x7D27, 0x7D46, 0x7965, 0x79A4, 0x75C3, 0x7602, 0x7241, 0x6E61, 0x6A80, 0x66C0
        .word 0x5EE0, 0x5B20, 0x5340, 0x4F61, 0x4B81, 0x43A2, 0x3BA3, 0x37C4, 0x2FC5, 0x2BE6, 0x27E7, 0x1FE8, 0x1BEA, 0x17EB, 0x13CC, 0x0FCE
        .word 0x0BB0, 0x0791, 0x0773, 0x0354, 0x0335, 0x0317, 0x02D8, 0x02B9, 0x069A, 0x065B, 0x0A3C, 0x09FD, 0x0DBE, 0x119E, 0x157F, 0x193F
        .word 0x211F, 0x24DF, 0x2CBF, 0x309E, 0x347E, 0x3C5D, 0x445C, 0x483B, 0x503A, 0x5419, 0x5818, 0x6017, 0x6415, 0x6814, 0x6C33, 0x7031
        .word 0x7450, 0x786E, 0x788C, 0x7CAB, 0x7CCA, 0x7CE8, 0x7D27, 0x7D46, 0x7965, 0x79A4, 0x75C3, 0x7602, 0x7241, 0x6E61, 0x6A80, 0x66C0
        .word 0x5EE0, 0x5B20, 0x5340, 0x4F61, 0x4B81, 0x43A2, 0x3BA3, 0x37C4, 0x2FC5, 0x2BE6, 0x27E7, 0x1FE8, 0x1BEA, 0x17EB, 0x13CC, 0x0FCE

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
