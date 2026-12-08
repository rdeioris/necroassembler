# Synth: play a lead over an arpeggio with the pad, and watch the SPU's own output on an
# oscilloscope. Voice 1 runs an arpeggio by itself (Am F C G, plucked sawtooth); voice 3 is the
# lead you play: Cross, Square, Triangle, Circle and R1 play A C D E G, up and down the d-pad
# change the octave, and letting go starts the note's release. L1 held sends both voices into the
# reverb (psx-spx's "Room" preset), R2 hits a noise snare on voice 5.
#
# The scope is real SPU data. The SPU writes the output of voices 1 and 3, sample by sample, into
# two 512-sample capture buffers in its own RAM (800h and C00h). Every frame the program reads the
# half the SPU is not writing by DMA (SPU_STAT bit 11 says which), finds a rising zero crossing so
# the wave stands still, and draws 128 samples as a GPU poly-line: green for voice 1, orange for
# voice 3. The boxes at the bottom are the five lead buttons, the three on the right the octave,
# the one at the top right the reverb.
#
# In the playground's debugger: run, play with the keys (Z A S X W for the notes, arrows, Q, R),
# then open the SPU tab: the voices' envelopes, the capture and reverb areas in the sound RAM
# strip, and ▶ plays what you played. The keyon and voiceend breakpoints stop at each note.
#
#   necro -t psx -o synth.exe examples/psx/synth.s

SPU_SAMPLES     = 0x1000        # where the waveforms go in sound RAM (after the capture buffers)
LEAD            = SPU_SAMPLES / 8           # sound RAM addresses are in 8-byte units
SAW             = LEAD + 2                  # a block is 16 bytes
CAPTURE_V1      = 0x800         # the capture buffers of voices 1 and 3: 512 samples each
CAPTURE_V3      = 0xc00
REVERB_BASE     = (0x80000 - 0x2800) / 8    # the reverb's work area: the last 10 KiB
STEP_FRAMES     = 6             # frames per step of the arpeggio
STEPS           = 32            # four chords of eight notes
SCOPE1          = 0x80100000    # the halves read back, 256 samples each
SCOPE3          = 0x80100200
BUFFER          = 0x80100400    # the waveforms are built here first
CENTRE1         = 70            # the traces' zero lines
CENTRE3         = 160
CNT             = 0xc000 | 0x3e00 | 0x80    # SPU on, unmuted, noise clock 3Eh, reverb on

VOICE           = 0xc00         # SPU voice registers, from IO: 16 bytes a voice
V_VOL_L         = 0
V_VOL_R         = 2
V_PITCH         = 4             # 1000h = 44100 samples a second
V_START         = 6             # start address (8-byte units)
V_ADSR1         = 8
V_ADSR2         = 10
V_REPEAT        = 14            # loop address
SPU_REVERB_VOL  = 0x1f801d84    # reverb output volume, left and right
SPU_NOISE_ON    = 0x1f801d94    # voices that play noise instead of their sample
SPU_REVERB_ON   = 0x1f801d98    # voices that feed the reverb
SPU_REVERB_BASE = 0x1f801da2    # the reverb's work area (8-byte units)
SPU_TRANSFER    = 0x1f801da6    # transfer address in sound RAM, 8-byte units
SPU_FIFO        = 0x1f801da8
SPU_TRANSFER_CT = 0x1f801dac
SPU_REVERB_CFG  = 0x1f801dc0    # 32 halfwords: the reverb's delays and gains

# registers kept across the frame
#   $s0  buffer being drawn: 0 (VRAM lines 0-239) or 1 (lines 240-479)
#   $s1  frames until the next step     $s2  step of the arpeggio
#   $s3  the buttons, 1 = pressed       $s4  last frame's buttons
#   $s5  octave: 0, 1 or 2              $s6  the lead's note (0: none)
#   $s7  voices to key on this frame    $fp  IO, the base of the hardware registers

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)   # no interrupts: the vertical blank is polled
        move    $s0, $zero
        li      $s1, 1
        move    $s2, $zero
        move    $s4, $zero
        li      $s5, 1
        move    $s6, $zero
        jal     gpu_init
        nop
        jal     pad_init
        nop
        jal     make_waves
        nop
        jal     spu_init
        nop

