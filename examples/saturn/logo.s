# The necroassembler logo for the Sega Saturn: the master SH-2 alone, with the VDP2 and the
# SCSP.
#
#   necro -t saturn examples/saturn/logo.s -o logo.bin
#   mame saturn -cart logo.bin        (with the stand-in BIOS, tests/emulator/support/saturn_bios.s)
#
# The skull-shaped chip of the logo is drawn eight times larger over a plasma in a 512x256
# bitmap of 256 colours (NBG0). The scroller is a second bitmap (NBG1, 1024x256) that only
# holds the text: the VDP2 moves it with its scroll registers, two pixels a frame, bobbing up
# and down, and the next letters are drawn just past the right edge before they show. Everything
# else that moves is done by rewriting the colour RAM in every vertical blank, as in the
# MS-DOS version: the plasma cycles through 64 colours, a light sweeps across the face (every
# diagonal band of it has its own colour), the eyes and their glow pulse, and the title's and
# the scroller's gradients roll.
#
# The music is the song of the other demos, on the SCSP. The 68000 stays off: the SH-2 writes
# four waveforms into the sound RAM and plays six slots itself, frame by frame: a saw bass, a
# square arpeggio, a triangle lead with vibrato, a sine kick that falls in pitch, and noise for
# the snare and the hi-hat.

        .saturn_title "NECROASSEMBLER LOGO DEMO"
        .saturn_product "NECRO-0001"

LOGO_X  = 88                    ! 18x14 cells of 8x8 pixels
LOGO_Y  = 16
LOGO_W  = 18*8
LOGO_H  = 14*8
TITLE_Y = 140
SUB_Y   = 162
BAND_Y  = 180                   ! the scroller: a line, 26 rows, a line
BAND_H  = 28
TEXT_Y  = 186
PITCH   = 512                   ! bytes per line of NBG0
PITCH1  = 1024                  ! and of NBG1
NBG0    = VDP2_VRAM             ! VRAM bank A
NBG1    = VDP2_VRAM + 0x40000   ! bank B
FRAMES_PER_STEP = 7             ! a 16th note: 129 BPM at 60 Hz

! colours
C_HOLE   = 1
C_SHADOW = 2
C_PIN    = 3
C_SIDE   = 4
C_EYE    = 5
C_GLOW   = 6                    ! 8 colours, brightest first
C_BLACK  = 14
C_TEXT   = 15
C_FACE   = 16                   ! 32 diagonal bands
C_TITLE  = 48                   ! 16 rows
C_PLASMA = 64                   ! 64 colours
C_BAND   = 128
C_LINE   = 129
C_SCROLL = 130                  ! 16 rows

start:
        ! the VDP2, display off
        mov.l #vdp2_setup,r1
1:      mov.l @r1+,r2           ! a register, 0 at the end
        tst r2,r2
        bt 2f
        mov.l @r1+,r0
        bra 1b
        mov.w r0,@r2
2:
        ! clear the VRAM
        mov.l #VDP2_VRAM,r1
        mov.l #0x80000/4,r2
        mov #0,r0
3:      mov.l r0,@r1
        dt r2
        bf/s 3b
        add #4,r1

        ! colours 0-15, the band
        mov.l #fixed_colors,r1
        mov.l #VDP2_CRAM,r2
        mov #16,r3
4:      mov.w @r1+,r0
        mov.w r0,@r2
        dt r3
        bf/s 4b
        add #2,r2
        mov.l #band_colors,r1
        mov.l #VDP2_CRAM + C_BAND*2,r2
        mov.w @r1+,r0
        mov.w r0,@r2
        mov.w @r1,r0
        mov.w r0,@(2,r2)
        bsr animate_palette
        nop

        bsr draw_plasma
        nop
        mov.l #NBG0 + (LOGO_Y+6)*PITCH + LOGO_X+6,r4
        bsr draw_logo
        mov #C_SHADOW,r5
        mov.l #NBG0 + LOGO_Y*PITCH + LOGO_X,r4
        bsr draw_logo
        mov #0,r5
        mov.l #title,r4
        mov.l #NBG0 + TITLE_Y*PITCH + (320 - 14*16)/2,r5
        bsr draw_big
        nop
        mov.l #subtitle,r4
        mov.l #NBG0 + SUB_Y*PITCH + (320 - 27*8)/2,r5
        bsr draw_small
        nop
        bsr draw_band
        nop
        bsr scroll
        nop
        bsr init_sound
        nop

        mov.l #TVMD,r1          ! display on: 320x224 (with the display off, VBLANK always reads 1)
        mov.w #0x8000,r0
        mov.w r0,@r1

main:   bsr wait_vblank
        nop
        bsr animate_palette
        nop
        bsr scroll
        nop
        bsr music
        nop
        mov.l #frame,r1
        mov.l @r1,r0
        add #1,r0
        bra main
        mov.l r0,@r1

        .pool

! waits for the start of the next vertical blank
wait_vblank:
        mov.l #TVSTAT,r1
1:      mov.w @r1,r0            ! the end of the current one
        tst #8,r0
        bf 1b
2:      mov.w @r1,r0
        tst #8,r0
        bt 2b
        rts
        nop

        .pool

