# A rotating cube with music, for the Wii, drawn by its GPU.
#
#       necro -t wii -o cube.dol examples/wii/cube.s
#
# Everything the GPU (GX) does is set by commands that the CPU writes to the write-gather
# pipe at 0xCC008000, which collects them 32 bytes at a time into a FIFO in RAM that the
# command processor reads. The commands load three kinds of registers: those of the command
# processor itself (the vertex format), of the transform unit (matrices, viewport,
# projection, colour channels) and of the rasterizer and pixel engine (TEV, depth test,
# scissor, copies). The data macros bp, cp and xf below build them.
#
# Every frame the CPU works out a rotation matrix from a sine table, read with paired-single
# quantized loads that turn 16-bit integers into floats, and loads it into the transform
# unit. The GPU draws a sky behind everything and the cube as six quads whose corner colours
# blend across the faces, the depth buffer hiding the faces at the back. The picture is then
# copied from the GPU's embedded frame buffer to one of two frame buffers in RAM while the
# video interface shows the other.
#
# The music is the PlayStation demo's song (examples/psx/cube.s), but here the CPU makes
# the sound: a sawtooth bass, a square-wave arpeggio, a triangle lead from the second time
# round, a kick whose pitch falls, and snare and hi-hat from a noise generator, mixed at
# 48 kHz into a ring buffer that the audio interface plays by DMA. On every kick the cube
# jumps towards the viewer and the sky flashes.
#
# The program uses no SDK: it sets up the GPU, video and audio itself and never returns.
# Writing to HID4, a register only the Wii's Broadway has, is how Dolphin tells a Wii
# program from a GameCube one.

S               = 70            # half the side of the cube
DIST            = 440           # distance of the cube
STEP_TICKS      = 352           # 16-sample ticks per 16th note: 128 BPM at 48 kHz

XFB0            = 0x00800000    # the two frame buffers (physical addresses), 640x480 YUV
XFB1            = 0x00900000
SOUND           = 0x00a00000    # the audio ring buffer: two halves of 512 stereo samples
SOUND_BLOCKS    = 128           # its size in 32-byte blocks
FIFO            = 0x00b00000    # the GPU command FIFO
FIFO_SIZE       = 0x40000
CACHED          = 0x80000000    # where RAM appears, through the cache
UNCACHED        = 0xc0000000    # and without it

PE_TOKEN        = 0x100e        # pixel engine: the last token the GPU reached, from HW
AI_DMA_LEFT     = 0x503a        # audio DMA: 32-byte blocks still to play

# state kept in registers by the main loop
#   r26  HW, the base of the hardware registers    r29  angle around x (8.8 bits)
#   r27  kick "pump", 0..32                         r30  frame number
#   r28  angle around y                             r31  the write-gather pipe
HW              = 0xcc000000

# ------------------------------------------------------------------------ GPU commands

# a register of the rasterizer and pixel engine ("blitting processor"): 8-bit number,
# 24-bit value
.macro bp reg, value
        .byte   0x61, reg, (value) >> 16, ((value) >> 8) & 0xff, (value) & 0xff
.endmacro

# a register of the command processor
.macro cp reg, value
        .byte   0x08, reg
        .long   value
.endmacro

# count registers of the transform unit from addr on: the values follow
.macro xf addr, count
        .byte   0x10
        .long   (((count) - 1) << 16) | (addr)
.endmacro

start:  mfmsr   r3
        rlwinm  r3, r3, 0, 17, 15       # MSR[EE] off: no interrupts, everything is polled
        ori     r3, r3, 0x2000          # MSR[FP] on
        mtmsr   r3
        isync
        mfspr   r3, HID4                # Broadway only: makes this a Wii program
        mtspr   HID4, r3
        mfspr   r3, HID2
        oris    r3, r3, 0xe000          # quantized loads, write gathering, paired singles
        mtspr   HID2, r3
        lis     r3, 0x0007              # GQR1: 16-bit integers, unscaled
        ori     r3, r3, 0x0007
        mtspr   GQR1, r3
        lis     r3, 0x0c07              # GQR2: 16-bit integers loaded divided by 4096
        mtspr   GQR2, r3
        lis     r3, 0x0c00              # the write-gather pipe's address
        ori     r3, r3, 0x8000
        mtspr   WPAR, r3
        isync
        lis     r1, 0x8070              # a stack below the frame buffers
        stwu    r1, -32(r1)
        lis     r26, HW@h
        lis     r31, GX_FIFO@h
        ori     r31, r31, GX_FIFO@l
        li      r0, 0
        stw     r0, 0x3004(r26)         # PI_INTMR: no interrupts

        # video interface: 640x480 interlaced NTSC, showing XFB0
        lis     r5, vi_setup@ha
        addi    r5, r5, vi_setup@l
        addi    r6, r26, 0x2000
        li      r7, 0
