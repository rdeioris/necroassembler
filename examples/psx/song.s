# Song: a 30-second tune in five parts on five SPU voices, played once, then silence.
# A song made the way trackers make them: 16-step patterns of notes, and an order list that says,
# bar by bar, which pattern each track plays. Three tracks play notes (a lead, a bass and an
# arpeggio) and the drums are two voices of the SPU's noise generator, a hi-hat and a snare,
# switched on per bar. The tune is A minor, 16 bars: an intro, a theme, a middle part, the theme
# again with everything playing, and an ending; at the end every voice is keyed off. The bars
# show each voice's envelope (ENVX) and the squares the bar being played.
# In the playground's debugger, run it for 30 seconds of machine time, stop, Shift+drag over the
# timeline's Audio lane (or zoom out to see it all) and ▶ plays the song.
#
#   necro -t psx -o song.exe examples/psx/song.s

SPU_SAMPLES     = 0x1000        # where the waveforms go in sound RAM (after the capture buffers)
LEAD            = SPU_SAMPLES / 8           # sound RAM addresses are in 8-byte units
SAW             = LEAD + 2                  # a block is 16 bytes
STEP_FRAMES     = 7             # frames per step (a 16th note): about 128 beats a minute
STEPS           = 16            # steps a bar
BARS            = 16
TRACKS          = 3             # tracks that play notes; the order list's 4th byte is the drums
BUFFER          = 0x80100000    # the waveforms are built here first

VOICE           = 0xc00         # SPU voice registers, from IO: 16 bytes a voice
V_VOL_L         = 0
V_VOL_R         = 2
V_PITCH         = 4             # 1000h = 44100 samples a second
V_START         = 6             # start address (8-byte units)
V_ADSR1         = 8
V_ADSR2         = 10
V_ENVX          = 12            # the envelope's current level, 0..7FFFh
V_REPEAT        = 14            # loop address
VOICES          = 5             # lead, bass, hi-hat, arpeggio, snare
SPU_TRANSFER    = 0x1f801da6    # transfer address in sound RAM, 8-byte units
SPU_FIFO        = 0x1f801da8
SPU_TRANSFER_CT = 0x1f801dac
SPU_NOISE_ON    = 0x1f801d94    # voices that play noise instead of their sample
SPU_REVERB_ON   = 0x1f801d98

# registers kept across the frame
#   $s0  buffer being drawn: 0 (VRAM lines 0-239) or 1 (lines 240-479)
#   $s1  frames until the next step
#   $s2  step in the bar, 0..15
#   $s3  this bar's entry in the order list, 0 once the song has ended
#   $fp  IO, the base of the hardware registers

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)   # no interrupts: the vertical blank is polled
        move    $s0, $zero
        li      $s1, 1
        move    $s2, $zero
        la      $s3, order
        jal     gpu_init
        nop
        jal     make_waves
        nop
        jal     spu_init
        nop

frame:  jal     vsync
        nop
        jal     swap
        nop
        jal     music
        nop

        # clear: GP0(02h) fills in VRAM coordinates, so it needs the buffer's first line
        jal     gpu_wait
        nop
        li      $t0, 0x02281018         # dark violet
        sw      $t0, GP0-IO($fp)
        subu    $t0, $zero, $s0
        andi    $t0, $t0, 240
        sll     $t0, $t0, 16
        sw      $t0, GP0-IO($fp)        # y << 16 | x
        li      $t0, (240 << 16) | 320
        sw      $t0, GP0-IO($fp)

        # a bar per voice, its height the envelope: ENVX / 256, up to 127 pixels
        la      $s4, bars
        addiu   $s5, $fp, VOICE         # voice 0's registers
        li      $s6, VOICES