animate_palette:
        mov.l #frame,r1
        mov.l @r1,r8

        ! the plasma: colour i is gradient entry i + frame/2
        mov.l #plasma_colors,r1
        mov.l #VDP2_CRAM + C_PLASMA*2,r2
        mov r8,r3
        shlr r3
        mov #64,r4
1:      mov r3,r0
        and #63,r0
        add r0,r0
        mov.w @(r0,r1),r0
        mov.w r0,@r2
        add #2,r2
        dt r4
        bf/s 1b
        add #1,r3

        ! the title: 16 rows of a 32-colour gradient, rolling
        mov.l #title_colors,r1
        mov.l #VDP2_CRAM + C_TITLE*2,r2
        mov r8,r3
        shlr2 r3
        mov #16,r4
2:      mov r3,r0
        and #31,r0
        add r0,r0
        mov.w @(r0,r1),r0
        mov.w r0,@r2
        add #2,r2
        dt r4
        bf/s 2b
        add #1,r3

        ! the scroller: the same gradient, the other way round
        mov.l #VDP2_CRAM + C_SCROLL*2,r2
        mov r8,r3
        shlr r3
        neg r3,r3
        mov #16,r4
3:      mov r3,r0
        and #31,r0
        add r0,r0
        mov.w @(r0,r1),r0
        mov.w r0,@r2
        add #2,r2
        dt r4
        bf/s 3b
        add #1,r3

        ! the face: band S is lit, its neighbours less
        mov.l #face_colors,r1
        mov.l #VDP2_CRAM + C_FACE*2,r2
        mov r8,r3
        shlr r3
        mov #127,r0
        and r0,r3
        add #-24,r3             ! S: off the face most of the time
        mov #0,r4
4:      mov r4,r5
        sub r3,r5
        cmp/pz r5
        bt 5f
        neg r5,r5
5:      mov #3,r0
        cmp/hs r0,r5
        bf 6f
        mov #3,r5               ! unlit
6:      mov r5,r0
        add r0,r0
        mov.w @(r0,r1),r0
        mov.w r0,@r2
        add #2,r2
        add #1,r4
        mov #32,r0
        cmp/ge r0,r4
        bf 4b

        ! the eyes: brightness K (VGA levels) pulses between 29 and 59, the glow fades out
        ! from it
        mov r8,r0
        add r0,r0
        add r8,r0
        extu.b r0,r0
        mov.l #sine,r1
        mov.b @(r0,r1),r3
        shar r3
        add #44,r3              ! K
        mov.l #VDP2_CRAM + C_EYE*2,r2
        mov r3,r0               ! #7DFF4F: (K/2, K, K/4), halved for 5 bits
        shlr2 r0
        mov r3,r5
        shlr r5
        shll2 r5
        shll2 r5
        shll r5
        or r5,r0
        mov r3,r5
        shlr2 r5
        shlr r5
        shll8 r5
        shll2 r5
        or r5,r0
        mov.w r0,@r2
        add #2,r2
        mov #7,r4               ! G = K * c / 8 for c = 7..0: (G/4, G, G/4), halved
7:      mov r3,r5
        mulu.w r4,r5
        sts macl,r5
        shlr2 r5
        shlr r5
        mov r5,r0
        shlr2 r0
        shlr r0
        mov r5,r6
        shlr r6
        shll2 r6
        shll2 r6
        shll r6
        or r6,r0
        mov r5,r6
        shlr2 r6
        shlr r6
        shll8 r6
        shll2 r6
        or r6,r0
        mov.w r0,@r2
        add #2,r2
        add #-1,r4
        cmp/pz r4
        bt 7b
        rts
        nop

        .pool

! the sum of four sines: along x, along y, along the diagonal and around the centre
draw_plasma:
        mov.l #sine,r1
        mov.l #NBG0,r2
        mov #0,r3               ! y
        mov.w #320,r10
        mov.w #PITCH,r11
        mov.w #224,r12
1:      mov r3,r0               ! sine(3y)
        add r0,r0
        add r3,r0
        extu.b r0,r0
        mov.b @(r0,r1),r5
        mov r3,r6               ! (y - 112)^2
        add #-112,r6
        muls.w r6,r6
        sts macl,r6
        mov #0,r4               ! x
        mov r2,r8
2:      mov r4,r7               ! sine of the distance from the centre, squared, / 64
        add #-128,r7
        add #-32,r7
        muls.w r7,r7
        sts macl,r0
        add r6,r0
        shlr2 r0
        shlr2 r0
        shlr2 r0
        extu.b r0,r0
        mov.b @(r0,r1),r9
        add r5,r9
        mov r4,r0               ! sine(2x)
        add r0,r0
        extu.b r0,r0
        mov.b @(r0,r1),r0
        add r0,r9
        mov r4,r0               ! sine(x + y)
        add r3,r0
        extu.b r0,r0
        mov.b @(r0,r1),r0
        add r0,r9
        shar r9
        mov #63,r0
        and r0,r9
        add #C_PLASMA,r9
        mov.b r9,@r8
        add #1,r8
        add #1,r4
        cmp/ge r10,r4
        bf 2b
        add r11,r2
        add #1,r3
        cmp/ge r12,r3
        bf 1b
        rts
        nop

        .pool