frame:  jal     vsync
        nop
        jal     swap
        nop
        jal     read_pad
        nop
        move    $s3, $v0
        move    $s7, $zero
        jal     arpeggio
        nop
        jal     lead
        nop
        jal     effects
        nop
        beqz    $s7, 1f                 # every note of this frame starts at once
        nop
        sh      $s7, SPU_KEY_ON-IO($fp)
1:      jal     scope_read
        nop

        jal     gpu_wait                # clear: GP0(02h) takes VRAM coordinates
        nop
        li      $t0, 0x02180c08         # very dark blue
        sw      $t0, GP0-IO($fp)
        subu    $t0, $zero, $s0
        andi    $t0, $t0, 240
        sll     $t0, $t0, 16
        sw      $t0, GP0-IO($fp)        # y << 16 | x
        li      $t0, (240 << 16) | 320
        sw      $t0, GP0-IO($fp)

        li      $a0, 0x60183010         # the zero lines
        li      $a1, (CENTRE1 << 16) | 32
        li      $a2, (1 << 16) | 256
        jal     rect
        nop
        li      $a0, 0x60101830
        li      $a1, (CENTRE3 << 16) | 32
        jal     rect
        nop
        li      $a0, SCOPE1             # the traces
        li      $a1, 0x4840ff60         # GP0(48h): a poly-line, green
        jal     draw_trace
        li      $a2, CENTRE1
        li      $a0, SCOPE3
        li      $a1, 0x4820a0ff         # orange
        jal     draw_trace
        li      $a2, CENTRE3
        jal     draw_ui
        nop

        move    $s4, $s3
        b       frame
        nop

# ---------------------------------------------------------------------------------- music

# Every STEP_FRAMES frames, the arpeggio's next note on voice 1.
arpeggio:
        addiu   $s1, $s1, -1
        bgtz    $s1, 9f
        move    $t7, $ra
        li      $s1, STEP_FRAMES
        la      $t5, arp
        addu    $t5, $t5, $s2
        lbu     $a0, 0($t5)
        jal     note_pitch
        nop
        sh      $v0, VOICE+1*16+V_PITCH($fp)
        ori     $s7, $s7, 2             # key on voice 1
        addiu   $s2, $s2, 1
        andi    $s2, $s2, STEPS-1
9:      jr      $t7
        nop

# The lead on voice 3: the first of the five buttons held picks the note, a new note keys the
# voice on (its attack), none held keys it off (its release). Up and down move the octave.
lead:   move    $t7, $ra
        nor     $t0, $s4, $zero
        and     $t0, $t0, $s3           # $t0: buttons pressed since the last frame
        andi    $t1, $t0, 0x10          # Up: an octave up, to 2 at most
        beqz    $t1, 1f
        sltiu   $t2, $s5, 2
        addu    $s5, $s5, $t2
1:      andi    $t1, $t0, 0x40          # Down: an octave down, to 0 at least
        beqz    $t1, 2f
        sltu    $t2, $zero, $s5
        subu    $s5, $s5, $t2
2:      la      $t5, lead_keys
        li      $t6, 5
        move    $a0, $zero              # $a0: the note, 0 if no button is held
3:      lhu     $t1, 0($t5)             # the button
        lhu     $t2, 2($t5)             # its note
        and     $t1, $t1, $s3
        bnez    $t1, 4f
        nop
        addiu   $t6, $t6, -1
        bnez    $t6, 3b
        addiu   $t5, $t5, 4
        b       5f
        nop
4:      sll     $t1, $s5, 3             # + (octave - 1) * 12
        sll     $t3, $s5, 2
        addu    $t1, $t1, $t3
        addu    $a0, $t2, $t1
        addiu   $a0, $a0, -12
5:      beq     $a0, $s6, 9f            # the same as last frame: nothing to do
        nop
        bnez    $a0, 6f
        move    $s6, $a0
        li      $t0, 8                  # let go: voice 3 to its release
        b       9f
        sh      $t0, SPU_KEY_OFF-IO($fp)
6:      jal     note_pitch
        nop
        sh      $v0, VOICE+3*16+V_PITCH($fp)
        ori     $s7, $s7, 8             # key on voice 3
