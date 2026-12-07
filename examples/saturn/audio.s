# Audio: the sound CPU, a 68000, plays a tune on the SCSP while the SH-2 follows it on screen.
# The SCSP (Saturn Custom Sound Processor) has 32 slots that play samples from its 512 KiB of
# sound RAM, and a 68EC000 of its own whose memory is that RAM. The SH-2 holds the 68000 in
# reset (SMPC command SNDOFF), copies a 68000 program into sound RAM, and lets it go (SNDON):
# the 68000 starts from the reset vectors at the start of the RAM. Its program, assembled with
# necro -t 68000 and included below as bytes with its source alongside, draws two waveforms,
# sets up two slots and plays the melody and the bass, a step every 0.2 seconds, writing the step
# number into sound RAM, where the SH-2 reads it to light up the note being played.
#
#   necro -t saturn -o audio.bin examples/saturn/audio.s

        .saturn_title "NECRO AUDIO EXAMPLE"

CHARS   = VDP2_VRAM             ! bank A: the font's 16-colour cells
MAP0    = VDP2_VRAM + 0x40000   ! bank B: NBG0's map
SONG_68K = 0xEE                 ! in sound RAM: the song in the 68000's program,
STEP_68K = 0x700                ! and the byte where it writes the step it is playing
STEPS   = 64

SNDON   = 0x06                  ! SMPC commands: the 68000 on and off
SNDOFF  = 0x07

start:
        bsr init_vdp2           ! display off, registers, VRAM and colour RAM cleared
        nop
        mov.l #colors,r1        ! palettes 0-2: white, yellow and blue text
        mov.l #VDP2_CRAM,r2
        mov #48,r3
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
        ! the song as letters, from the 68000's own table: steps 0-31 on rows 9 (melody) and
        ! 10 (bass), steps 32-63 on rows 13 and 14, columns 4-35, palette 2
        mov.l #sound_program + SONG_68K,r8
        mov #0,r9               ! step
4:      mov r9,r0               ! the cell of the melody's note
        bsr step_cell
        nop
        mov.l #letters,r2
        mov.b @r8+,r0
        mov.b @(r0,r2),r0
        mov.w #0x2000,r3
        or r3,r0
        mov.w r0,@r1
        mov.b @r8+,r0           ! the bass, a row (128 bytes) below
        mov.b @(r0,r2),r0
        or r3,r0
        mov.w #128,r5
        add r5,r1
        mov.w r0,@r1
        add #1,r9
        mov #STEPS,r0
        cmp/ge r0,r9
        bf 4b

        ! the 68000: held in reset while its program is copied into sound RAM, then started
        bsr smpc_command
        mov #SNDOFF,r4
        mov.l #sound_program,r1
        mov.l #SOUND_RAM,r2
        mov.w #(sound_end - sound_program)/2,r3
5:      mov.w @r1+,r0           ! sound RAM is on a 16-bit bus: words
        mov.w r0,@r2
        dt r3
        bf/s 5b
        add #2,r2
        bsr smpc_command
        mov #SNDON,r4

        mov.l #TVMD,r1          ! display on: 320x224
        mov.w #0x8000,r0
        mov.w r0,@r1

        ! every frame: the step the 68000 is playing in yellow (palette 1), the previous one
        ! back to blue
main:   bsr wait_vblank
        nop
        mov.l #SOUND_RAM + STEP_68K,r1
        mov.b @r1,r10
        extu.b r10,r10
        mov.l #shown,r11
        mov.l @r11,r0
        cmp/eq r0,r10
        bt main
        mov.l r10,@r11
        bsr step_cell           ! the old one
        nop
        mov.w #0x2000,r4
        bsr paint
        nop
        mov r10,r0              ! the new one
        bsr step_cell
        nop
        mov.w #0x1000,r4
        bsr paint
        nop
        bra main
        nop

        .pool

! r0 = step -> r1 = its melody cell in the map: row 9 + (step / 32) * 4, column 4 + step mod 32
step_cell:
        mov r0,r1
        shlr2 r1                ! (step / 32) * 4 * 128 bytes = (step / 32) * 512
        shlr2 r1
        shlr r1
        shll8 r1
        shll r1
        and #31,r0
        add #4,r0
        add r0,r0
        add r0,r1
        mov.l #MAP0 + 9*128,r0
        rts
        add r0,r1

! r1 = melody cell, r4 = palette bits: repaints it and the bass cell below it
paint:  mov.w #0x0FFF,r3        ! (the palette is in bits 15-12)
        mov.w @r1,r0
        and r3,r0
        or r4,r0
        mov.w r0,@r1
        mov.w #128,r5
        add r5,r1
        mov.w @r1,r0
        and r3,r0
        or r4,r0
        rts
        mov.w r0,@r1

! r4 = an SMPC command: wait until the SMPC is free (SF = 0), set SF, write the command to
! COMREG, wait until it is done (SF = 0 again)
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
shown:  .long 0                 ! the step lit up