! r4 = top left; r5 = 0 for the logo, or one colour for all of it (the shadow)
draw_logo:
        sts.l pr,@-r15
        mov.l #logo,r9
        mov.w #LOGO_W,r10
        mov.w #PITCH,r11
        mov #0,r3               ! y
1:      mov r4,r8
        mov #0,r2               ! x
2:      mov r3,r0               ! the cell
        shlr2 r0
        shlr r0
        mov #18,r1
        mulu.w r0,r1
        sts macl,r0
        mov r2,r1
        shlr2 r1
        shlr r1
        add r1,r0
        mov.b @(r0,r9),r0
        cmp/eq #'.',r0
        bt 3f
        tst r5,r5
        bf/s 4f
        mov r5,r1
        bsr logo_color
        nop
4:      mov.b r1,@r8
3:      add #1,r8
        add #1,r2
        cmp/ge r10,r2
        bf 2b
        add r11,r4
        add #1,r3
        mov #LOGO_H,r0
        cmp/ge r0,r3
        bf 1b
        lds.l @r15+,pr
        rts
        nop

! r0 = cell, r2 = x, r3 = y in the logo -> r1 = colour
logo_color:
        cmp/eq #'d',r0          ! the face: its diagonal band
        bf 1f
        mov r2,r1
        add r3,r1
        shlr2 r1
        shlr r1
        rts
        add #C_FACE,r1
1:      cmp/eq #'c',r0
        bf 2f
        rts
        mov #C_SIDE,r1
2:      cmp/eq #'b',r0
        bf 3f
        rts
        mov #C_PIN,r1
3:      cmp/eq #'a',r0
        bf 4f
        rts
        mov #C_EYE,r1
4:      cmp/eq #'k',r0
        bf 5f
        rts
        mov #C_HOLE,r1
5:      ! an eye socket, 32x32 pixels with the eye in the middle: the glow colour depends on
        ! the distance from the eye
        mov r2,r6
        add #-32,r6
        mov #72,r0
        cmp/hs r0,r2
        bf 6f
        add #-48,r6
6:      add r6,r6               ! |2x - 31|
        add #-31,r6
        cmp/pz r6
        bt 7f
        neg r6,r6
7:      mov r3,r7               ! |2y - 31|
        add #-40,r7
        add r7,r7
        add #-31,r7
        cmp/pz r7
        bt 8f
        neg r7,r7
8:      cmp/hs r6,r7
        bt 9f
        mov r6,r7
9:      add #-15,r7             ! the eye covers 0..15
        shlr r7
        add #-1,r7
        mov #7,r0
        cmp/hi r0,r7
        bf 10f
        mov #7,r7
10:     mov r7,r1
        rts
        add #C_GLOW,r1

        .pool

! r0 = character -> r6 = its 8 rows
get_glyph:
        mov #'a',r6             ! lower case as upper case
        cmp/ge r6,r0
        bf 1f
        add #-32,r0
1:      add #-32,r0
        mov #58,r6              ! the font has 32..90
        cmp/hi r6,r0
        bf 2f
        mov #0,r0
2:      shll2 r0
        add r0,r0
        mov.l #font,r6
        rts
        add r0,r6

! r4 = string, r5 = top left: twice the size, with a shadow
draw_big:
        sts.l pr,@-r15
1:      mov.b @r4+,r0
        tst r0,r0
        bt 2f
        bsr get_glyph
        nop
        mov.w #2*PITCH+2,r8
        add r5,r8
        bsr big_glyph
        mov #C_BLACK,r7
        mov r5,r8
        bsr big_glyph
        mov #0,r7
        bra 1b
        add #16,r5
2:      lds.l @r15+,pr
        rts
        nop

! the glyph r6 at r8, 16x16 in colour r7; colour 0 is the title gradient
big_glyph:
        mov #0,r9
        mov.w #PITCH,r11
1:      mov r9,r0
        mov.b @(r0,r6),r10
        mov r8,r12
        mov #8,r13
2:      mov r10,r0
        tst #0x80,r0
        bt 4f
        mov r7,r1
        tst r1,r1
        bf 3f
        mov r9,r1
        add r1,r1
        add #C_TITLE,r1
3:      mov r1,r0
        mov.b r0,@r12
        mov.b r0,@(1,r12)
        mov r12,r2
        add r11,r2
        tst r7,r7
        bf 5f
        add #1,r0
5:      mov.b r0,@r2
        mov.b r0,@(1,r2)
4:      shll r10
        dt r13
        bf/s 2b
        add #2,r12
        add r11,r8
        add r11,r8
        add #1,r9
        mov #8,r0
        cmp/ge r0,r9
        bf 1b
        rts
        nop

! r4 = string, r5 = top left: 8x8, with a shadow
draw_small:
        sts.l pr,@-r15
1:      mov.b @r4+,r0
        tst r0,r0
        bt 2f
        bsr get_glyph
        nop
        mov.w #PITCH+1,r8
        add r5,r8
        bsr small_glyph
        mov #C_BLACK,r7
        mov r5,r8
        bsr small_glyph
        mov #C_TEXT,r7
        bra 1b
        add #8,r5
2:      lds.l @r15+,pr
        rts
        nop

! the glyph r6 at r8 in colour r7
small_glyph:
        mov r6,r2
        mov #8,r9
        mov.w #PITCH,r11
