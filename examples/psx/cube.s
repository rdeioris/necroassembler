# A rotating cube with vertex colours and music, for the PlayStation.
#
#       necro -t psx -o cube.exe examples/psx/cube.s
#
# Every frame the CPU builds a rotation matrix from a sine table and hands it to the GTE,
# which rotates and projects three corners at a time (RTPT). NCLIP tells which way each
# triangle faces, so the faces turned away are skipped; the others go to the GPU as
# Gouraud-shaded triangles, the colour of each corner blending across the face. Two frame
# buffers are used in turn: one is shown while the other is drawn.
#
# The SPU plays a four-bar loop (Am F C G) from three 28-sample waveforms written below in
# its ADPCM format: a sawtooth bass, a square-wave arpeggio, a triangle lead from the second
# time round, and drums: a triangle kick whose pitch falls every frame, and snare and hi-hat
# from the noise generator. On every kick the cube jumps towards the viewer and the sky
# flashes.
#
# The program uses no BIOS functions: it sets up the GPU and SPU itself and never returns.

S               = 70            # half the side of the cube
H               = 200           # distance of the projection plane
DIST            = 440           # distance of the cube
STEP_FRAMES     = 7             # frames per 16th note: 128 BPM
SONG_STEPS      = 64            # four bars
KICK_PITCH      = 400           # about 150 Hz, falling
SPU_SAMPLES     = 0x1000        # where the waveforms go in SPU RAM
NOISE           = 0x3800        # noise generator clock for the snare and hi-hat

VOICE           = 0xc00         # SPU voice registers, from IO: 16 bytes per voice
V_PITCH         = 4
SPU_TRANSFER    = 0x1f801da6    # address in SPU RAM for transfers, in 8-byte units
SPU_FIFO        = 0x1f801da8
SPU_TRANSFER_CT = 0x1f801dac
SPU_NOISE_ON    = 0x1f801d94
SPU_REVERB_ON   = 0x1f801d98

# state kept in registers
#   $s0  buffer being drawn (0 or 1)       $s4  song step
#   $s1  angle around x (8.8 bits)         $s5  times the song has played
#   $s2  angle around y                    $s6  kick pitch
#   $s3  frames until the next step        $s7  kick "pump", 0..32
#   $fp  IO, the base of the hardware registers

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)   # no interrupts: vblank is polled
        move    $s0, $zero
        jal     gpu_init
        nop
        jal     gte_init
        nop
        jal     spu_init
        nop
        move    $s1, $zero
        move    $s2, $zero
        li      $s3, 1
        move    $s4, $zero
        move    $s5, $zero
        li      $s6, KICK_PITCH
        move    $s7, $zero

frame:  lw      $t0, I_STAT-IO($fp)     # wait for vblank
        nop
        andi    $t0, $t0, 1
        beqz    $t0, frame
        li      $t0, -2
        sw      $t0, I_STAT-IO($fp)     # acknowledge it

        # show the buffer drawn last frame, draw into the other one
        subu    $t1, $zero, $s0
        andi    $t1, $t1, 240           # its first line
        sll     $t1, $t1, 10
        lui     $t0, 0x0500             # GP1(05h): display start
        or      $t0, $t0, $t1
        sw      $t0, GP1-IO($fp)
        lui     $t0, 0x0300             # GP1(03h): display on
        sw      $t0, GP1-IO($fp)
        xori    $s0, $s0, 1
        jal     draw_area
        nop

        jal     music
        nop

        # the sky: a shaded rectangle over the whole buffer, its top brighter after a kick
        la      $t3, sky
        la      $a0, sky_now
        li      $t4, 8
copy_sky:
        lw      $t0, 0($t3)
        addiu   $t3, $t3, 4
        addiu   $t4, $t4, -1
        sw      $t0, 0($a0)
        bnez    $t4, copy_sky
        addiu   $a0, $a0, 4
        la      $a0, sky_now
        sll     $t0, $s7, 2             # pump * 4 added to red and green
        sll     $t1, $t0, 8
        or      $t0, $t0, $t1
        lw      $t1, 0($a0)             # top left and top right colours
        lw      $t2, 8($a0)
        addu    $t1, $t1, $t0
        addu    $t2, $t2, $t0
        sw      $t1, 0($a0)
        sw      $t2, 8($a0)
        jal     gp0_send
        li      $a1, 8

        # rotation: the angles turn at different speeds
        addiu   $s1, $s1, 0x0c0
        addiu   $s2, $s2, 0x150
        jal     rotation
        nop

        # the cube
        la      $a2, triangles
        li      $a3, 12