9:      jr      $t7
        nop

# L1 held: voices 1 and 3 feed the reverb. R2 pressed: the snare on voice 5.
effects:
        andi    $t0, $s3, 0x400         # L1
        sltu    $t0, $zero, $t0
        subu    $t0, $zero, $t0         # all ones when held
        andi    $t0, $t0, 0x0a          # voices 1 and 3
        sh      $t0, SPU_REVERB_ON-IO($fp)
        nor     $t0, $s4, $zero
        and     $t0, $t0, $s3
        andi    $t0, $t0, 0x200         # R2, just pressed
        beqz    $t0, 1f
        nop
        ori     $s7, $s7, 0x20          # key on voice 5
1:      jr      $ra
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

# ---------------------------------------------------------------------------------- scope

# Reads the halves of the capture buffers the SPU is not writing into SCOPE1 and SCOPE3.
scope_read:
        move    $t7, $ra
        lhu     $t0, SPU_STAT-IO($fp)
        nop
        andi    $t0, $t0, 0x800         # bit 11: the SPU is writing the second halves
        sltiu   $t0, $t0, 1             # 1 if it is writing the first: read the second
        sll     $t3, $t0, 9             # $t3: 0 or 200h, the half to read
        addiu   $a0, $t3, CAPTURE_V1
        li      $a1, SCOPE1
        jal     spu_read
        nop
        addiu   $a0, $t3, CAPTURE_V3
        li      $a1, SCOPE3
        jal     spu_read
        nop
        jr      $t7
        nop

# Reads the 512 bytes of sound RAM at $a0 into RAM at $a1 by DMA 4: transfer mode 3 (DMA read),
# then 8 blocks of 16 words from the SPU. Uses $t0-$t1.
spu_read:
        srl     $t0, $a0, 3
        sh      $t0, SPU_TRANSFER-IO($fp)
        li      $t0, CNT | 0x30         # SPU_CNT bits 4-5: 3, DMA read
        sh      $t0, SPU_CNT-IO($fp)
1:      lhu     $t0, SPU_STAT-IO($fp)   # until SPU_STAT shows the mode
        li      $t1, 0x30
        andi    $t0, $t0, 0x30
        bne     $t0, $t1, 1b
        nop
        sw      $a1, D4_MADR-IO($fp)
        li      $t0, 0x00080010         # 8 blocks of 16 words
        sw      $t0, D4_BCR-IO($fp)
        li      $t0, 0x01000200         # to RAM, block mode, start
        sw      $t0, D4_CHCR-IO($fp)
2:      lw      $t0, D4_CHCR-IO($fp)
        lui     $t1, 0x0100
        and     $t0, $t0, $t1
        bnez    $t0, 2b                 # until the DMA is done
        nop
        li      $t0, CNT                # transfers off
        jr      $ra
        sh      $t0, SPU_CNT-IO($fp)

# Draws 128 of the 256 samples at $a0 as a poly-line, colour command $a1, around line $a2: from
# the first rising zero crossing in the first half, so a steady wave stands still. A sample of
# 7FFFh is 128 lines up.
draw_trace:
        move    $t7, $ra
        move    $t4, $zero              # $t4: the sample to start from
1:      sll     $t0, $t4, 1
        addu    $t0, $t0, $a0
        lh      $t1, 0($t0)
        lh      $t2, 2($t0)
        slt     $t1, $t1, $zero         # this sample below zero ...
        slt     $t2, $t2, $zero
        xori    $t2, $t2, 1             # ... and the next not
        and     $t1, $t1, $t2
        bnez    $t1, 2f
        addiu   $t4, $t4, 1
        sltiu   $t0, $t4, 128
        bnez    $t0, 1b
        nop
        li      $t4, 1                  # none: from the first sample
2:      addiu   $t4, $t4, -1            # (the loop counted one past it)
        jal     gpu_wait
        sll     $t4, $t4, 1
        sw      $a1, GP0-IO($fp)        # the command and colour
        addu    $t5, $a0, $t4           # $t5: the sample
        li      $t6, 32                 # $t6: x