! (register, value) pairs for VDP2, 0 at the end; every other register stays 0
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
        .long PRINA, 0x0007
        .long BKTAU, 0x0003     ! the back screen: one colour, the word at VRAM $7FFFE (0)
        .long BKTAL, 0xFFFF
        .long 0

colors: .word 0, 0x7FFF, 0x0842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        .word 0, 0x1B9F, 0x0842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        .word 0, 0x7E10, 0x0842, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0

! the song's note numbers as letters: 0 (the note goes on), C5 D5 E5 F5 G5, G2 C3
letters: .ascii "-CDEFGGC"

! row, palette, text
texts:  .byte 1, 1
        .asciz "AUDIO: THE SCSP AND ITS 68000"
        .byte 3, 0
        .asciz "THE SH-2 COPIED A 68000 PROGRAM INTO"
        .byte 4, 0
        .asciz "SOUND RAM AND STARTED IT (SMPC SNDON)."
        .byte 5, 0
        .asciz "IT PLAYS TWO SLOTS: MELODY AND BASS."
        .byte 17, 0
        .asciz "BEETHOVEN, ODE TO JOY"
        .byte 24, 0
        .asciz "THE 68000 WRITES ITS STEP TO SOUND RAM"
        .byte 25, 0
        .asciz "AND THE SH-2 LIGHTS IT UP"
        .byte 0

! The 68000's program, loaded at address 0 of sound RAM. The two slots' registers (12 words
! each, at SCSP + slot * 32): +0 KYONEX (bit 12: apply every slot's key on/off), KYONB (11: key
! on), the loop mode (6-5: 1, a normal loop), 16-bit samples (bit 4 = 0) and the sample address'
! bits 19-16; +2 the address' bits 15-0; +4 and +6 the loop's start and end in samples; +8 the
! envelope: D2R (15-11), D1R (10-6) and AR (4-0), the decay and attack rates; +10 key rate
! scaling (13-10, 15 is off), the decay level (9-5) and the release rate (4-0); +12 TL, the
! attenuation; +14 FM; +16 the pitch, an octave (14-11, signed) and FNS (10-0), the frequency
! being 44100 x 2^octave x (1 + FNS / 1024) samples a second; +18 the LFO; +20 the DSP input;
! +22 the direct output level (15-13) and pan (12-8).
        .align 2