1:      mov.b @r2+,r10
        mov r8,r12
        mov #8,r13
2:      mov r10,r0
        tst #0x80,r0
        bt 3f
        mov r7,r0
        mov.b r0,@r12
3:      shll r10
        dt r13
        bf/s 2b
        add #1,r12
        dt r9
        bf/s 1b
        add r11,r8
        rts
        nop

        .pool

! the scroller's band in NBG0: a line, the background, a line
draw_band:
        mov.l #NBG0 + BAND_Y*PITCH,r1
        mov #BAND_H,r2
        mov.w #320,r4
        mov.w #PITCH,r5
1:      mov r2,r0
        cmp/eq #BAND_H,r0
        bt 2f
        cmp/eq #1,r0
        bt 2f
        bra 3f
        mov #C_BAND,r6
2:      mov #C_LINE,r6
3:      mov r1,r7
        mov r4,r3
4:      mov.b r6,@r7
        dt r3
        bf/s 4b
        add #1,r7
        add r5,r1
        dt r2
        bf 1b
        rts
        nop

! moves the scroller 2 pixels left, bobs it, and draws the letters about to come in
scroll:
        sts.l pr,@-r15
        mov.l #scroll_x,r1
        mov.l @r1,r0
        add #2,r0
        mov.l r0,@r1
        mov.w #1023,r2
        and r2,r0
        mov.l #SCXIN1,r2
        mov.w r0,@r2
        mov.l #frame,r1         ! up and down by 3 pixels
        mov.l @r1,r0
        shll2 r0
        extu.b r0,r0
        mov.l #sine,r1
        mov.b @(r0,r1),r0
        shar r0
        shar r0
        shar r0
        mov.l #SCYIN1,r2
        mov.w r0,@r2
1:      mov.l #scroll_x,r1      ! letters up to 32 pixels past the right edge
        mov.l @r1,r2
        mov.w #320+32,r0
        add r0,r2
        mov.l #next_x,r1
        mov.l @r1,r5
        cmp/ge r2,r5
        bt 3f
        mov r5,r0
        add #16,r0
        mov.l r0,@r1
        mov.w #1023,r0          ! the bitmap wraps around
        and r0,r5
        mov.l #message_at,r1
        mov.l @r1,r3
        mov.b @r3+,r0
        tst r0,r0
        bf 2f
        mov.l #message,r3
        mov.b @r3+,r0
2:      mov.l r3,@r1
        bsr scroll_char
        nop
        bra 1b
        nop
3:      lds.l @r15+,pr
        rts
        nop

! the character r0 in NBG1 at x = r5, 16x16, every row in its own colour
scroll_char:
        sts.l pr,@-r15
        bsr get_glyph
        nop
        mov.l #NBG1 + TEXT_Y*PITCH1,r8
        add r5,r8
        mov #0,r9
        mov.w #PITCH1,r11
        mov.w #C_SCROLL,r14
1:      mov r9,r0
        mov.b @(r0,r6),r10
        mov r8,r12
        mov #8,r13
2:      mov #0,r1               ! 0: transparent
        mov r10,r0
        tst #0x80,r0
        bt 3f
        mov r9,r1
        add r1,r1
        add r14,r1
3:      mov r1,r0
        mov.b r0,@r12
        mov.b r0,@(1,r12)
        mov r12,r2
        add r11,r2
        tst r0,r0
        bt 4f
        add #1,r0
4:      mov.b r0,@r2
        mov.b r0,@(1,r2)
        shll r10
        dt r13
        bf/s 2b
        add #2,r12
        add r11,r8
        add r11,r8
        add #1,r9
        mov #8,r0
        cmp/ge r0,r9
        bf 1b
        lds.l @r15+,pr
        rts
        nop

        .pool

! four 64-sample waveforms in the sound RAM, then the six slots
init_sound:
        mov.l #SOUND_RAM,r1
        mov #64,r2              ! saw
        mov.w #-0x4000,r3
        mov.w #0x200,r4
1:      mov.w r3,@r1
        add #2,r1
        dt r2
        bf/s 1b
        add r4,r3
        mov #64,r2              ! square
        mov.w #0x3000,r3
2:      mov r2,r0
        cmp/eq #32,r0
        bf 3f
        neg r3,r3
3:      mov.w r3,@r1
        dt r2
        bf/s 2b
        add #2,r1
        mov #64,r2              ! triangle
        mov.w #-0x4000,r3
        mov.w #0x400,r4
4:      mov r2,r0
        cmp/eq #32,r0
        bf 5f
        neg r4,r4
5:      mov.w r3,@r1
        add r4,r3
        dt r2
        bf/s 4b
        add #2,r1
        mov.l #sine,r5          ! sine
        mov #0,r2
6:      mov r2,r0
        shll2 r0
        mov.b @(r0,r5),r3
        shll8 r3
        add r3,r3
        mov.w r3,@r1
        add #2,r1
        add #1,r2
        mov #64,r0
        cmp/ge r0,r2
        bf 6b

        mov.l #SCSP_CONTROL,r1  ! master volume
        mov #14,r0
        mov.w r0,@r1
        mov.l #instruments,r1   ! the slots' registers $00-$16
        mov.l #SCSP,r2
        mov #6,r3
7:      mov #12,r4
        mov r2,r5