vi_copy:
        lwzx    r8, r5, r7
        stwx    r8, r6, r7
        addi    r7, r7, 4
        cmpwi   r7, vi_setup_end - vi_setup
        blt     vi_copy

        # a black picture until the GPU has drawn the first one
        lis     r3, (UNCACHED + XFB0)@h
        lis     r4, (640 * 480 / 2)@h
        ori     r4, r4, (640 * 480 / 2)@l
        mtctr   r4
        lis     r0, 0x1080              # Y Cb Y Cr: black
        ori     r0, r0, 0x1080
black:  stw     r0, 0(r3)
        addi    r3, r3, 4
        bdnz    black

        # audio: a silent ring buffer, played over and over by DMA at 48 kHz
        lis     r3, (UNCACHED + SOUND)@h
        li      r4, SOUND_BLOCKS * 8
        mtctr   r4
        li      r0, 0
clear_sound:
        stw     r0, 0(r3)
        addi    r3, r3, 4
        bdnz    clear_sound
        li      r0, SOUND >> 16
        sth     r0, 0x5030(r26)         # DMA start address
        li      r0, SOUND & 0xffff
        sth     r0, 0x5032(r26)
        li      r0, SOUND_BLOCKS
        ori     r0, r0, 0x8000          # its length, and go
        sth     r0, 0x5036(r26)
        li      r0, 0
        stw     r0, 0x6c00(r26)         # AI_CR: DMA at 48 kHz

        # the GPU's FIFO: the command processor reads what the CPU's write-gather pipe
        # puts there
        li      r0, 0
        sth     r0, 2(r26)              # CP_CR: stop
        lis     r5, cp_fifo@ha
        addi    r5, r5, cp_fifo@l
cp_regs:
        lhz     r6, 0(r5)               # register, value
        lhz     r7, 2(r5)
        addi    r5, r5, 4
        sthx    r7, r26, r6
        cmpwi   r6, 0
        bne     cp_regs
        lis     r3, FIFO@h
        stw     r3, 0x300c(r26)         # PI_FIFO_BASE, END and the write pointer
        lis     r4, (FIFO + FIFO_SIZE - 4)@h
        ori     r4, r4, (FIFO + FIFO_SIZE - 4)@l
        stw     r4, 0x3010(r26)
        stw     r3, 0x3014(r26)
        li      r0, 0x11                # CP_CR: read the FIFO, linked to the CPU's writes
        sth     r0, 2(r26)

        lis     r4, gx_setup@ha
        addi    r4, r4, gx_setup@l
        li      r5, gx_setup_end - gx_setup
        bl      gp_copy
        bl      gp_flush

        li      r27, 0
        li      r28, 0
        li      r29, 0
        li      r30, 1                  # frame 1: the token register starts at 0

frame:  # the pump: 32 on a kick, then fading
        lis     r3, synth@ha
        addi    r3, r3, synth@l
        lwz     r4, KICKED(r3)
        cmpwi   r4, 0
        beq     fade
        li      r27, 32
        li      r4, 0
        stw     r4, KICKED(r3)
        b       turn
fade:   addi    r4, r27, 3              # pump -= (pump + 3) / 4
        srwi    r4, r4, 2
        subf    r27, r4, r27