bar:    lhu     $t0, V_ENVX($s5)
        lw      $t1, 0($s4)             # colour
        lw      $t2, 4($s4)             # x
        srl     $t0, $t0, 8             # height
        li      $t3, 190                # from the bottom at y 190 upwards
        subu    $t3, $t3, $t0
        sll     $t3, $t3, 16
        or      $t2, $t2, $t3
        sll     $t0, $t0, 16
        ori     $t0, $t0, 40            # h << 16 | width 40
        jal     gpu_wait
        nop
        sw      $t1, GP0-IO($fp)        # GP0(60h): rectangle
        sw      $t2, GP0-IO($fp)
        sw      $t0, GP0-IO($fp)
        addiu   $s4, $s4, 8
        addiu   $s6, $s6, -1
        bnez    $s6, bar
        addiu   $s5, $s5, 16

        # the song's bars, the one playing lit: (this entry - order) / 4
        la      $t0, order
        subu    $t6, $s3, $t0
        sra     $t6, $t6, 2             # the bar playing (negative once the song has ended)
        move    $t4, $zero
        li      $t5, (208 << 16) | 34   # y << 16 | x
square: li      $t1, 0x60402818
        bne     $t4, $t6, 1f
        nop
        li      $t1, 0x6040e0ff
1:      jal     gpu_wait
        nop
        sw      $t1, GP0-IO($fp)
        sw      $t5, GP0-IO($fp)
        li      $t0, (10 << 16) | 12
        sw      $t0, GP0-IO($fp)
        addiu   $t4, $t4, 1
        li      $t0, BARS
        bne     $t4, $t0, square
        addiu   $t5, $t5, 16

        b       frame
        nop

# ---------------------------------------------------------------------------------- SPU

# The waveforms, one 16-byte ADPCM block each: a header (byte 0: shift in bits 0-3, filter
# in 4-6; byte 1: flags) and 28 signed 4-bit samples, two a byte, the first in the low
# nibble. Filter 0, shift 1: a sample is the nibble << 12 >> 1, up to +-14336. Flags 7: the
# block is the loop start and its end, and it repeats: one period over and over.
make_waves:
        li      $a0, BUFFER
        li      $t0, 0x0701             # flags 7, shift 1
        sh      $t0, 0($a0)
        sh      $t0, 16($a0)
        move    $t4, $zero              # $t4: sample number, 0..27
wave:   sltiu   $t0, $t4, 14            # rounded wave: i * (14 - i) / 7 for each half,
        bnez    $t0, 1f                 # a parabola close to a sine: 0, 1, 3 ... 7 ... 1
        move    $t1, $t4
        addiu   $t1, $t4, -14
1:      li      $t2, 14
        subu    $t2, $t2, $t1
        multu   $t1, $t2
        li      $t3, 7
        mflo    $t1
        nop                             # no DIV in the 2 instructions after MFLO
        divu    $t1, $t3
        mflo    $t1
        bnez    $t0, 2f                 # the second half is negative
        nop
        subu    $t1, $zero, $t1
2:      srl     $t2, $t4, 1             # sawtooth: i / 2 - 7, from -7 up to 6
        addiu   $t2, $t2, -7
        srl     $t0, $t4, 1             # the byte: 2 + i / 2
        addu    $t0, $t0, $a0
        andi    $t3, $t4, 1             # odd samples in the high nibble
        andi    $t1, $t1, 15
        andi    $t2, $t2, 15
        beqz    $t3, 3f
        nop
        lbu     $t5, 2($t0)
        lbu     $t6, 18($t0)
        sll     $t1, $t1, 4
        sll     $t2, $t2, 4
        or      $t1, $t1, $t5
        or      $t2, $t2, $t6
3:      sb      $t1, 2($t0)
        sb      $t2, 18($t0)
        addiu   $t4, $t4, 1
        li      $t0, 28
        bne     $t4, $t0, wave
        nop
        jr      $ra
        nop