8:      mov.w @r1+,r0
        mov.w r0,@r5
        dt r4
        bf/s 8b
        add #2,r5
        dt r3
        bf/s 7b
        add #32,r2
        rts
        nop

! One frame of the song. A step (a 16th note) lasts 7 frames: on its first frame the slots
! with a new note are keyed off and given their pitch, on the second they are keyed on, and
! each one is keyed off again when its length runs out.
music:
        sts.l pr,@-r15
        mov.l #tick,r1
        mov.l @r1,r8
        tst r8,r8
        bf 5f
        mov.l #step,r1          ! bass, arpeggio and lead: slots 0-2
        mov.l @r1,r9
        mov.l #song,r10
        mov #0,r11
1:      mov r11,r0
        shll2 r0
        shll2 r0
        shll2 r0
        add r9,r0
        mov.b @(r0,r10),r0
        extu.b r0,r0
        tst r0,r0
        bt 2f
        mov r11,r4
        bsr set_pitch
        nop
        bsr key_off
        nop
        mov.l #pending,r1
        add r11,r1
        mov #1,r0
        mov.b r0,@r1
2:      add #1,r11
        mov #3,r0
        cmp/ge r0,r11
        bf 1b
        mov.w #3*64,r0          ! the drums: kick, snare, hi-hat in slots 3-5
        add r9,r0
        mov.b @(r0,r10),r12
        mov #3,r11
        mov #1,r13
3:      mov r12,r0
        and r13,r0
        tst r0,r0
        bt 4f
        mov r11,r4
        bsr key_off
        nop
        mov.l #pending,r1
        add r11,r1
        mov #1,r0
        mov.b r0,@r1
4:      add r13,r13
        add #1,r11
        mov #6,r0
        cmp/ge r0,r11
        bf 3b
        bra 8f
        nop

5:      mov r8,r0               ! the second frame: key on
        cmp/eq #1,r0
        bf 8f
        mov #0,r11
6:      mov.l #pending,r1
        add r11,r1
        mov.b @r1,r0
        tst r0,r0
        bt 7f
        mov #0,r0
        mov.b r0,@r1
        mov r11,r4
        bsr key_on
        nop
        mov.l #lengths,r1
        mov r11,r0
        mov.b @(r0,r1),r2
        mov.l #timers,r1
        add r11,r1
        mov.b r2,@r1
7:      add #1,r11
        mov #6,r0
        cmp/ge r0,r11
        bf 6b

8:      mov #0,r11              ! lengths
9:      mov.l #timers,r1
        add r11,r1
        mov.b @r1,r0
        tst r0,r0
        bt 10f
        add #-1,r0
        mov.b r0,@r1
        tst r0,r0
        bf 10f
        mov r11,r4
        bsr key_off
        nop
10:     add #1,r11
        mov #6,r0
        cmp/ge r0,r11
        bf 9b
        mov.l #timers+3,r1      ! the kick falls in pitch while it sounds
        mov.b @r1,r0
        tst r0,r0
        bt 11f
        mov.l #kick_sweep,r1
        mov r8,r0
        mov.b @(r0,r1),r0
        mov #3,r4
        bsr set_pitch
        nop

11:     add #1,r8               ! the next frame
        mov r8,r0
        cmp/eq #FRAMES_PER_STEP,r0
        bf 12f
        mov #0,r8
        mov.l #step,r1
        mov.l @r1,r0
        add #1,r0
        and #63,r0
        mov.l r0,@r1
12:     mov.l #tick,r1
        mov.l r8,@r1
        lds.l @r15+,pr
        rts
        nop

! r4 = slot, r0 = MIDI note
set_pitch:
        add r0,r0
        mov.l #pitches,r1
        mov.w @(r0,r1),r2
        mov.l #SCSP + 0x10,r1
        mov r4,r0
        shll2 r0
        shll2 r0
        shll r0
        rts
        mov.w r2,@(r0,r1)