turn:   # rotation: the angles turn at different speeds
        addi    r29, r29, 0x0c0
        addi    r28, r28, 0x150
        lis     r5, sine@ha
        addi    r5, r5, sine@l
        rlwinm  r6, r29, 25, 23, 30     # (angle >> 8 & 255) * 2: offset in the table
        psq_lx  f1, r5, r6, 1, 2        # sin x
        addi    r6, r6, 128             # a quarter turn on: cos x
        andi.   r6, r6, 510
        psq_lx  f2, r5, r6, 1, 2
        rlwinm  r6, r28, 25, 23, 30
        psq_lx  f3, r5, r6, 1, 2        # sin y
        addi    r6, r6, 128
        andi.   r6, r6, 510
        psq_lx  f4, r5, r6, 1, 2        # cos y

        # the matrix: around y, then around x, then away from the viewer (who looks
        # towards -z), nearer after a kick
        #   cy       0    sy      0
        #   sx sy    cx   -sx cy  0
        #   -cx sy   sx   cx cy   4 pump - DIST
        fmuls   f5, f1, f3
        fmuls   f6, f1, f4
        fneg    f6, f6
        fmuls   f7, f2, f3
        fneg    f7, f7
        fmuls   f8, f2, f4
        sth     r27, 8(r1)
        psq_l   f9, 8(r1), 1, 1         # the pump as a float
        lis     r5, consts@ha
        addi    r5, r5, consts@l
        lfs     f0, 0(r5)               # 0
        lfs     f10, 4(r5)              # 4
        lfs     f11, 8(r5)              # DIST
        fmsubs  f9, f9, f10, f11
        li      r0, 0x10                # XF: position matrix 0, 12 values
        stb     r0, 0(r31)
        lis     r0, 11
        stw     r0, 0(r31)
        stfs    f4, 0(r31)
        stfs    f0, 0(r31)
        stfs    f3, 0(r31)
        stfs    f0, 0(r31)
        stfs    f5, 0(r31)
        stfs    f2, 0(r31)
        stfs    f6, 0(r31)
        stfs    f0, 0(r31)
        stfs    f7, 0(r31)
        stfs    f1, 0(r31)
        stfs    f8, 0(r31)
        stfs    f9, 0(r31)

        # the sky, its top brighter after a kick
        lis     r4, sky_start@ha
        addi    r4, r4, sky_start@l
        li      r5, sky_start_end - sky_start
        bl      gp_copy
        slwi    r6, r27, 2              # pump * 4 added to red and green
        slwi    r7, r6, 24
        slwi    r6, r6, 16
        or      r6, r6, r7
        lis     r4, sky@ha
        addi    r4, r4, sky@l
        li      r5, 4
        mtctr   r5
sky_corner:
        lha     r7, 4(r4)               # x, y, z
        sth     r7, 0(r31)
        lha     r7, 6(r4)
        sth     r7, 0(r31)
        lha     r7, 8(r4)
        sth     r7, 0(r31)
        lwz     r7, 0(r4)               # colour, flashing if the corner says so
        lha     r8, 10(r4)
        mullw   r8, r8, r6
        add     r7, r7, r8
        stw     r7, 0(r31)
        addi    r4, r4, 12
        bdnz    sky_corner

        # the cube
        lis     r4, cube@ha
        addi    r4, r4, cube@l
        li      r5, cube_end - cube
        bl      gp_copy

        # copy the picture to the frame buffer not on screen, clearing it for the next
        # frame, and leave the frame number as a token to know when that is done
        rlwinm  r4, r30, 15, 16, 16     # (frame & 1) * 0x8000: XFB1 >> 5 - XFB0 >> 5
        lis     r3, 0x4b00 | (XFB0 >> 21)
        or      r3, r3, r4
        bl      gp_bp
        lis     r3, 0x5200
        ori     r3, r3, 0x4803          # to the frame buffer, clear, clamp top and bottom
        bl      gp_bp
        clrlwi  r4, r30, 16
        lis     r3, 0x4700
        or      r3, r3, r4
        bl      gp_bp
        bl      gp_flush

wait_gpu:
        bl      audio_poll
        lhz     r3, PE_TOKEN(r26)
        clrlwi  r4, r30, 16
        cmpw    r3, r4
        bne     wait_gpu

        # wait for the next field: the display interrupts DI0 (half-way down the frame)
        # and DI1 (at its top) each come once a frame, so one of them comes once a field
        lwz     r3, 0x2030(r26)         # clear both flags
        clrlwi  r3, r3, 1
        stw     r3, 0x2030(r26)
        lwz     r3, 0x2034(r26)
        clrlwi  r3, r3, 1
        stw     r3, 0x2034(r26)
