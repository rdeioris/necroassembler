; Audio: a looping four-chord tune on the Game Boy channels with a Direct Sound kick drum.
; The melody plays on square channel 2, the bass on the wave channel (3), a hi-hat on the noise
; channel (4); the kick drum is an 8-bit sample computed at start-up and streamed to Direct
; Sound A by DMA1 at the rate of timer 0. The backdrop changes colour with the melody.
;
;   necro -t gba -o audio.gba examples/gba/audio.s

@ The GBA has two sound systems, mixed together:
@
@ * The four Game Boy channels ($04000060-$0400007F): two square waves with a volume envelope,
@   a wave channel playing 32 4-bit samples from wave RAM ($04000090) in a loop, and noise. A
@   frequency is written as n = 2048 - 131072 / Hz (the wave channel sounds an octave lower
@   for the same n); setting bit 15 of the frequency register (re)starts the note.
@ * Direct Sound A and B: two 8-bit signed PCM channels. Each has a 32-byte FIFO ($040000A0 and
@   $040000A4) that plays one sample at every overflow of timer 0 (or 1); when the FIFO is half
@   empty it asks DMA1 (or DMA2), set to "special" start timing, for 16 more bytes.
@
@ REG_SOUNDCNT_X bit 7 powers the whole sound unit and must be set before the other sound
@ registers accept writes. SOUNDBIAS ($04000088) centres the output: the BIOS sets it to $200,
@ which this program does itself.
@
@ Timer 0 runs at 16777216 / 924 = 18157 Hz: exactly 304 samples a frame (280896 cycles), so
@ restarting the kick every 32 frames consumes the 32 * 304 bytes of its buffer to the byte.

        .cartridge
        .cartridge_title "AUDIO"

FRAMES_PER_STEP = 8
STEPS           = 32
RATE_DIVIDER    = 924               @ cycles per sample: 18157 Hz
KICK_SAMPLES    = 304 * 8           @ the kick sounds for 8 frames...
BUFFER_SAMPLES  = 304 * 32          @ ...in a buffer that lasts the 4 steps between two kicks
KICK_BUFFER     = EWRAM

SOUND3CNT_L = IO + 0x70             @ wave channel: bit 6 bank, bit 7 on
SOUND3CNT_H = IO + 0x72             @ length, volume (bits 13-14)
SOUND3CNT_X = IO + 0x74             @ frequency, bit 15 restart
SOUND4CNT_L = IO + 0x78             @ noise: length, envelope, volume
SOUND4CNT_H = IO + 0x7c             @ noise: frequency, bit 15 restart
SOUNDBIAS   = IO + 0x88
WAVE_RAM    = IO + 0x90
FIFO_A      = IO + 0xa0
DMA1SAD     = IO + 0xbc
DMA1DAD     = IO + 0xc0
DMA1CNT_H   = IO + 0xc6

        .arm
start:
        @ the kick: a sine wave falling from 160 to 40 Hz while it fades out, then silence
        ldr     r0, =KICK_BUFFER
        ldr     r1, =sine
        mov     r2, #0              @ r2 = sample number
        mov     r3, #0              @ r3 = phase (32 bits = one period)
        ldr     r4, =KICK_SAMPLES
        ldr     r8, =9461960        @ 40 Hz: 40 * 2^32 / 18157
        ldr     r9, =11672          @ (160 - 40) Hz * 2^32 / 18157 / KICK_SAMPLES