! r4 = slot: key on or off (KYONEX applies every slot's KYONB)
key_on: mov.w #0x1800,r3
        bra 1f
        nop
key_off:
        mov.w #0x1000,r3
1:      mov.l #instruments,r1
        mov r4,r0
        mov #24,r2
        mulu.w r2,r0
        sts macl,r0
        mov.w @(r0,r1),r2
        or r3,r2
        mov.l #SCSP,r1
        mov r4,r0
        shll2 r0
        shll2 r0
        shll r0
        rts
        mov.w r2,@(r0,r1)

        .pool

! ------------------------------------------------------------------------------- data

        .align 2
frame:      .long 0
tick:       .long 0
step:       .long 0
scroll_x:   .long 0
next_x:     .long 0
message_at: .long message
timers:     .byte 0, 0, 0, 0, 0, 0
pending:    .byte 0, 0, 0, 0, 0, 0
lengths:    .byte 10, 5, 13, 5, 3, 2        ! in frames
kick_sweep: .byte 0, 45, 38, 33, 29, 26, 24 ! by frame of the step

        .align 2
! (register, value) pairs, 0 at the end
vdp2_setup:
        .long TVMD, 0                   ! display off
        .long RAMCTL, 0                 ! colour RAM mode 0: 1024 colours of 15 bits
        .long CYCA0L, 0x44FF            ! VRAM accesses: NBG0's bitmap in bank A,
        .long CYCA0U, 0xFFFF
        .long CYCB0L, 0x55FF            ! NBG1's in bank B
        .long CYCB0U, 0xFFFF
        .long CYCA1L, 0xFFFF
        .long CYCA1U, 0xFFFF
        .long CYCB1L, 0xFFFF
        .long CYCB1U, 0xFFFF
        .long BGON, 0x0103              ! NBG0 (colour 0 opaque) and NBG1
        .long CHCTLA, 0x1A12            ! both 256-colour bitmaps: 512x256 and 1024x256
        .long CHCTLB, 0
        .long BMPNA, 0
        .long MPOFN, 0x0020             ! NBG0 at 0, NBG1 at $40000
        .long PRINA, 0x0706             ! NBG1 in front
        .long PRINB, 0
        .long PRIR, 0
        .long PRISA, 0                  ! no sprites
        .long PRISB, 0
        .long PRISC, 0
        .long PRISD, 0
        .long SPCTL, 0
        .long CRAOFA, 0
        .long CCCTL, 0
        .long LNCLEN, 0
        .long SFSEL, 0
        .long MZCTL, 0
        .long EXTEN, 0
        .long ZMCTL, 0
        .long SCRCTL, 0
        .long WCTLA, 0
        .long WCTLB, 0
        .long CLOFEN, 0
        .long SCXIN0, 0
        .long SCXDN0, 0
        .long SCYIN0, 0
        .long SCYDN0, 0
        .long ZMXIN0, 1                 ! zoom 1.0
        .long ZMXDN0, 0
        .long ZMYIN0, 1
        .long ZMYDN0, 0
        .long SCXIN1, 0
        .long SCXDN1, 0
        .long SCYIN1, 0
        .long SCYDN1, 0
        .long ZMXIN1, 1
        .long ZMXDN1, 0
        .long ZMYIN1, 1
        .long ZMYDN1, 0
        .long BKTAU, 0x0003             ! the back colour: the last word of the VRAM (0)
        .long BKTAL, 0xFFFF
        .long 0

! the SCSP slots' registers $00-$16. Register 0: the loop mode (normal), the source (noise
! for the drums) and the waveform's address; then its loop (64 samples), the envelope (instant
! attack, a release rate per instrument, no key rate scaling), the attenuation, the pitch
! (set when playing), the vibrato and the direct output level and pan.
SAW      = 0x000
SQUARE   = 0x080
TRIANGLE = 0x100
SINE     = 0x180
LOOP     = 0x0020
NOISE    = 0x0080
instruments:
        .word LOOP, SAW, 0, 64, 0x001F, 0x3C00|22, 0x18, 0, 0, 0, 0, 0xE000          ! bass
        .word LOOP, SQUARE, 0, 64, 0x001F, 0x3C00|24, 0x48, 0, 0, 0, 0, 0xE000|0x0600 ! arpeggio
        .word LOOP, TRIANGLE, 0, 64, 0x001F, 0x3C00|19, 0x08, 0, 0, 0x4A40, 0, 0xE000|0x1600 ! lead
        .word LOOP, SINE, 0, 64, 0x001F, 0x3C00|26, 0x14, 0, 0, 0, 0, 0xE000          ! kick
        .word LOOP|NOISE, 0, 0, 64, 0x001F, 0x3C00|24, 0x30, 0, 0, 0, 0, 0xE000       ! snare
        .word LOOP|NOISE, 0, 0, 64, 0x001F, 0x3C00|29, 0x50, 0, 0, 0, 0, 0xE000       ! hi-hat

title:    .asciz "NECROASSEMBLER"
subtitle: .asciz "SATURN / SH-2 / VDP2 / SCSP"
message:  .ascii "          NECROASSEMBLER ... a single assembler for the 6502, 65816, SPC700, Z80, "
          .ascii "Game Boy, 68000, ARM, MIPS, PowerPC, 8086 and now the SH-2 ... this cartridge was "
          .ascii "built with 'necro -t saturn' ... the picture is a VDP2 bitmap: the plasma, the light "
          .ascii "on the skull and the glowing eyes are colour RAM tricks, and this scroller is a "
          .ascii "second bitmap moved by the VDP2's scroll registers ... the music is the SCSP, "
          .asciz "played by the SH-2 alone, with the 68000 asleep ...          "

! the logo, from web/logo.svg: d face, c its shaded side, b pins, e eye sockets, a eyes,
! k holes
logo:   .ascii "......dddddd......"
        .ascii "....dddddddddd...."
        .ascii "...dddddddddddd..."
        .ascii "bbdddddddddddddcbb"
        .ascii "..dddddddddddddc.."
        .ascii "bbddeeeeddeeeedcbb"
        .ascii "..ddeaaeddeaaedc.."
        .ascii "bbddeaaeddeaaedcbb"
        .ascii "..ddeeeeddeeeedc.."
        .ascii "bbddddddkkdddddcbb"
        .ascii "...dddddkkddddc..."
        .ascii "....dddddddddc...."
        .ascii "....dkdkddkdkd...."
        .ascii "....dddddddddd...."