spu_init:
        li      $t0, 0xc000             # SPU_CNT: SPU on, not muted
        sh      $t0, SPU_CNT-IO($fp)
        li      $t0, 0x3fff             # main volume, left and right
        sh      $t0, SPU_MAIN_VOL_L-IO($fp)
        sh      $t0, SPU_MAIN_VOL_R-IO($fp)
        sh      $zero, SPU_REVERB_ON-IO($fp)
        sh      $zero, SPU_REVERB_ON+2-IO($fp)
        li      $t0, 0x14               # voices 2 and 4 play noise
        sh      $t0, SPU_NOISE_ON-IO($fp)
        sh      $zero, SPU_NOISE_ON+2-IO($fp)

        # The waveforms to sound RAM: the transfer address, up to 32 halfwords into the
        # FIFO, then transfer mode 1 (manual write) until the busy flag drops.
        li      $t0, 4                  # transfer control: normal
        sh      $t0, SPU_TRANSFER_CT-IO($fp)
        li      $t0, LEAD
        sh      $t0, SPU_TRANSFER-IO($fp)
        li      $t0, BUFFER
        li      $t1, 32 / 2             # two blocks, in halfwords
1:      lhu     $t2, 0($t0)
        addiu   $t0, $t0, 2
        addiu   $t1, $t1, -1
        bnez    $t1, 1b
        sh      $t2, SPU_FIFO-IO($fp)
        li      $t0, 0xc010             # SPU_CNT: transfer mode 1
        sh      $t0, SPU_CNT-IO($fp)
2:      lhu     $t0, SPU_STAT-IO($fp)
        nop
        andi    $t0, $t0, 0x400         # SPU_STAT bit 10: transfer busy
        bnez    $t0, 2b
        nop
        li      $t0, 0xc000 | 0x3c00    # transfers off; noise clock 3Ch (bits 8-13): a hiss
        sh      $t0, SPU_CNT-IO($fp)

        # the voices: volume, waveform and envelope
        la      $t0, voices
        addiu   $t1, $fp, VOICE
        li      $t2, VOICES
voice:  lhu     $t3, 0($t0)
        lhu     $t4, 2($t0)
        lhu     $t5, 4($t0)
        lhu     $t6, 6($t0)
        sh      $t3, V_VOL_L($t1)
        sh      $t3, V_VOL_R($t1)
        sh      $t4, V_START($t1)
        sh      $t4, V_REPEAT($t1)
        sh      $t5, V_ADSR1($t1)
        sh      $t6, V_ADSR2($t1)
        li      $t3, 0x1000
        sh      $t3, V_PITCH($t1)
        addiu   $t0, $t0, 8
        addiu   $t2, $t2, -1
        bnez    $t2, voice
        addiu   $t1, $t1, 16
        jr      $ra
        nop

# Every frame: on each step, each track's note in this bar's pattern sets its voice's pitch, the
# drums play on their steps, and the voices with something new are keyed on together. After the
# last step of a bar, the order list moves on; at its end (FFh) every voice is keyed off.
music:  move    $s7, $ra
        beqz    $s3, 9f                 # the song has ended
        addiu   $s1, $s1, -1
        bgtz    $s1, 9f
        nop
        li      $s1, STEP_FRAMES
        move    $s6, $zero              # $s6: voices to key on
        move    $s4, $zero              # $s4: track
track:  addu    $t0, $s3, $s4
        lbu     $t0, 0($t0)             # this bar's pattern for the track
        la      $t1, patterns
        sll     $t0, $t0, 4             # 16 steps a pattern
        addu    $t0, $t0, $t1
        addu    $t0, $t0, $s2
        lbu     $a0, 0($t0)             # the note, 0: nothing new
        nop
        beqz    $a0, 1f
        nop
        jal     note_pitch
        nop
        la      $t0, track_voice
        addu    $t0, $t0, $s4
        lbu     $t0, 0($t0)             # the track's voice
        nop
        sll     $t1, $t0, 4
        addu    $t1, $t1, $fp
        sh      $v0, VOICE+V_PITCH($t1)
        li      $t1, 1
        sllv    $t1, $t1, $t0
        or      $s6, $s6, $t1