wait_field:
        bl      audio_poll
        lwz     r3, 0x2030(r26)
        lwz     r4, 0x2034(r26)
        or      r3, r3, r4
        andis.  r3, r3, 0x8000
        beq     wait_field

        # show the new picture: its even lines start at TFBL, the odd ones a line later
        rlwinm  r4, r30, 15, 16, 16
        lis     r3, 0x1000 | (XFB0 >> 21)
        or      r3, r3, r4
        stw     r3, 0x201c(r26)
        addi    r3, r3, 1280 >> 5
        stw     r3, 0x2024(r26)
        addi    r30, r30, 1
        b       frame

# Writes the r5 bytes at r4 to the write-gather pipe.
gp_copy:
        mtctr   r5
gp_byte:
        lbz     r0, 0(r4)
        addi    r4, r4, 1
        stb     r0, 0(r31)
        bdnz    gp_byte
        blr

# Loads a BP register: number and value in r3.
gp_bp:  li      r0, 0x61
        stb     r0, 0(r31)
        stw     r3, 0(r31)
        blr

# Pushes what is still in the write-gather pipe to the FIFO, with 32 bytes of NOPs.
gp_flush:
        li      r0, 0
        li      r3, 8
        mtctr   r3
gp_nop: stw     r0, 0(r31)
        bdnz    gp_nop
        blr

# ------------------------------------------------------------------------------- audio

# Called often: when the audio DMA has moved on to the half of the ring buffer that was
# filled last, fills the other half. Uses r3-r13 and keeps the others.
audio_poll:
        lhz     r4, AI_DMA_LEFT(r26)
        lis     r12, synth@ha
        addi    r12, r12, synth@l
        lwz     r6, FILLED(r12)
        li      r7, 1                   # the half playing: the second once half the
        cmplwi  r4, SOUND_BLOCKS / 2    # blocks are left
        ble     playing
        li      r7, 0
playing:
        cmpw    r6, r7
        bnelr                           # the other half is ready
        xori    r7, r7, 1
        stw     r7, FILLED(r12)
        stwu    r1, -96(r1)
        mflr    r0
        stw     r0, 100(r1)
        stmw    r14, 8(r1)
        lmw     r14, 0(r12)             # the voices, see synth
        lis     r3, (CACHED + SOUND)@h
        slwi    r7, r7, 11
        add     r3, r3, r7
        mr      r13, r3
        li      r4, 32                  # 32 ticks of 16 samples

tick:   subic.  r29, r29, 1             # time for the next step of the song?
        bne     envelopes
        bl      step
        li      r29, STEP_TICKS
envelopes:                              # everything fades: amp -= amp >> n
        srwi    r6, r16, 9
        subf    r16, r6, r16
        srwi    r6, r19, 8
        subf    r19, r6, r19
        srwi    r6, r22, 10
        subf    r22, r6, r22
        srwi    r6, r25, 8
        subf    r25, r6, r25
        srwi    r6, r24, 9              # and the kick's pitch falls
        subf    r24, r6, r24
        srwi    r6, r26, 7
        subf    r26, r6, r26
        srwi    r6, r27, 5
        subf    r27, r6, r27
        li      r5, 16
        mtctr   r5