.kick:  sub     r5, r4, r2          @ r5 = samples left
        mla     r6, r5, r9, r8      @ phase step = 40 Hz + more the more samples are left
        add     r3, r3, r6
        mov     r7, r3, lsr #26     @ sine[top 6 bits of the phase]: -127..127
        ldrsb   r6, [r1, r7]
        mov     r7, #27             @ volume = samples left * 128 / KICK_SAMPLES (27 / 512)
        mul     r5, r7, r5
        mov     r5, r5, lsr #9
        mul     r6, r5, r6
        mov     r6, r6, asr #7
        strb    r6, [r0], #1
        add     r2, r2, #1
        cmp     r2, r4
        bne     .kick
        ldr     r4, =BUFFER_SAMPLES + 64 - KICK_SAMPLES     @ silence after it (64 spare bytes:
        mov     r6, #0                                       @ the DMA reads a little ahead)
.quiet: strb    r6, [r0], #1
        subs    r4, r4, #1
        bne     .quiet

        @ power on the sound unit first: with bit 7 clear the other registers ignore writes
        ldr     r0, =REG_SOUNDCNT_X
        mov     r1, #0x80
        strh    r1, [r0]
        ldr     r0, =SOUNDBIAS      @ centre the output level
        mov     r1, #0x200
        strh    r1, [r0]
        @ Game Boy mixer: left and right volume 7, channels 1-4 to both sides
        ldr     r0, =REG_SOUNDCNT_L
        ldr     r1, =0xff77
        strh    r1, [r0]
        @ Game Boy channels at 100% (bits 0-1 = 2), Direct Sound A at 100% (bit 2), A to the
        @ right and left (bits 8, 9), A paced by timer 0 (bit 10 = 0), reset FIFO A (bit 11)
        ldr     r0, =REG_SOUNDCNT_H
        ldr     r1, =2 | (1 << 2) | (1 << 8) | (1 << 9) | (1 << 11)
        strh    r1, [r0]

        @ the wave channel's waveform: select bank 1 for playing, so that WAVE_RAM reaches
        @ bank 0, write it, then play bank 0
        ldr     r0, =SOUND3CNT_L
        mov     r1, #0x40
        strh    r1, [r0]
        ldr     r1, =triangle
        ldr     r2, =WAVE_RAM
        ldmia   r1, {r3-r6}         @ 16 bytes = 32 4-bit samples
        stmia   r2, {r3-r6}
        mov     r1, #0x80           @ bank 0, channel on
        strh    r1, [r0]

        @ timer 0 paces Direct Sound A: overflow every RATE_DIVIDER cycles
        ldr     r0, =REG_TM0CNT_L
        ldr     r1, =0x10000 - RATE_DIVIDER
        strh    r1, [r0]
        mov     r1, #0x80           @ REG_TM0CNT_H: run, prescaler 1
        strh    r1, [r0, #2]

        ldr     r0, =REG_DISPCNT    @ mode 0 with no layer on: only the backdrop colour
        mov     r1, #0
        strh    r1, [r0]

        mov     r10, #0             @ r10 = step 0-31
        mov     r11, #0             @ r11 = frames until the next step
main:
        bl      wait_vblank
        subs    r11, r11, #1
        bpl     main
        mov     r11, #FRAMES_PER_STEP - 1

        @ melody on channel 2
        ldr     r0, =melody
        ldrb    r1, [r0, r10]
        cmp     r1, #0
        beq     .bass
        ldr     r0, =REG_SOUND2CNT_L
        ldr     r2, =(12 << 12) | (2 << 8) | (2 << 6)   @ volume 12 fading (a step every
        strh    r2, [r0]                                 @ 2/64 s), duty 50%
        bl      note_value
        orr     r2, r2, #0x8000     @ start the note
        ldr     r0, =REG_SOUND2CNT_H
        strh    r2, [r0]
        ldr     r0, =colours        @ the backdrop shows the note
        and     r1, r1, #7
        mov     r1, r1, lsl #1
        ldrh    r1, [r0, r1]
        ldr     r0, =PALRAM
        strh    r1, [r0]

.bass:  ldr     r0, =bass           @ bass on the wave channel
        ldrb    r1, [r0, r10]
        cmp     r1, #0
        beq     .drums
        add     r1, r1, #12         @ the wave channel sounds an octave below the table
        bl      note_value
        ldr     r0, =SOUND3CNT_H
        mov     r3, #1 << 13        @ volume 100%
        strh    r3, [r0]
        orr     r2, r2, #0x8000
        ldr     r0, =SOUND3CNT_X
        strh    r2, [r0]

.drums: tst     r10, #3             @ steps 0, 4, 8...: restart the kick buffer
        bne     .hat
        ldr     r0, =DMA1CNT_H
        mov     r1, #0              @ stop DMA1, point it at the buffer again...
        strh    r1, [r0]
        ldr     r1, =KICK_BUFFER
        ldr     r2, =DMA1SAD
        str     r1, [r2]
        ldr     r1, =FIFO_A
        ldr     r2, =DMA1DAD
        str     r1, [r2]
        @ ...and start it: enable (15), special timing = sound FIFO (12-13 = 3), 32-bit (10),
        @ repeat (9), destination fixed (5-6 = 2)
        ldr     r1, =0x8000 | (3 << 12) | (1 << 10) | (1 << 9) | (2 << 5)
        strh    r1, [r0]
        b       .next

.hat:   tst     r10, #1             @ steps 2, 6, 10...: a short burst of noise
        bne     .next
        ldr     r0, =SOUND4CNT_L
        ldr     r1, =(9 << 12) | (1 << 8)   @ volume 9, fading fast
        strh    r1, [r0]
        ldr     r0, =SOUND4CNT_H
        ldr     r1, =0x8000 | (2 << 4)      @ restart; high pitched noise
        strh    r1, [r0]

.next:  add     r10, r10, #1
        cmp     r10, #STEPS
        moveq   r10, #0
        b       main

@ ---------------------------------------------------------------------------------------------
@ note_value: r1 = MIDI note (48 = C3 ... 84 = C6) -> r2 = the square channels' frequency value
note_value:
        ldr     r2, =notes - 48 * 2
        add     r2, r2, r1, lsl #1
        ldrh    r2, [r2]
        bx      lr

@ wait_vblank: returns at the start of the vertical blank (VCOUNT reaches 160)
wait_vblank:
        ldr     r0, =REG_VCOUNT
.in:    ldrh    r1, [r0]
        cmp     r1, #160
        bhs     .in
.out:   ldrh    r1, [r0]
        cmp     r1, #160
        blo     .out
        bx      lr

@ ---------------------------------------------------------------------------------------------
@ the song: a MIDI note number a step, 0 = nothing new. Chords C, A minor, F, G.
melody:
        .byte   72, 0, 76, 0, 79, 0, 76, 0  @ C5 E5 G5 E5
        .byte   81, 0, 76, 0, 72, 0, 76, 0  @ A5 E5 C5 E5
        .byte   77, 0, 81, 0, 84, 0, 81, 0  @ F5 A5 C6 A5
        .byte   79, 0, 74, 0, 71, 0, 74, 0  @ G5 D5 B4 D5
bass:
        .byte   48, 0, 0, 0, 48, 0, 0, 0    @ C3
        .byte   45, 0, 0, 0, 45, 0, 0, 0    @ A2
        .byte   41, 0, 0, 0, 41, 0, 0, 0    @ F2
        .byte   43, 0, 0, 0, 43, 0, 0, 0    @ G2

        .align  2
notes:                              @ 2048 - 131072 / frequency, for MIDI notes 48 to 84
        .hword  1046, 1102, 1155, 1205, 1253, 1297, 1339, 1379, 1417, 1452, 1486, 1517
        .hword  1547, 1575, 1602, 1627, 1650, 1673, 1694, 1714, 1732, 1750, 1767, 1783
        .hword  1798, 1812, 1825, 1837, 1849, 1860, 1871, 1881, 1890, 1899, 1907, 1915
        .hword  1923

.macro rgb red, green, blue
        .hword  (red) | ((green) << 5) | ((blue) << 10)
.endmacro
colours:                            @ backdrop colour for (note mod 8)
        rgb     6, 2, 12
        rgb     2, 6, 14
        rgb     2, 12, 12
        rgb     4, 12, 4
        rgb     12, 12, 2
        rgb     14, 6, 2
        rgb     14, 2, 6
        rgb     10, 2, 14

        .align  2
triangle:                           @ wave RAM: 32 4-bit samples, the high nibble first
        .byte   0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef
        .byte   0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54, 0x32, 0x10

sine:                               @ 127 * sin(2 * pi * n / 64)
        .byte   0, 12, 25, 37, 49, 60, 71, 81, 90, 98, 106, 112, 117, 122, 125, 126
        .byte   127, 126, 125, 122, 117, 112, 106, 98, 90, 81, 71, 60, 49, 37, 25, 12
        .byte   0, -12, -25, -37, -49, -60, -71, -81, -90, -98, -106, -112, -117, -122, -125, -126
        .byte   -127, -126, -125, -122, -117, -112, -106, -98, -90, -81, -71, -60, -49, -37, -25, -12