3:      lh      $t1, 0($t5)
        addiu   $t5, $t5, 2
        sra     $t1, $t1, 8
        subu    $t1, $a2, $t1           # y = centre - sample / 256
        sll     $t1, $t1, 16
        jal     fifo_wait
        or      $t1, $t1, $t6
        sw      $t1, GP0-IO($fp)        # a vertex: y << 16 | x
        addiu   $t6, $t6, 2
        sltiu   $t0, $t6, 32 + 256
        bnez    $t0, 3b
        nop
        jal     fifo_wait
        lui     $t0, 0x5555
        ori     $t0, $t0, 0x5555        # the poly-line's end
        jr      $t7
        sw      $t0, GP0-IO($fp)

# The five lead buttons (lit while held), the octave and the reverb.
draw_ui:
        move    $t7, $ra
        la      $t5, lead_keys
        li      $t6, 40                 # $t6: x
1:      lhu     $t0, 0($t5)
        li      $a0, 0x60402818         # not held: dim
        and     $t0, $t0, $s3
        beqz    $t0, 2f
        nop
        li      $a0, 0x6020a0ff         # held: orange, like the lead's trace
2:      li      $a1, 206 << 16
        or      $a1, $a1, $t6
        li      $a2, (16 << 16) | 40
        jal     rect
        nop
        addiu   $t5, $t5, 4
        addiu   $t6, $t6, 50
        sltiu   $t0, $t6, 40 + 5 * 50
        bnez    $t0, 1b
        nop

        move    $t4, $zero              # the octaves, the lowest at the bottom
3:      li      $a0, 0x60402818
        bne     $t4, $s5, 4f
        nop
        li      $a0, 0x60e0e0e0         # the one played: white
4:      sll     $t0, $t4, 3             # y = 216 - octave * 8
        li      $t1, 216
        subu    $t0, $t1, $t0
        sll     $a1, $t0, 16
        ori     $a1, $a1, 296
        li      $a2, (6 << 16) | 16
        jal     rect
        nop
        addiu   $t4, $t4, 1
        sltiu   $t0, $t4, 3
        bnez    $t0, 3b
        nop

        andi    $t0, $s3, 0x400         # the reverb, while L1 is held
        li      $a0, 0x60402818
        beqz    $t0, 5f
        nop
        li      $a0, 0x60ff60c0         # purple
5:      li      $a1, (16 << 16) | 292
        li      $a2, (16 << 16) | 16
        jal     rect
        nop
        jr      $t7
        nop

# A rectangle: GP0(60h) colour $a0, top left $a1 (y << 16 | x), size $a2 (h << 16 | w).
# Uses $t8-$t9 only.
rect:   lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x0400
        and     $t9, $t9, $t8
        beqz    $t9, rect
        nop
        sw      $a0, GP0-IO($fp)
        sw      $a1, GP0-IO($fp)
        jr      $ra
        sw      $a2, GP0-IO($fp)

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
        lw      $t0, DPCR-IO($fp)
        lui     $t1, 0x0008             # DPCR bit 19: DMA 4 (SPU) on
        or      $t0, $t0, $t1
        sw      $t0, DPCR-IO($fp)
        li      $t0, 0xc000             # SPU_CNT: SPU on, not muted
        sh      $t0, SPU_CNT-IO($fp)
        li      $t0, 0x3fff             # main volume, left and right
        sh      $t0, SPU_MAIN_VOL_L-IO($fp)
        sh      $t0, SPU_MAIN_VOL_R-IO($fp)
        li      $t0, 0x3000             # how loud the reverb comes back
        sh      $t0, SPU_REVERB_VOL-IO($fp)
        sh      $t0, SPU_REVERB_VOL+2-IO($fp)
        sh      $zero, SPU_REVERB_ON-IO($fp)
        sh      $zero, SPU_REVERB_ON+2-IO($fp)
        li      $t0, 0x20               # voice 5 plays noise
        sh      $t0, SPU_NOISE_ON-IO($fp)
        sh      $zero, SPU_NOISE_ON+2-IO($fp)
        li      $t0, REVERB_BASE
        sh      $t0, SPU_REVERB_BASE-IO($fp)
        la      $t0, room               # the reverb's 32 settings
        addiu   $t1, $fp, SPU_REVERB_CFG-IO
        li      $t2, 32