sample: srawi   r6, r14, 16             # bass: sawtooth
        mullw   r6, r6, r16
        srawi   r6, r6, 15
        add     r14, r14, r15
        srawi   r7, r23, 31             # kick: triangle (the phase folded over)
        xor     r7, r23, r7
        srwi    r7, r7, 15
        addi    r7, r7, -32768
        mullw   r7, r7, r25
        srawi   r7, r7, 15
        add     r6, r6, r7
        add     r23, r23, r24
        slwi    r7, r28, 13             # noise: xorshift
        xor     r28, r28, r7
        srwi    r7, r28, 17
        xor     r28, r28, r7
        slwi    r7, r28, 5
        xor     r28, r28, r7
        srawi   r7, r28, 16
        mullw   r8, r7, r26             # snare: noise
        srawi   r8, r8, 15
        add     r6, r6, r8
        subf    r8, r30, r7             # hi-hat: the noise's changes only, for a hiss
        mr      r30, r7
        srawi   r8, r8, 1
        mullw   r8, r8, r27
        srawi   r8, r8, 15
        add     r6, r6, r8
        srawi   r7, r17, 31             # arpeggio: square, +amp or -amp
        xor     r8, r19, r7
        subf    r8, r7, r8
        add     r17, r17, r18
        srawi   r9, r20, 31             # lead: triangle
        xor     r9, r20, r9
        srwi    r9, r9, 15
        addi    r9, r9, -32768
        mullw   r9, r9, r22
        srawi   r9, r9, 15
        add     r20, r20, r21
        srawi   r10, r9, 1              # the arpeggio on the left, the lead on the right
        add     r10, r10, r8
        add     r10, r10, r6
        srawi   r11, r8, 1
        add     r11, r11, r9
        add     r11, r11, r6
        sth     r10, 0(r3)
        sth     r11, 2(r3)
        addi    r3, r3, 4
        bdnz    sample
        subic.  r4, r4, 1
        bne     tick

        stmw    r14, 0(r12)
        li      r4, 2048 / 32           # write the new half back to RAM for the DMA
        mtctr   r4
flush_sound:
        dcbst   0, r13
        addi    r13, r13, 32
        bdnz    flush_sound
        sync
        lmw     r14, 8(r1)
        lwz     r0, 100(r1)
        mtlr    r0
        addi    r1, r1, 96
        blr

# The next step of the song (r31): starts the notes and drums on it.
step:   mflr    r13
        lis     r6, song@ha
        addi    r6, r6, song@l
        add     r6, r6, r31
        lbz     r7, 0(r6)               # bass
        cmpwi   r7, 0
        beq     step_arp
        bl      note_inc
        mr      r15, r8
        li      r16, 6000
step_arp:
        lbz     r7, SONG_STEPS(r6)
        cmpwi   r7, 0
        beq     step_lead
        bl      note_inc
        mr      r18, r8
        li      r19, 3000
step_lead:
        lwz     r9, LOOPS(r12)          # the lead joins the second time round
        cmpwi   r9, 0
        beq     step_drums
        lbz     r7, 2*SONG_STEPS(r6)
        cmpwi   r7, 0
        beq     step_drums
        bl      note_inc
        mr      r21, r8
        li      r22, 5000
step_drums:
        lbz     r7, 3*SONG_STEPS(r6)
        andi.   r8, r7, KICK
        beq     step_snare
        lis     r24, KICK_INC@h         # about 150 Hz, falling
        ori     r24, r24, KICK_INC@l
        lis     r23, 0x4000             # the triangle starts at 0
        li      r25, 9000
        li      r8, 1
        stw     r8, KICKED(r12)
step_snare:
        andi.   r8, r7, SNARE
        beq     step_hat
        li      r26, 4000
step_hat:
        andi.   r8, r7, HAT
        beq     step_next
        li      r27, 2500
step_next:
        addi    r31, r31, 1
        andi.   r31, r31, SONG_STEPS - 1
        bne     step_done
        lwz     r9, LOOPS(r12)
        addi    r9, r9, 1
        stw     r9, LOOPS(r12)
step_done:
        mtlr    r13
        blr

# The phase increment of note r7 (MIDI numbering, C4 = 60) in r8: the increments of the
# octave from C10, shifted by octave.
note_inc:
        li      r9, 12
        divwu   r10, r7, r9             # octave
        mullw   r11, r10, r9
        subf    r11, r11, r7            # note in the octave
        slwi    r11, r11, 2
        lis     r9, increments@ha
        addi    r9, r9, increments@l
        lwzx    r8, r9, r11
        subfic  r10, r10, 10
        srw     r8, r8, r10
        blr

# ---------------------------------------------------------------------------------- data

        .align  2
# The synthesizer: loaded into r14-r31 while it runs, phases and increments are fractions
# of a turn in 32 bits, amplitudes up to 32767.
synth:  .long   0, 0, 0                 # r14-r16  bass: phase, increment, amplitude
        .long   0, 0, 0                 # r17-r19  arpeggio
        .long   0, 0, 0                 # r20-r22  lead
        .long   0, 0, 0                 # r23-r25  kick
        .long   0, 0                    # r26-r27  snare and hi-hat amplitude
        .long   0x12345678              # r28      noise generator
        .long   1                       # r29      ticks until the next step
        .long   0                       # r30      last noise value
        .long   0                       # r31      song step