1:      addiu   $s4, $s4, 1
        li      $t0, TRACKS
        bne     $s4, $t0, track
        nop

        lbu     $t0, TRACKS($s3)        # the drums: bit 0 the hi-hat, bit 1 the snare
        andi    $t1, $s2, 1             # the hi-hat on even steps
        bnez    $t1, 2f
        andi    $t1, $t0, 1
        beqz    $t1, 2f
        nop
        ori     $s6, $s6, 1 << 2
2:      andi    $t1, $t0, 2             # the snare on steps 4 and 12, the 2nd and 4th beats
        beqz    $t1, 3f
        andi    $t1, $s2, 7
        li      $t2, 4
        bne     $t1, $t2, 3f
        nop
        ori     $s6, $s6, 1 << 4
3:      sh      $s6, SPU_KEY_ON-IO($fp) # start them: attack from the start address

        addiu   $s2, $s2, 1
        andi    $s2, $s2, STEPS-1
        bnez    $s2, 9f
        nop
        addiu   $s3, $s3, 4             # the next bar
        lbu     $t0, 0($s3)
        li      $t1, 0xff
        bne     $t0, $t1, 9f
        nop
        li      $t0, (1 << VOICES) - 1  # the end: every voice to its release
        sh      $t0, SPU_KEY_OFF-IO($fp)
        move    $s3, $zero
9:      jr      $s7
        nop

# The SPU pitch for note $a0 (MIDI numbering, C4 = 60) in $v0: the octave from C4, shifted.
note_pitch:
        li      $t0, 12
        divu    $a0, $t0
        mflo    $t1                     # octave
        mfhi    $t2                     # note in the octave
        la      $t3, pitches
        sll     $t2, $t2, 1
        addu    $t3, $t3, $t2
        lhu     $v0, 0($t3)
        nop
        sllv    $v0, $v0, $t1
        jr      $ra
        srl     $v0, $v0, 5

# ---------------------------------------------------------------------------------- GPU

# Display 320x240 in 15-bit colour (GP1), drawing settings (GP0).
gpu_init:
        move    $t6, $ra
        sw      $zero, GP1-IO($fp)      # GP1(00h): reset, display off
        li      $t0, 0x06c60260         # GP1(06h): horizontal display range
        sw      $t0, GP1-IO($fp)
        li      $t0, 0x07040010         # GP1(07h): vertical display range, 240 lines
        sw      $t0, GP1-IO($fp)
        li      $t0, 0x08000001         # GP1(08h): 320x240, NTSC, 15-bit colour
        sw      $t0, GP1-IO($fp)
        la      $a0, draw_setup
        jal     gp0_send
        li      $a1, 3
        jr      $t6
        nop

# Waits for the vertical blank: I_STAT bit 0 goes up when it starts, interrupt enabled or
# not; writing 0 to the bit acknowledges it.
vsync:  lw      $t0, I_STAT-IO($fp)
        nop
        andi    $t0, $t0, 1
        beqz    $t0, vsync
        li      $t0, -2
        jr      $ra
        sw      $t0, I_STAT-IO($fp)

# Shows the buffer drawn last ($s0) and points the drawing at the other one: the drawing
# area clips to it and the drawing offset moves 0,0 to its top left corner.
swap:   move    $t6, $ra
        subu    $t1, $zero, $s0
        andi    $t1, $t1, 240           # first line of buffer $s0
        sll     $t1, $t1, 10
        lui     $t0, 0x0500             # GP1(05h): display from x 0, y $t1
        or      $t0, $t0, $t1
        sw      $t0, GP1-IO($fp)
        lui     $t0, 0x0300             # GP1(03h): display on
        sw      $t0, GP1-IO($fp)
        xori    $s0, $s0, 1
        jal     gpu_wait
        subu    $t1, $zero, $s0
        andi    $t1, $t1, 240           # first line of the new buffer
        sll     $t2, $t1, 10
        lui     $t0, 0xe300             # GP0(E3h): drawing area top left (y << 10 | x)
        or      $t0, $t0, $t2
        sw      $t0, GP0-IO($fp)
        addiu   $t2, $t1, 239
        sll     $t2, $t2, 10
        ori     $t2, $t2, 319
        lui     $t0, 0xe400             # GP0(E4h): bottom right
        or      $t0, $t0, $t2
        sw      $t0, GP0-IO($fp)
        sll     $t2, $t1, 11
        lui     $t0, 0xe500             # GP0(E5h): drawing offset (y << 11 | x)
        or      $t0, $t0, $t2
        jr      $t6
        sw      $t0, GP0-IO($fp)