! the song (from examples/psx/cube.s), a 16th note per byte, 0: nothing new
E1 = 28
F1 = 29
G1 = 31
A1 = 33
C2 = 36
F2 = 41
G2 = 43
A2 = 45
C3 = 48
C4 = 60
E4 = 64
F4 = 65
G4 = 67
A4 = 69
B4 = 71
C5 = 72
D5 = 74
E5 = 76
F5 = 77
G5 = 79
A5 = 81
B5 = 83
C6 = 84
K = 1                           ! kick
X = 2                           ! snare
O = 4                           ! hi-hat

song:   ! bass
        .byte A1,0,A2,0, A1,0,A2,0, A1,0,A2,0, A1,0,A2,0
        .byte F1,0,F2,0, F1,0,F2,0, F1,0,F2,0, F1,0,F2,0
        .byte C2,0,C3,0, C2,0,C3,0, C2,0,C3,0, C2,0,C3,0
        .byte G1,0,G2,0, G1,0,G2,0, G1,0,G2,0, G1,0,G2,0
        ! arpeggio
        .byte A4,C5,E5,A5, A4,C5,E5,A5, A4,C5,E5,A5, A4,C5,E5,A5
        .byte F4,A4,C5,F5, F4,A4,C5,F5, F4,A4,C5,F5, F4,A4,C5,F5
        .byte C4,E4,G4,C5, C4,E4,G4,C5, C4,E4,G4,C5, C4,E4,G4,C5
        .byte G4,B4,D5,G5, G4,B4,D5,G5, G4,B4,D5,G5, G4,B4,D5,G5
        ! lead
        .byte E5,0,0,0, A5,0,0,0, G5,0,E5,0, D5,0,C5,0
        .byte C5,0,0,0, F5,0,0,0, E5,0,0,0, C5,0,A4,0
        .byte C5,0,0,0, E5,0,0,0, G5,0,E5,0, C6,0,0,0
        .byte B5,0,0,0, G5,0,0,0, D5,0,0,0, B4,0,D5,0
        ! drums
        .byte K,0,O,0, X,0,O,0, K,0,O,0, X,0,O,0
        .byte K,0,O,0, X,0,O,0, K,0,O,0, X,0,O,0
        .byte K,0,O,0, X,0,O,0, K,0,O,0, X,0,O,0
        .byte K,0,O,0, X,0,O,0, K,0,K|O,0, X,0,X,X