LOOPS = 72                              # times the song has played
FILLED = 76                             # half of the ring buffer filled last
KICKED = 80                             # set on a kick, for the picture
        .long   0, 0, 0

# phase increments of C10..B10 at 48 kHz: f * 2^32 / 48000
increments:
        .long   749115498, 793660223, 840853716, 890853480, 943826385, 999949222
        .long   1059409297, 1122405052, 1189146729, 1259857073, 1334772074, 1414141751
KICK_INC = 13421773                     # 150 Hz

consts: .float  0, 4, DIST

# Video interface registers from 0xCC002000: 640x480 interlaced NTSC timing, the frame
# buffer (the even lines at XFB0, the odd ones a line of 1280 bytes later) and the vblank
# interrupt, polled.
vi_setup:
        .long   0x0f060001, 0x476901ad, 0x02ea5140, 0x00030018
        .long   0x00020019, 0x410c410c, 0x40ed40ed
        .long   0x10000000 | (XFB0 >> 5), 0
        .long   0x10000000 | ((XFB0 + 1280) >> 5), 0
        .long   0, 0x110701ae, 0x10010001, 0x00010001, 0x00010001
        .long   0, 0, 0x28500100, 0x1ae771f0, 0x0db4a574, 0x00c1188e
        .long   0xc4c0cbe2, 0xfcecdecf, 0x13130f08, 0x00080c0f
        .long   0x00ff0000, 0, 0x02800000, 0x000000ff, 0x00ff00ff, 0x00ff00ff
vi_setup_end:

# Command processor registers (offset from HW, value) for the FIFO, ending at offset 0.
cp_fifo:
        .half   0x20, FIFO & 0xffff, 0x22, FIFO >> 16                   # base
        .half   0x24, (FIFO + FIFO_SIZE - 4) & 0xffff, 0x26, (FIFO + FIFO_SIZE - 4) >> 16
        .half   0x28, (FIFO_SIZE - 0x4000) & 0xffff, 0x2a, (FIFO_SIZE - 0x4000) >> 16
        .half   0x2c, (FIFO_SIZE / 2) & 0xffff, 0x2e, (FIFO_SIZE / 2) >> 16
        .half   0x30, 0, 0x32, 0                                         # nothing in it
        .half   0x34, FIFO & 0xffff, 0x36, FIFO >> 16                   # write pointer
        .half   0x38, FIFO & 0xffff, 0x3a, FIFO >> 16                   # read pointer
        .half   0, 0