triangle:
        lbu     $t0, 0($a2)             # its three corners
        lbu     $t1, 1($a2)
        lbu     $t2, 2($a2)
        la      $t9, vertices
        sll     $t3, $t0, 3
        addu    $t3, $t3, $t9
        lwc2    $0, 0($t3)              # VXY0, VZ0
        lwc2    $1, 4($t3)
        sll     $t3, $t1, 3
        addu    $t3, $t3, $t9
        lwc2    $2, 0($t3)              # VXY1, VZ1
        lwc2    $3, 4($t3)
        sll     $t3, $t2, 3
        addu    $t3, $t3, $t9
        lwc2    $4, 0($t3)              # VXY2, VZ2
        lwc2    $5, 4($t3)
        nop
        rtpt                            # rotate, translate and project the three
        nclip                           # > 0 when the corners go clockwise on screen
        mfc2    $t3, $24                # MAC0
        nop
        blez    $t3, next               # facing away
        addiu   $a2, $a2, 4

        la      $t9, colours
        sll     $t0, $t0, 2
        addu    $t0, $t0, $t9
        lw      $t4, 0($t0)
        sll     $t1, $t1, 2
        addu    $t1, $t1, $t9
        lw      $t5, 0($t1)
        sll     $t2, $t2, 2
        addu    $t2, $t2, $t9
        lw      $t6, 0($t2)
        lui     $t0, 0x3000             # GP0(30h): Gouraud-shaded triangle
        or      $t4, $t4, $t0
        mfc2    $t0, $12                # SXY0..2: the corners on screen
        mfc2    $t1, $13
        mfc2    $t2, $14
        jal     gpu_ready
        nop
        sw      $t4, GP0-IO($fp)
        sw      $t0, GP0-IO($fp)
        sw      $t5, GP0-IO($fp)
        sw      $t1, GP0-IO($fp)
        sw      $t6, GP0-IO($fp)
        sw      $t2, GP0-IO($fp)
next:   addiu   $a3, $a3, -1
        bnez    $a3, triangle
        nop
        b       frame
        nop

# ---------------------------------------------------------------------------------- GPU

gpu_init:
        move    $s1, $ra
        sw      $zero, GP1-IO($fp)      # reset
        li      $t0, 0x03000001         # display off until the first frame is drawn
        sw      $t0, GP1-IO($fp)
        li      $t0, 0x06c60260         # horizontal display range for 320 pixels
        sw      $t0, GP1-IO($fp)
        li      $t0, 0x07040010         # vertical display range: NTSC lines 16..255
        sw      $t0, GP1-IO($fp)
        li      $t0, 0x08000001         # 320x240, 15-bit colour, NTSC
        sw      $t0, GP1-IO($fp)
        la      $a0, gpu_setup
        jal     gp0_send
        li      $a1, 3
        jal     draw_area
        nop
        jr      $s1
        nop

# Sets the drawing area and offset for buffer $s0: lines 0..239 or 240..479, with 0,0 in
# the middle.
draw_area:
        move    $t7, $ra
        subu    $t1, $zero, $s0
        andi    $t1, $t1, 240           # first line
        jal     gpu_ready
        nop
        sll     $t2, $t1, 10
        lui     $t0, 0xe300             # top left
        or      $t0, $t0, $t2
        sw      $t0, GP0-IO($fp)
        addiu   $t2, $t1, 239
        sll     $t2, $t2, 10
        ori     $t2, $t2, 319
        lui     $t0, 0xe400             # bottom right
        or      $t0, $t0, $t2
        sw      $t0, GP0-IO($fp)
        addiu   $t2, $t1, 120
        sll     $t2, $t2, 11
        ori     $t2, $t2, 160
        lui     $t0, 0xe500             # offset
        or      $t0, $t0, $t2
        jr      $t7
        sw      $t0, GP0-IO($fp)

# Waits until the GPU takes a new command.
gpu_ready:
        lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x0400             # bit 26: ready for a command
        and     $t9, $t9, $t8
        beqz    $t9, gpu_ready
        nop
        jr      $ra
        nop

# Sends the $a1 words at $a0 to GP0 when it is ready for a command, waiting for room in the FIFO
# (GPUSTAT bit 28) before every word, so none is lost.
gp0_send:
        lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x0400
        and     $t9, $t9, $t8
        beqz    $t9, gp0_send
        nop