! generated: the sine table, the colours (from the MS-DOS version's VGA values), the SCSP
! pitches and the font
        .align 2
! sine, amplitude 31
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
! the plasma and title gradients
plasma_colors:
        .word 0x1CA3, 0x1CC3, 0x1CC3, 0x1CE3, 0x1CE3, 0x1CE3, 0x1D02, 0x1D02, 0x1D02, 0x1D22, 0x1D22, 0x1D22
        .word 0x1922, 0x1941, 0x1941, 0x1941, 0x1541, 0x1541, 0x1541, 0x1141, 0x1121, 0x1120, 0x1120, 0x0D20
        .word 0x0D00, 0x0D00, 0x0D00, 0x08E0, 0x08E0, 0x08E0, 0x08C0, 0x08C0, 0x04A0, 0x04A1, 0x0481, 0x0481
        .word 0x0481, 0x0461, 0x0461, 0x0441, 0x0841, 0x0842, 0x0842, 0x0822, 0x0822, 0x0822, 0x0C22, 0x0C22
        .word 0x0C23, 0x0C23, 0x1023, 0x1023, 0x1023, 0x1423, 0x1443, 0x1443, 0x1443, 0x1843, 0x1863, 0x1863
        .word 0x1883, 0x1C83, 0x1C83, 0x1CA3
title_colors:
        .word 0x27EF, 0x2BF1, 0x2FF2, 0x33F4, 0x3BF5, 0x3FF7, 0x43F8, 0x47FA, 0x4BFB, 0x4FFD, 0x53FE, 0x57FF
        .word 0x57FC, 0x57DA, 0x5BD8, 0x5BB6, 0x5BB4, 0x5F92, 0x5F70, 0x5F6E, 0x5F4C, 0x6349, 0x5F49, 0x576A
        .word 0x536A, 0x4F8B, 0x478C, 0x43AC, 0x3FAD, 0x37CD, 0x33CE, 0x2FEF
! colours 0-15, then the band and its lines
fixed_colors:
        .word 0x0842, 0x0020, 0x0000, 0x4231, 0x4ED7, 0x0000, 0x0000, 0x0000
        .word 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x679D
band_colors:
        .word 0x0861, 0x27EF
! the face, lit, one and two bands away, unlit
face_colors:
        .word 0x7FFF, 0x7BFF, 0x6FDF, 0x679D
! SCSP OCT/FNS by MIDI note, for a 64-sample waveform
pitches:
        .word 0x4A13, 0x4A70, 0x4AD2, 0x4B39, 0x4BA7, 0x500E, 0x504C, 0x508D, 0x50D2, 0x511C, 0x516A, 0x51BC
        .word 0x5213, 0x5270, 0x52D2, 0x5339, 0x53A7, 0x580E, 0x584C, 0x588D, 0x58D2, 0x591C, 0x596A, 0x59BC
        .word 0x5A13, 0x5A70, 0x5AD2, 0x5B39, 0x5BA7, 0x600E, 0x604C, 0x608D, 0x60D2, 0x611C, 0x616A, 0x61BC
        .word 0x6213, 0x6270, 0x62D2, 0x6339, 0x63A7, 0x680E, 0x684C, 0x688D, 0x68D2, 0x691C, 0x696A, 0x69BC
        .word 0x6A13, 0x6A70, 0x6AD2, 0x6B39, 0x6BA7, 0x700E, 0x704C, 0x708D, 0x70D2, 0x711C, 0x716A, 0x71BC
        .word 0x7213, 0x7270, 0x72D2, 0x7339, 0x73A7, 0x780E, 0x784C, 0x788D, 0x78D2, 0x791C, 0x796A, 0x79BC
        .word 0x7A13, 0x7A70, 0x7AD2, 0x7B39, 0x7BA7, 0x000E, 0x004C, 0x008D, 0x00D2, 0x011C, 0x016A, 0x01BC
        .word 0x0213, 0x0270, 0x02D2, 0x0339, 0x03A7, 0x080E, 0x084C, 0x088D, 0x08D2, 0x091C, 0x096A, 0x09BC
        .word 0x0A13
! our own 5x7 font in 8x8 cells, ASCII 32 to 90
font:
        .byte 0, 0, 0, 0, 0, 0, 0, 0
        .byte 16, 16, 16, 16, 16, 0, 16, 0
        .byte 40, 40, 0, 0, 0, 0, 0, 0
        .byte 0, 0, 0, 0, 0, 0, 0, 0
        .byte 0, 0, 0, 0, 0, 0, 0, 0
        .byte 0, 0, 0, 0, 0, 0, 0, 0
        .byte 0, 0, 0, 0, 0, 0, 0, 0
        .byte 16, 16, 32, 0, 0, 0, 0, 0
        .byte 8, 16, 32, 32, 32, 16, 8, 0
        .byte 32, 16, 8, 8, 8, 16, 32, 0
        .byte 0, 0, 0, 0, 0, 0, 0, 0
        .byte 0, 16, 16, 124, 16, 16, 0, 0
        .byte 0, 0, 0, 0, 48, 16, 32, 0
        .byte 0, 0, 0, 124, 0, 0, 0, 0
        .byte 0, 0, 0, 0, 0, 48, 48, 0
        .byte 0, 4, 8, 16, 32, 64, 0, 0
        .byte 56, 68, 76, 84, 100, 68, 56, 0
        .byte 16, 48, 16, 16, 16, 16, 56, 0
        .byte 56, 68, 4, 8, 16, 32, 124, 0
        .byte 124, 8, 16, 8, 4, 68, 56, 0
        .byte 8, 24, 40, 72, 124, 8, 8, 0
        .byte 124, 64, 120, 4, 4, 68, 56, 0
        .byte 24, 32, 64, 120, 68, 68, 56, 0
        .byte 124, 4, 8, 16, 32, 32, 32, 0
        .byte 56, 68, 68, 56, 68, 68, 56, 0
        .byte 56, 68, 68, 60, 4, 8, 48, 0
        .byte 0, 48, 48, 0, 48, 48, 0, 0
        .byte 0, 0, 0, 0, 0, 0, 0, 0
        .byte 0, 0, 0, 0, 0, 0, 0, 0
        .byte 0, 0, 124, 0, 124, 0, 0, 0
        .byte 0, 0, 0, 0, 0, 0, 0, 0
        .byte 56, 68, 4, 8, 16, 0, 16, 0
        .byte 0, 0, 0, 0, 0, 0, 0, 0
        .byte 56, 68, 68, 124, 68, 68, 68, 0
        .byte 120, 68, 68, 120, 68, 68, 120, 0
        .byte 56, 68, 64, 64, 64, 68, 56, 0
        .byte 120, 68, 68, 68, 68, 68, 120, 0
        .byte 124, 64, 64, 120, 64, 64, 124, 0
        .byte 124, 64, 64, 120, 64, 64, 64, 0
        .byte 56, 68, 64, 92, 68, 68, 60, 0
        .byte 68, 68, 68, 124, 68, 68, 68, 0
        .byte 56, 16, 16, 16, 16, 16, 56, 0
        .byte 28, 8, 8, 8, 8, 72, 48, 0
        .byte 68, 72, 80, 96, 80, 72, 68, 0
        .byte 64, 64, 64, 64, 64, 64, 124, 0
        .byte 68, 108, 84, 84, 68, 68, 68, 0
        .byte 68, 68, 100, 84, 76, 68, 68, 0
        .byte 56, 68, 68, 68, 68, 68, 56, 0
        .byte 120, 68, 68, 120, 64, 64, 64, 0
        .byte 56, 68, 68, 68, 84, 72, 52, 0
        .byte 120, 68, 68, 120, 80, 72, 68, 0
        .byte 60, 64, 64, 56, 4, 4, 120, 0
        .byte 124, 16, 16, 16, 16, 16, 16, 0
        .byte 68, 68, 68, 68, 68, 68, 56, 0
        .byte 68, 68, 68, 68, 68, 40, 16, 0
        .byte 68, 68, 68, 84, 84, 84, 40, 0
        .byte 68, 68, 40, 16, 40, 68, 68, 0
        .byte 68, 68, 40, 16, 16, 16, 16, 0
        .byte 124, 4, 8, 16, 32, 64, 124, 0