# Waits until the GPU takes a new command: GPUSTAT bit 26.
gpu_wait:
        lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x0400
        and     $t9, $t9, $t8
        beqz    $t9, gpu_wait
        nop
        jr      $ra
        nop

# Sends the $a1 words at $a0 to GP0 when it is ready for a command, waiting for room in the
# FIFO (GPUSTAT bit 28) before every word, so none is lost.
gp0_send:
        move    $t7, $ra
        jal     gpu_wait
        nop
        move    $ra, $t7
1:      lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x1000             # bit 28: room in the FIFO for a word
        and     $t9, $t9, $t8
        beqz    $t9, 1b
        nop
        lw      $t0, 0($a0)
        addiu   $a0, $a0, 4
        addiu   $a1, $a1, -1
        bnez    $a1, 1b
        sw      $t0, GP0-IO($fp)
        jr      $ra
        nop


# --------------------------------------------------------------------------------- data

        .align  2
draw_setup:
        .word   0xe1000600              # GP0(E1h): dither, may draw on the shown area
        .word   0xe2000000              # GP0(E2h): no texture window
        .word   0xe6000000              # GP0(E6h): no mask bit

# colour, x: a bar per voice
bars:   .word   0x60ffd040, 34          # lead: cyan
        .word   0x6040a0ff, 92          # bass: orange
        .word   0x60e0e0e0, 150         # hi-hat: white
        .word   0x60ff60c0, 208         # arpeggio: violet
        .word   0x6060e0ff, 266         # snare: yellow

# volume, waveform, ADSR1, ADSR2 (ADSR1 0Fh: fastest attack, no decay; ADSR2: an
# exponential fade, slower as the value grows from CA00h to CE00h)
voices: .half   0x3000, LEAD, 0x000f, 0xcd40    # 0 lead
        .half   0x3400, SAW,  0x000f, 0xcc00    # 1 bass
        .half   0x0c00, LEAD, 0x000f, 0xca00    # 2 hi-hat (noise)
        .half   0x0e00, SAW,  0x000f, 0xcb00    # 3 arpeggio
        .half   0x2000, LEAD, 0x000f, 0xcb40    # 4 snare (noise)

# the voice each track plays on: lead, bass, arpeggio
track_voice:
        .byte   0, 1, 3

        .align  1
# SPU pitch of C4..B4 for a 28-sample waveform: f * 28 * 4096 / 44100, 5 octaves up
pitches:
        .half   680, 721, 764, 809, 857, 908, 962, 1019, 1080, 1144, 1212, 1284

# notes, MIDI numbering
E2 = 40
F2 = 41
G2 = 43
A2 = 45
B2 = 47
C3 = 48
D3 = 50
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

# The order list: a bar a line, the pattern of each track (lead, bass, arpeggio; 0 rests) and
# the drums (1: hi-hat, 2: snare). FFh ends the song.
order:  .byte   0,     B_AM,  0,     1      # intro: the bass and the hi-hat
        .byte   0,     B_AM,  AR_AM, 1
        .byte   L_1,   B_AM,  0,     1      # the theme: Am F C G
        .byte   L_2,   B_F,   0,     1
        .byte   L_3,   B_C,   0,     1
        .byte   L_4,   B_G,   0,     3
        .byte   L_5,   B_F,   AR_F,  3      # the middle: F G Em Am
        .byte   L_6,   B_G,   AR_G,  3
        .byte   L_7,   B_EM,  AR_EM, 3
        .byte   L_8,   B_AM,  AR_AM, 3
        .byte   L_1,   B_AM,  AR_AM, 3      # the theme again, everything playing
        .byte   L_2,   B_F,   AR_F,  3
        .byte   L_3,   B_C,   AR_C,  3
        .byte   L_4,   B_G,   AR_G,  3
        .byte   L_9,   B_FG,  AR_FG, 3      # the ending: F G, then A minor
        .byte   L_10,  B_END, 0,     0
        .byte   0xff