send:   lw      $t9, GPUSTAT-IO($fp)
        lui     $t8, 0x1000             # bit 28: room in the FIFO for a word
        and     $t9, $t9, $t8
        beqz    $t9, send
        nop
        lw      $t0, 0($a0)
        addiu   $a0, $a0, 4
        addiu   $a1, $a1, -1
        bnez    $a1, send
        sw      $t0, GP0-IO($fp)
        jr      $ra
        nop

# ---------------------------------------------------------------------------------- GTE

gte_init:
        mfc0    $t0, $12                # enable coprocessor 2
        lui     $t1, 0x4000
        or      $t0, $t0, $t1
        mtc0    $t0, $12
        nop
        nop
        ctc2    $zero, $24              # OFX, OFY: the drawing offset centres the picture
        ctc2    $zero, $25
        li      $t0, H
        ctc2    $t0, $26
        ctc2    $zero, $5               # TRX, TRY
        jr      $ra
        ctc2    $zero, $6

# Loads the GTE rotation matrix Ry * Rx for the angles in $s1 (x) and $s2 (y), and the
# distance of the cube, which comes closer after a kick. In 1.3.12 fixed point:
#
#       |  cy   sy*sx  sy*cx |
#       |  0    cx     -sx   |
#       | -sy   cy*sx  cy*cx |
rotation:
        move    $t7, $ra
        jal     sincos
        move    $a0, $s1
        move    $t4, $v0                # sx
        move    $t5, $v1                # cx
        jal     sincos
        move    $a0, $s2
        move    $t6, $v0                # sy
        move    $a3, $v1                # cy

        mult    $t6, $t4                # R12 = sy*sx
        mflo    $t0
        sra     $t0, $t0, 12
        sll     $t0, $t0, 16
        andi    $t1, $a3, 0xffff        # R11 = cy
        or      $t0, $t0, $t1
        ctc2    $t0, $0
        mult    $t6, $t5                # R13 = sy*cx, R21 = 0
        mflo    $t0
        sra     $t0, $t0, 12
        andi    $t0, $t0, 0xffff
        ctc2    $t0, $1
        subu    $t0, $zero, $t4         # R23 = -sx, R22 = cx
        sll     $t0, $t0, 16
        andi    $t1, $t5, 0xffff
        or      $t0, $t0, $t1
        ctc2    $t0, $2
        mult    $a3, $t4                # R32 = cy*sx, R31 = -sy
        mflo    $t0
        sra     $t0, $t0, 12
        sll     $t0, $t0, 16
        subu    $t1, $zero, $t6
        andi    $t1, $t1, 0xffff
        or      $t0, $t0, $t1
        ctc2    $t0, $3
        mult    $a3, $t5                # R33 = cy*cx
        mflo    $t0
        sra     $t0, $t0, 12
        ctc2    $t0, $4
        sll     $t0, $s7, 2             # TRZ = DIST - pump * 4
        li      $t1, DIST
        subu    $t1, $t1, $t0
        jr      $t7
        ctc2    $t1, $7

# Sine and cosine of the angle $a0 (8.8 bits, 256 steps a turn) in $v0 and $v1, 1.3.12.
sincos: srl     $t0, $a0, 8
        andi    $t1, $t0, 255
        addiu   $t0, $t0, 64
        andi    $t0, $t0, 255
        la      $t2, sine
        sll     $t1, $t1, 1
        addu    $t1, $t1, $t2
        sll     $t0, $t0, 1
        addu    $t0, $t0, $t2
        lh      $v0, 0($t1)
        lh      $v1, 0($t0)
        jr      $ra
        nop

# ---------------------------------------------------------------------------------- SPU

spu_init:
        li      $t0, 0xc000             # SPU on, not muted
        sh      $t0, SPU_CNT-IO($fp)
        li      $t0, 0x3fff             # main volume
        sh      $t0, SPU_MAIN_VOL_L-IO($fp)
        sh      $t0, SPU_MAIN_VOL_R-IO($fp)
        sh      $zero, SPU_REVERB_ON-IO($fp)
        sh      $zero, SPU_REVERB_ON+2-IO($fp)
        li      $t0, 0x30               # voices 4 and 5 play noise
        sh      $t0, SPU_NOISE_ON-IO($fp)
        sh      $zero, SPU_NOISE_ON+2-IO($fp)

        # copy the waveforms to SPU RAM through the transfer FIFO (32 halfwords at most)
        li      $t0, 4                  # normal transfer
        sh      $t0, SPU_TRANSFER_CT-IO($fp)
        li      $t0, SPU_SAMPLES/8
        sh      $t0, SPU_TRANSFER-IO($fp)
        la      $t0, waveforms
        li      $t1, WAVEFORMS_SIZE/2