sound_program:
        ! SCSP equ $100000   the SCSP's slot registers, as the 68000 sees them
        ! STEP equ $000700   where it writes the step it plays, for the SH-2
        ! WAVES equ $001000   two waveforms of 64 16-bit samples
        !        org 0
        .byte 0x00, 0x08, 0x00, 0x00         ! 0000 dc.l $80000   reset: the stack, at the top of sound RAM
        .byte 0x00, 0x00, 0x00, 0x08         ! 0004 dc.l start   reset: the program counter
        .byte 0x41, 0xF8, 0x10, 0x00         ! 0008 start: lea WAVES,a0   a square wave for the melody
        .byte 0x70, 0x1F                     ! 000C moveq #31,d0
        .byte 0x30, 0xFC, 0x28, 0x00         ! 000E .sq1: move.w #$2800,(a0)+
        .byte 0x51, 0xC8, 0xFF, 0xFA         ! 0012 dbra d0,.sq1
        .byte 0x70, 0x1F                     ! 0016 moveq #31,d0
        .byte 0x30, 0xFC, 0xD8, 0x00         ! 0018 .sq2: move.w #-$2800,(a0)+
        .byte 0x51, 0xC8, 0xFF, 0xFA         ! 001C dbra d0,.sq2
        .byte 0x32, 0x3C, 0x84, 0x00         ! 0020 move.w #-$7C00,d1   a triangle for the bass
        .byte 0x70, 0x1F                     ! 0024 moveq #31,d0
        .byte 0x30, 0xC1                     ! 0026 .tr1: move.w d1,(a0)+
        .byte 0x06, 0x41, 0x07, 0xC0         ! 0028 add.w #$7C0,d1
        .byte 0x51, 0xC8, 0xFF, 0xF8         ! 002C dbra d0,.tr1
        .byte 0x70, 0x1F                     ! 0030 moveq #31,d0
        .byte 0x04, 0x41, 0x07, 0xC0         ! 0032 .tr2: sub.w #$7C0,d1
        .byte 0x30, 0xC1                     ! 0036 move.w d1,(a0)+
        .byte 0x51, 0xC8, 0xFF, 0xF8         ! 0038 dbra d0,.tr2
        .byte 0x41, 0xFA, 0x00, 0x80         ! 003C lea slots(pc),a0   slots 0 and 1: 12 registers each
        .byte 0x43, 0xF9, 0x00, 0x10, 0x00, 0x00 ! 0040 lea SCSP,a1
        .byte 0x70, 0x0B                     ! 0046 moveq #11,d0
        .byte 0x32, 0xD8                     ! 0048 .reg0: move.w (a0)+,(a1)+
        .byte 0x51, 0xC8, 0xFF, 0xFC         ! 004A dbra d0,.reg0
        .byte 0x43, 0xF9, 0x00, 0x10, 0x00, 0x20 ! 004E lea SCSP+$20,a1   (a slot every 32 bytes)
        .byte 0x70, 0x0B                     ! 0054 moveq #11,d0
        .byte 0x32, 0xD8                     ! 0056 .reg1: move.w (a0)+,(a1)+
        .byte 0x51, 0xC8, 0xFF, 0xFC         ! 0058 dbra d0,.reg1
        .byte 0x33, 0xFC, 0x00, 0x0F, 0x00, 0x10, 0x04, 0x00 ! 005C move.w #$000F,SCSP+$400   master volume 15
        .byte 0x45, 0xFA, 0x00, 0x88         ! 0064 play: lea song(pc),a2
        .byte 0x7E, 0x00                     ! 0068 moveq #0,d7   d7 = step
        .byte 0x11, 0xC7, 0x07, 0x00         ! 006A .step: move.b d7,STEP
        .byte 0x43, 0xF9, 0x00, 0x10, 0x00, 0x00 ! 006E lea SCSP,a1   the melody's note, if any
        .byte 0x61, 0x22                     ! 0074 bsr.s note
        .byte 0x43, 0xF9, 0x00, 0x10, 0x00, 0x20 ! 0076 lea SCSP+$20,a1   the bass note
        .byte 0x61, 0x1A                     ! 007C bsr.s note
        .byte 0x32, 0x3C, 0x00, 0x03         ! 007E move.w #3,d1   wait 4 x 56450 loops of 10 cycles: 0.2 s
        .byte 0x30, 0x3C, 0xDC, 0x81         ! 0082 .wait: move.w #$DC81,d0
        .byte 0x51, 0xC8, 0xFF, 0xFE         ! 0086 .spin: dbra d0,.spin
        .byte 0x51, 0xC9, 0xFF, 0xF6         ! 008A dbra d1,.wait
        .byte 0x52, 0x07                     ! 008E addq.b #1,d7
        .byte 0x0C, 0x07, 0x00, 0x40         ! 0090 cmp.b #64,d7
        .byte 0x66, 0xD4                     ! 0094 bne.s .step
        .byte 0x60, 0xCC                     ! 0096 bra.s play   again from the start
        .byte 0x70, 0x00                     ! 0098 note: moveq #0,d0   a1 = slot, (a2)+ = note
        .byte 0x10, 0x1A                     ! 009A move.b (a2)+,d0
        .byte 0x67, 0x10                     ! 009C beq.s .none   0: the previous note goes on
        .byte 0x32, 0xBC, 0x10, 0x20         ! 009E move.w #$1020,(a1)   key off: KYONEX (bit 12) with KYONB (bit 11) clear
        .byte 0xD0, 0x40                     ! 00A2 add.w d0,d0
        .byte 0x33, 0x7B, 0x00, 0x08, 0x00, 0x10 ! 00A4 move.w pitches-2(pc,d0.w),$10(a1)   the pitch: octave and FNS
        .byte 0x32, 0xBC, 0x18, 0x20         ! 00AA move.w #$1820,(a1)   key on: KYONEX with KYONB set
        .byte 0x4E, 0x75                     ! 00AE .none: rts
        .word 0x7A13, 0x7AD2, 0x7BA7, 0x000E, 0x008D, 0x688D, 0x6A13 ! 00B0 pitches: C5 D5 E5 F5 G5, G2 C3
        .word 0x0020, 0x1000, 0x0000, 0x0040, 0x01DF, 0x3D54, 0x0008, 0x0000, 0x0000, 0x0000, 0x0000, 0xE000 ! 00BE slots: melody
        .word 0x0020, 0x1080, 0x0000, 0x0040, 0x001F, 0x3C10, 0x0020, 0x0000, 0x0000, 0x0000, 0x0000, 0xE000 ! 00D6 bass
        .byte 3, 7, 0, 0, 3, 0, 0, 0, 4, 7, 0, 0, 5, 0, 0, 0 ! 00EE song: (melody, bass) per step
        .byte 5, 6, 0, 0, 4, 0, 0, 0, 3, 6, 0, 0, 2, 0, 0, 0 ! 00FE
        .byte 1, 7, 0, 0, 1, 0, 0, 0, 2, 7, 0, 0, 3, 0, 0, 0 ! 010E
        .byte 3, 6, 0, 0, 0, 0, 2, 0, 2, 6, 0, 0, 0, 0, 0, 0 ! 011E
        .byte 3, 7, 0, 0, 3, 0, 0, 0, 4, 7, 0, 0, 5, 0, 0, 0 ! 012E
        .byte 5, 6, 0, 0, 4, 0, 0, 0, 3, 6, 0, 0, 2, 0, 0, 0 ! 013E
        .byte 1, 7, 0, 0, 1, 0, 0, 0, 2, 7, 0, 0, 3, 0, 0, 0 ! 014E
        .byte 2, 6, 0, 0, 0, 0, 1, 0, 1, 7, 0, 0, 0, 0, 0, 0 ! 015E
sound_end:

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