# The GPU set up once.
gx_setup:
        # vertices: x, y, z as 16-bit integers and an RGBA colour, sent directly
        cp      0x50, 0x00002200        # VCD_LO: position and colour 0, direct
        cp      0x60, 0                 # VCD_HI: no texture coordinates
        cp      0x70, 0x40016007        # VAT_A, format 0: xyz s16, colour RGBA8888
        cp      0x80, 0x80000000        # VAT_B
        cp      0x90, 0                 # VAT_C
        cp      0x30, 0                 # matrix indexes
        cp      0x40, 0
        xf      0x1008, 1               # a colour per vertex
        .long   1
        xf      0x1009, 1               # one colour channel
        .long   1
        xf      0x100e, 1               # colour 0: from the vertex, no lighting
        .long   1
        xf      0x1010, 1               # alpha 0: likewise
        .long   1
        xf      0x1018, 2               # matrix indexes
        .long   0, 0
        xf      0x103f, 1               # no texture coordinates
        .long   0
        # viewport: scale and offset of x, y and z (the GPU's coordinates start at 342)
        xf      0x101a, 6
        .float  320, -240, 16777215, 342 + 320, 342 + 240, 16777215
        # perspective: x and y scaled as the PlayStation demo's, near 100, far 1000
        xf      0x1020, 7
        .float  1.25, 0, 1.6667, 0, -0.11111, -111.111
        .long   0
        # position matrix 1 (index 3): identity, for the sky
        xf      12, 12
        .float  1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0

        bp      0x00, 0x000010          # GEN_MODE: one colour channel, one TEV stage
        bp      0x01, 0x666666          # sample positions: the pixel centre
        bp      0x02, 0x666666
        bp      0x03, 0x666666
        bp      0x04, 0x666666
        bp      0x20, 0x156156          # scissor: 342,342
        bp      0x21, 0x3d5335          #       to 981,821
        bp      0x59, 0x02acab          # scissor offset: 342/2, 342/2
        bp      0x28, 0x3bf03f          # TEV stage 0 takes colour 0, no texture
        bp      0xc0, 0x08fffa          # TEV colour: the rasterized colour, clamped
        bp      0xc1, 0x08ffd0          # TEV alpha: likewise
        bp      0xf6, 0x000004          # swap table 0: r, g
        bp      0xf7, 0x00000e          #               b, a
        bp      0xf3, 0x3f0000          # alpha test: always passes
        bp      0x40, 0x000017          # depth: test (less or equal) and update
        bp      0x41, 0x000018          # colour and alpha updates, no blending
        bp      0x42, 0
        bp      0x43, 0x000040          # RGB8 and 24-bit Z, depth test before texturing
        bp      0x49, 0                 # copies: from 0,0
        bp      0x4a, 0x077e7f          #         640x480
        bp      0x4d, 1280 >> 5         # to a frame buffer of 1280-byte lines
        bp      0x4e, 0x000100          #         unscaled
        bp      0x4f, 0x00ff00          # cleared to black (alpha, red)
        bp      0x50, 0                 #                  (green, blue)
        bp      0x51, 0xffffff          # and to the far depth
        bp      0x53, 0x595000          # vertical filter: 0, 0, 21, 22
        bp      0x54, 0x000015          #                  21, 0, 0
gx_setup_end:

# The sky: a quad with the identity matrix, far away behind the cube.
sky_start:
        cp      0x30, 3
        xf      0x1018, 1
        .long   3
        .byte   0x80                    # quads, vertex format 0
        .half   4
sky_start_end:
# colour, x, y, z, and 1 for the corners that flash
sky:    .long   0x400060ff
        .half   -800, 600, -990, 1
        .long   0x103080ff
        .half   800, 600, -990, 1
        .long   0x100818ff
        .half   800, -600, -990, 0
        .long   0x002030ff
        .half   -800, -600, -990, 0

# A corner of the cube, x > 0 if bit 0 of n is set, y > 0 for bit 1, z > 0 for bit 2, and
# its colour: red along x, green along y, blue along z.
.macro corner n
        .half   ((n) & 1) * 2 * S - S, (((n) >> 1) & 1) * 2 * S - S, (((n) >> 2) & 1) * 2 * S - S
        .long   ((0x20 + ((n) & 1) * 0xdf) << 24) | ((0x20 + (((n) >> 1) & 1) * 0xdf) << 16) | ((0x20 + (((n) >> 2) & 1) * 0xdf) << 8) | 0xff
.endmacro

.macro face c0, c1, c2, c3
        corner  c0
        corner  c1
        corner  c2
        corner  c3
.endmacro

# The cube: six quads with the rotating matrix 0.
cube:   cp      0x30, 0
        xf      0x1018, 1
        .long   0
        .byte   0x80
        .half   24
        face    0, 2, 6, 4              # x < 0
        face    5, 7, 3, 1              # x > 0
        face    4, 5, 1, 0              # y < 0
        face    2, 3, 7, 6              # y > 0
        face    0, 1, 3, 2              # z < 0
        face    6, 7, 5, 4              # z > 0
cube_end:

        .align  2