fifo:   lhu     $t2, 0($t0)
        addiu   $t0, $t0, 2
        addiu   $t1, $t1, -1
        bnez    $t1, fifo
        sh      $t2, SPU_FIFO-IO($fp)
        li      $t0, 0xc010             # transfer mode: manual write
        sh      $t0, SPU_CNT-IO($fp)
spu_busy:
        lhu     $t0, SPU_STAT-IO($fp)
        nop
        andi    $t0, $t0, 0x400         # transfer busy
        bnez    $t0, spu_busy
        nop
        li      $t0, 0xc000 | NOISE     # transfers off, noise clock
        sh      $t0, SPU_CNT-IO($fp)

        # voices 0..5: volume, waveform and envelope
        la      $t0, voices
        addiu   $t1, $fp, VOICE
        li      $t2, 6
voice:  lhu     $t3, 0($t0)             # volume
        lhu     $t4, 2($t0)             # waveform
        lhu     $t5, 4($t0)             # envelope (ADSR2)
        sh      $t3, 0($t1)             # left
        sh      $t3, 2($t1)             # right
        li      $t3, 0x1000
        sh      $t3, V_PITCH($t1)
        sh      $t4, 6($t1)             # start address
        sh      $t4, 14($t1)            # loop address
        li      $t3, 0x000f             # ADSR1: fastest attack, no decay
        sh      $t3, 8($t1)
        sh      $t5, 10($t1)            # ADSR2: exponential fade
        addiu   $t0, $t0, 6
        addiu   $t2, $t2, -1
        bnez    $t2, voice
        addiu   $t1, $t1, 16
        jr      $ra
        nop

# Called every frame: moves the song on and lets the kick fall.
music:  addiu   $sp, $sp, -8
        sw      $ra, 0($sp)
        srl     $t0, $s6, 4             # kick pitch falls by 1/16 a frame
        subu    $s6, $s6, $t0
        sh      $s6, VOICE+3*16+V_PITCH($fp)
        addiu   $t0, $s7, 3             # the pump fades: pump -= (pump + 3) / 4
        srl     $t0, $t0, 2
        subu    $s7, $s7, $t0

        addiu   $s3, $s3, -1
        bgtz    $s3, music_done
        nop
        li      $s3, STEP_FRAMES
        la      $t0, song
        addu    $t5, $t0, $s4           # $t5: this step in the song
        move    $t6, $zero              # $t6: voices to start
        lbu     $a0, 0($t5)             # bass
        nop
        beqz    $a0, arp
        nop
        jal     note_pitch
        nop
        sh      $v0, VOICE+0*16+V_PITCH($fp)
        ori     $t6, $t6, 1
arp:    lbu     $a0, SONG_STEPS($t5)
        nop
        beqz    $a0, lead
        nop
        jal     note_pitch
        nop
        sh      $v0, VOICE+1*16+V_PITCH($fp)
        ori     $t6, $t6, 2
lead:   beqz    $s5, drums              # the lead joins the second time round
        lbu     $a0, 2*SONG_STEPS($t5)
        nop
        beqz    $a0, drums
        nop
        jal     note_pitch
        nop
        sh      $v0, VOICE+2*16+V_PITCH($fp)
        ori     $t6, $t6, 4
drums:  lbu     $t7, 3*SONG_STEPS($t5)
        nop
        andi    $t0, $t7, KICK
        beqz    $t0, snare
        nop
        li      $s6, KICK_PITCH
        sh      $s6, VOICE+3*16+V_PITCH($fp)
        li      $s7, 32
        ori     $t6, $t6, 8
snare:  andi    $t0, $t7, SNARE
        beqz    $t0, hat
        nop
        ori     $t6, $t6, 0x10
hat:    andi    $t0, $t7, HAT
        beqz    $t0, key_on
        nop
        ori     $t6, $t6, 0x20
key_on: sh      $t6, SPU_KEY_ON-IO($fp)
        addiu   $s4, $s4, 1
        andi    $s4, $s4, SONG_STEPS-1
        bnez    $s4, music_done
        nop
        addiu   $s5, $s5, 1