1:      lhu     $t3, 0($t0)
        addiu   $t0, $t0, 2
        sh      $t3, 0($t1)
        addiu   $t2, $t2, -1
        bnez    $t2, 1b
        addiu   $t1, $t1, 2

        # The waveforms to sound RAM: the transfer address, up to 32 halfwords into the
        # FIFO, then transfer mode 1 (manual write) until the busy flag drops. Transfer
        # control 4 is the normal one, and SPU_STAT bit 11 needs it.
        li      $t0, 4
        sh      $t0, SPU_TRANSFER_CT-IO($fp)
        li      $t0, LEAD
        sh      $t0, SPU_TRANSFER-IO($fp)
        li      $t0, BUFFER
        li      $t1, 32 / 2             # two blocks, in halfwords
2:      lhu     $t2, 0($t0)
        addiu   $t0, $t0, 2
        addiu   $t1, $t1, -1
        bnez    $t1, 2b
        sh      $t2, SPU_FIFO-IO($fp)
        li      $t0, 0xc010             # SPU_CNT: transfer mode 1
        sh      $t0, SPU_CNT-IO($fp)
3:      lhu     $t0, SPU_STAT-IO($fp)
        nop
        andi    $t0, $t0, 0x400         # SPU_STAT bit 10: transfer busy
        bnez    $t0, 3b
        nop
        li      $t0, CNT                # transfers off, the noise clock, reverb on
        sh      $t0, SPU_CNT-IO($fp)

        # the voices: volume, waveform and envelope
        la      $t0, voices
        li      $t2, 3
4:      lhu     $t1, 0($t0)             # the voice
        lhu     $t3, 2($t0)
        lhu     $t4, 4($t0)
        lhu     $t5, 6($t0)
        lhu     $t6, 8($t0)
        sll     $t1, $t1, 4
        addu    $t1, $t1, $fp
        sh      $t3, VOICE+V_VOL_L($t1)
        sh      $t3, VOICE+V_VOL_R($t1)
        sh      $t4, VOICE+V_START($t1)
        sh      $t4, VOICE+V_REPEAT($t1)
        sh      $t5, VOICE+V_ADSR1($t1)
        sh      $t6, VOICE+V_ADSR2($t1)
        li      $t3, 0x1000
        sh      $t3, VOICE+V_PITCH($t1)
        addiu   $t2, $t2, -1
        bnez    $t2, 4b
        addiu   $t0, $t0, 10
        jr      $ra
        nop

# ---------------------------------------------------------------------------------- pad

# SIO0 at the pads' speed: 250 kHz, 8 bits.
pad_init:
        li      $t0, 0x40               # JOY_CTRL bit 6: reset the port
        sh      $t0, JOY_CTRL-IO($fp)
        li      $t0, 0x000d             # JOY_MODE: baud factor 1, 8 bits
        sh      $t0, JOY_MODE-IO($fp)
        li      $t0, 0x0088             # JOY_BAUD: 33.8688 MHz / 88h = 250 kHz
        sh      $t0, JOY_BAUD-IO($fp)
        jr      $ra
        sh      $zero, JOY_CTRL-IO($fp)

# Reads the pad in port 1: the buttons in $v0, 1 = pressed (0 when there is no pad).
read_pad:
        move    $t6, $ra
        li      $t0, 0x1003             # JOY_CTRL: transmit, /JOY low (select port 1), /ACK
        sh      $t0, JOY_CTRL-IO($fp)   # interrupt (it only sets I_STAT bit 7: masked)
        li      $t0, 2000               # give the pad time to notice
1:      bnez    $t0, 1b
        addiu   $t0, $t0, -1
        jal     exchange
        li      $a0, 0x01               # 01h: for a controller
        jal     exchange
        li      $a0, 0x42               # 42h: read the buttons; the answer is the type
        move    $t5, $v0                # (41h: digital pad)
        jal     exchange
        li      $a0, 0                  # 5Ah
        jal     exchange
        li      $a0, 0                  # buttons 0-7
        move    $t4, $v0
        jal     exchange
        li      $a0, 0                  # buttons 8-15
        sh      $zero, JOY_CTRL-IO($fp) # deselect
        sll     $v0, $v0, 8
        or      $v0, $v0, $t4
        xori    $v0, $v0, 0xffff        # 1 = pressed
        li      $t0, 0x41
        beq     $t5, $t0, 1f
        nop
        move    $v0, $zero              # not a digital pad