# The patterns, 16 steps each (a step a 16th note), a note a step, 0: nothing new.
# Pattern 0 is silence.
patterns:
        .byte   0,0,0,0,     0,0,0,0,     0,0,0,0,     0,0,0,0

L_1 = 1         # the theme, over Am, F, C and G
        .byte   A4,0,C5,0,   E5,0,0,D5,   C5,0,A4,0,   B4,0,C5,0
L_2 = 2
        .byte   C5,0,A4,0,   F4,0,A4,0,   C5,0,D5,0,   C5,0,0,0
L_3 = 3
        .byte   E5,0,G5,0,   E5,0,C5,0,   D5,0,E5,0,   G5,0,0,0
L_4 = 4
        .byte   D5,0,B4,0,   G4,0,B4,0,   D5,0,0,0,    B4,0,0,0
L_5 = 5         # the middle, over F, G, Em and Am
        .byte   F5,0,0,E5,   D5,0,C5,0,   A4,0,0,0,    C5,0,D5,0
L_6 = 6
        .byte   D5,0,0,C5,   B4,0,G4,0,   B4,0,D5,0,   G5,0,0,0
L_7 = 7
        .byte   E5,0,0,D5,   B4,0,G4,0,   E4,0,G4,0,   B4,0,E5,0
L_8 = 8
        .byte   A4,0,0,0,    C5,0,E5,0,   A5,0,G5,0,   E5,0,0,0
L_9 = 9         # the ending: F, then G
        .byte   F5,0,E5,0,   C5,0,A4,0,   D5,0,B4,0,   G4,0,B4,0
L_10 = 10       # the last note
        .byte   E5,0,C5,0,   A4,0,0,0,    0,0,0,0,     0,0,0,0

B_AM = 11       # the bass
        .byte   A2,0,0,A2,   0,0,E2,0,    A2,0,0,A2,   0,0,E2,0
B_F = 12
        .byte   F2,0,0,F2,   0,0,C3,0,    F2,0,0,F2,   0,0,C3,0
B_C = 13
        .byte   C3,0,0,C3,   0,0,G2,0,    C3,0,0,C3,   0,0,G2,0
B_G = 14
        .byte   G2,0,0,G2,   0,0,D3,0,    G2,0,0,G2,   0,0,B2,0
B_EM = 15
        .byte   E2,0,0,E2,   0,0,B2,0,    E2,0,0,E2,   0,0,G2,0
B_FG = 16
        .byte   F2,0,0,F2,   0,0,C3,0,    G2,0,0,G2,   0,0,D3,0
B_END = 17
        .byte   A2,0,0,0,    0,0,0,0,     0,0,0,0,     0,0,0,0

AR_AM = 18      # the arpeggio: the chord's notes, up and down
        .byte   A4,C5,E5,C5, A4,C5,E5,C5, A4,C5,E5,C5, A4,C5,E5,C5
AR_F = 19
        .byte   F4,A4,C5,A4, F4,A4,C5,A4, F4,A4,C5,A4, F4,A4,C5,A4
AR_C = 20
        .byte   G4,C5,E5,C5, G4,C5,E5,C5, G4,C5,E5,C5, G4,C5,E5,C5
AR_G = 21
        .byte   G4,B4,D5,B4, G4,B4,D5,B4, G4,B4,D5,B4, G4,B4,D5,B4
AR_EM = 22
        .byte   E4,G4,B4,G4, E4,G4,B4,G4, E4,G4,B4,G4, E4,G4,B4,G4
AR_FG = 23
        .byte   F4,A4,C5,A4, F4,A4,C5,A4, G4,B4,D5,B4, G4,B4,D5,B4