music_done:
        lw      $ra, 0($sp)
        addiu   $sp, $sp, 8
        jr      $ra
        nop

# The SPU pitch for note $a0 (MIDI numbering, C4 = 60) in $v0: the pitches of the octave
# from C4, shifted by octave.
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

# --------------------------------------------------------------------------------- data

        .align  2
gpu_setup:
        .word   0xe1000600              # draw mode: dither, draw on the displayed area
        .word   0xe2000000              # no texture window
        .word   0xe6000000              # no mask bit

# GP0(38h), a Gouraud-shaded four-cornered polygon over the whole buffer: colour, y and x
# of each corner. Purple and blue at the top, dark teal at the bottom.
sky:    .word   0x38600040, 0xff88ff60  # -160, -120
        .word   0x00803010, 0xff88009f  #  159, -120
        .word   0x00302000, 0x0077ff60  # -160,  119
        .word   0x00180810, 0x0077009f  #  159,  119
sky_now:
        .space  32

# The corners: x, y, z (VXY and VZ for the GTE). Corner n has x > 0 if bit 0 of n is set,
# y > 0 (down) for bit 1, z > 0 (away) for bit 2.
vertices:
        .half   -S, -S, -S, 0
        .half    S, -S, -S, 0
        .half   -S,  S, -S, 0
        .half    S,  S, -S, 0
        .half   -S, -S,  S, 0
        .half    S, -S,  S, 0
        .half   -S,  S,  S, 0
        .half    S,  S,  S, 0

# Their colours (0x00BBGGRR): red along x, green along y, blue along z.
colours:
        .word   0x202020, 0x2020ff, 0x20ff20, 0x20ffff
        .word   0xff2020, 0xff20ff, 0xffff20, 0xffffff

# Two triangles per face, the corners clockwise when seen from outside.
triangles:
        .byte   0, 2, 6, 0,   0, 6, 4, 0        # x < 0
        .byte   5, 7, 3, 0,   5, 3, 1, 0        # x > 0
        .byte   4, 5, 1, 0,   4, 1, 0, 0        # y < 0
        .byte   2, 3, 7, 0,   2, 7, 6, 0        # y > 0
        .byte   0, 1, 3, 0,   0, 3, 2, 0        # z < 0
        .byte   6, 7, 5, 0,   6, 5, 4, 0        # z > 0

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

# SPU pitch of C4..B4 for a 28-sample waveform: f * 28 * 4096 / 44100, 5 octaves up
pitches:
        .half   680, 721, 764, 809, 857, 908, 962, 1019, 1080, 1144, 1212, 1284

# volume, waveform, ADSR2 (exponential fade, from fast 0xca00 to slow 0xce00)
SQUARE  = SPU_SAMPLES/8
SAW     = SQUARE + 2
TRIANGLE = SQUARE + 4
voices: .half   0x2800, SAW, 0xcd00             # 0 bass
        .half   0x0a00, SQUARE, 0xcb00          # 1 arpeggio
        .half   0x1c00, TRIANGLE, 0xce00        # 2 lead
        .half   0x3fff, TRIANGLE, 0xcc00        # 3 kick
        .half   0x1800, SQUARE, 0xcc00          # 4 snare (noise)
        .half   0x0a00, SQUARE, 0xca00          # 5 hi-hat (noise)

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

# Waveforms in the SPU's ADPCM format: blocks of 28 4-bit samples with a header (shift 2,
# filter 0: each sample is the nibble times 1024) and flags 7 (loop start, loop end,
# repeat: the block plays over and over). The low nibble of a byte comes first.
        .align  2
waveforms:
        # square: 14 times +7, 14 times -7
        .byte   0x02, 0x07, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77, 0x99, 0x99, 0x99, 0x99, 0x99, 0x99, 0x99
        # sawtooth: -8 rising to 7
        .byte   0x02, 0x07, 0x88, 0x99, 0xaa, 0xcb, 0xdc, 0xed, 0xfe, 0x00, 0x11, 0x22, 0x43, 0x54, 0x65, 0x76
        # triangle: -7 up to 7 and back
        .byte   0x02, 0x07, 0xa9, 0xcb, 0xed, 0x0f, 0x21, 0x43, 0x65, 0x67, 0x45, 0x23, 0x01, 0xef, 0xcd, 0xab
waveforms_end:
WAVEFORMS_SIZE = waveforms_end - waveforms