1:      jr      $t6
        nop

# Sends $a0 to the pad and returns its answer in $v0. Every byte goes both ways at once.
exchange:
        lw      $t0, JOY_STAT-IO($fp)   # bit 0: ready to send
        nop
        andi    $t0, $t0, 1
        beqz    $t0, exchange
        nop
        sb      $a0, JOY_DATA-IO($fp)
        li      $t1, 5000               # bit 1: a byte received (or give up: no pad)
1:      lw      $t0, JOY_STAT-IO($fp)
        addiu   $t1, $t1, -1
        beqz    $t1, 2f
        andi    $t0, $t0, 2
        beqz    $t0, 1b
        nop
2:      lbu     $v0, JOY_DATA-IO($fp)
        lhu     $t0, JOY_CTRL-IO($fp)   # JOY_CTRL bit 4: acknowledge
        nop
        ori     $t0, $t0, 0x10
        sh      $t0, JOY_CTRL-IO($fp)
        li      $t0, 500                # the pad pulls /ACK after each byte: wait for it
3:      bnez    $t0, 3b
        addiu   $t0, $t0, -1
        jr      $ra
        nop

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
        jal     gpu_wait
        nop
        li      $t0, 0xe1000600         # GP0(E1h): dither, may draw on the shown area
        jr      $t6
        sw      $t0, GP0-IO($fp)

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

# Waits until the GPU takes a new command: GPUSTAT bit 26. Uses $t8-$t9 only.
gpu_wait:
        lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x0400
        and     $t9, $t9, $t8
        beqz    $t9, gpu_wait
        nop
        jr      $ra
        nop

# Waits until there is room in the GPU's FIFO for a word: GPUSTAT bit 28. Uses $t8-$t9 only.
fifo_wait:
        lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x1000
        and     $t9, $t9, $t8
        beqz    $t9, fifo_wait
        nop
        jr      $ra
        nop

# --------------------------------------------------------------------------------- data

        .align  2
# voice, volume, waveform, ADSR1, ADSR2
voices: .half   1, 0x2400, SAW, 0x000f, 0xcb00      # the arpeggio: a plucked sawtooth that
                                                    # fades out (exponential sustain down)
        .half   3, 0x3000, LEAD, 0x280f, 0x1fed     # the lead: a soft linear attack, held
                                                    # while the key is (sustain rate all ones:
                                                    # it never moves), an exponential release
        .half   5, 0x1800, LEAD, 0x000f, 0xca00     # the snare: noise, a quick fade

# button, note (MIDI numbering): A4 C5 D5 E5 G5, at octave 1
lead_keys:
        .half   0x4000, 69              # Cross
        .half   0x8000, 72              # Square
        .half   0x1000, 74              # Triangle
        .half   0x2000, 76              # Circle
        .half   0x0800, 79              # R1

# the reverb (SPU registers 1C0h-1FFh): psx-spx's "Room" preset
room:   .half   0x007d, 0x005b, 0x6d80, 0x54b8, 0xbed0, 0x0000, 0x0000, 0xba80
        .half   0x5800, 0x5300, 0x04d6, 0x0333, 0x03f0, 0x0227, 0x0374, 0x01ef
        .half   0x0334, 0x01b5, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000
        .half   0x0000, 0x0000, 0x01b4, 0x0136, 0x00b8, 0x005c, 0x8000, 0x8000

# SPU pitch of C4..B4 for a 28-sample waveform: f * 28 * 4096 / 44100, 5 octaves up
pitches:
        .half   680, 721, 764, 809, 857, 908, 962, 1019, 1080, 1144, 1212, 1284

# the arpeggio, eight notes a chord: Am, F, C, G
arp:    .byte   57, 60, 64, 69, 64, 60, 57, 60
        .byte   53, 57, 60, 65, 60, 57, 53, 57
        .byte   48, 52, 55, 60, 55, 52, 48, 52
        .byte   55, 59, 62, 67, 62, 59, 55, 59