# sin(n * 2 pi / 256) * 4096
sine:
        .half   0, 101, 201, 301, 401, 501, 601, 700, 799, 897, 995, 1092, 1189, 1285, 1380, 1474
        .half   1567, 1660, 1751, 1842, 1931, 2019, 2106, 2191, 2276, 2359, 2440, 2520, 2598, 2675, 2751, 2824
        .half   2896, 2967, 3035, 3102, 3166, 3229, 3290, 3349, 3406, 3461, 3513, 3564, 3612, 3659, 3703, 3745
        .half   3784, 3822, 3857, 3889, 3920, 3948, 3973, 3996, 4017, 4036, 4052, 4065, 4076, 4085, 4091, 4095
        .half   4096, 4095, 4091, 4085, 4076, 4065, 4052, 4036, 4017, 3996, 3973, 3948, 3920, 3889, 3857, 3822
        .half   3784, 3745, 3703, 3659, 3612, 3564, 3513, 3461, 3406, 3349, 3290, 3229, 3166, 3102, 3035, 2967
        .half   2896, 2824, 2751, 2675, 2598, 2520, 2440, 2359, 2276, 2191, 2106, 2019, 1931, 1842, 1751, 1660
        .half   1567, 1474, 1380, 1285, 1189, 1092, 995, 897, 799, 700, 601, 501, 401, 301, 201, 101
        .half   0, -101, -201, -301, -401, -501, -601, -700, -799, -897, -995, -1092, -1189, -1285, -1380, -1474
        .half   -1567, -1660, -1751, -1842, -1931, -2019, -2106, -2191, -2276, -2359, -2440, -2520, -2598, -2675, -2751, -2824
        .half   -2896, -2967, -3035, -3102, -3166, -3229, -3290, -3349, -3406, -3461, -3513, -3564, -3612, -3659, -3703, -3745
        .half   -3784, -3822, -3857, -3889, -3920, -3948, -3973, -3996, -4017, -4036, -4052, -4065, -4076, -4085, -4091, -4095
        .half   -4096, -4095, -4091, -4085, -4076, -4065, -4052, -4036, -4017, -3996, -3973, -3948, -3920, -3889, -3857, -3822
        .half   -3784, -3745, -3703, -3659, -3612, -3564, -3513, -3461, -3406, -3349, -3290, -3229, -3166, -3102, -3035, -2967
        .half   -2896, -2824, -2751, -2675, -2598, -2520, -2440, -2359, -2276, -2191, -2106, -2019, -1931, -1842, -1751, -1660
        .half   -1567, -1474, -1380, -1285, -1189, -1092, -995, -897, -799, -700, -601, -501, -401, -301, -201, -101

SONG_STEPS = 64

# notes, MIDI numbering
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
KICK = 1
SNARE = 2
HAT = 4
K = KICK
X = SNARE
O = HAT

# The song, one track after the other, a 16th note per byte (0: nothing new).
song:   # bass
        .byte   A1,0,A2,0, A1,0,A2,0, A1,0,A2,0, A1,0,A2,0
        .byte   F1,0,F2,0, F1,0,F2,0, F1,0,F2,0, F1,0,F2,0
        .byte   C2,0,C3,0, C2,0,C3,0, C2,0,C3,0, C2,0,C3,0
        .byte   G1,0,G2,0, G1,0,G2,0, G1,0,G2,0, G1,0,G2,0
        # arpeggio
        .byte   A4,C5,E5,A5, A4,C5,E5,A5, A4,C5,E5,A5, A4,C5,E5,A5
        .byte   F4,A4,C5,F5, F4,A4,C5,F5, F4,A4,C5,F5, F4,A4,C5,F5
        .byte   C4,E4,G4,C5, C4,E4,G4,C5, C4,E4,G4,C5, C4,E4,G4,C5
        .byte   G4,B4,D5,G5, G4,B4,D5,G5, G4,B4,D5,G5, G4,B4,D5,G5
        # lead
        .byte   E5,0,0,0, A5,0,0,0, G5,0,E5,0, D5,0,C5,0
        .byte   C5,0,0,0, F5,0,0,0, E5,0,0,0, C5,0,A4,0
        .byte   C5,0,0,0, E5,0,0,0, G5,0,E5,0, C6,0,0,0
        .byte   B5,0,0,0, G5,0,0,0, D5,0,0,0, B4,0,D5,0
        # drums: K kick, X snare, O hi-hat
        .byte   K,0,O,0, X,0,O,0, K,0,O,0, X,0,O,0
        .byte   K,0,O,0, X,0,O,0, K,0,O,0, X,0,O,0
        .byte   K,0,O,0, X,0,O,0, K,0,O,0, X,0,O,0
        .byte   K,0,O,0, X,0,O,0, K,0,K|O,0, X,0,X,X

