# GTE: a rippling 12x12 grid of 3D points, rotated, projected and joined with lines.
# The GTE (coprocessor 2) does the 3D maths in fixed point: the CPU loads a rotation matrix
# (RT), a translation (TR), the projection distance (H) and the screen centre (OFX, OFY)
# once a frame, then for each point writes its coordinates to VXY0/VZ0 and issues RTPS:
# rotate, translate, divide by depth. The point on screen comes out in SXY2 and its depth
# in SZ3. The CPU then draws a dot at each point and Gouraud lines between neighbours.
#
#   necro -t psx -o gte.exe examples/psx/gte.s

N               = 12            # points along each side
SPACING         = 36            # between points
AMPLITUDE       = 36            # height of the waves
DIST            = 640           # distance of the grid's centre from the eye
H               = 260           # distance of the projection plane
TILT_SIN        = 1923          # the grid is seen from 28 degrees above: sin and cos
TILT_COS        = 3617          # in 1.3.12 fixed point (4096 = 1.0)
POINTS          = 0x80100000    # each point on screen: y << 16 | x, then its colour

# registers kept across the frame
#   $s0  buffer being drawn: 0 (VRAM lines 0-239) or 1 (lines 240-479)
#   $s1  frame counter
#   $fp  IO, the base of the hardware registers

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)   # no interrupts: the vertical blank is polled
        move    $s0, $zero
        move    $s1, $zero
        jal     gpu_init
        nop

        # The GTE is coprocessor 2: SR bit 30 makes it usable.
        mfc0    $t0, $12
        lui     $t1, 0x4000
        or      $t0, $t0, $t1
        mtc0    $t0, $12
        nop
        li      $t0, 160 << 16          # OFX, OFY: the screen centre, 16.16 fixed point
        ctc2    $t0, $24
        li      $t0, 120 << 16
        ctc2    $t0, $25
        li      $t0, H                  # H: the projection: x on screen = x * H / z
        ctc2    $t0, $26
        ctc2    $zero, $5               # TR: move the grid DIST away from the eye,
        li      $t0, 24                 # and a little down
        ctc2    $t0, $6
        li      $t0, DIST
        ctc2    $t0, $7

frame:  jal     vsync
        nop
        jal     swap
        nop

        la      $a0, background
        jal     gp0_send
        li      $a1, 8

        # RT = Rx(tilt) * Ry(spin), in 1.3.12 fixed point, two 16-bit entries a register:
        #       |  cy        0     sy      |
        #       |  sx*sy     cx   -sx*cy   |
        #       | -cx*sy     sx    cx*cy   |
        andi    $a0, $s1, 255           # spin: one turn every 256 frames
        jal     sincos
        nop                             # $v0 = sy, $v1 = cy
        andi    $t0, $v1, 0xffff        # RT11 = cy, RT12 = 0
        ctc2    $t0, $0
        li      $t2, TILT_SIN
        mult    $t2, $v0                # RT13 = sy, RT21 = sx*sy
        mflo    $t0
        sra     $t0, $t0, 12
        sll     $t0, $t0, 16
        andi    $t1, $v0, 0xffff
        or      $t0, $t0, $t1
        ctc2    $t0, $1
        mult    $t2, $v1                # RT22 = cx, RT23 = -sx*cy
        mflo    $t0
        sra     $t0, $t0, 12
        subu    $t0, $zero, $t0
        sll     $t0, $t0, 16
        ori     $t0, $t0, TILT_COS
        ctc2    $t0, $2
        li      $t2, TILT_COS
        mult    $t2, $v0                # RT31 = -cx*sy, RT32 = sx
        mflo    $t0
        sra     $t0, $t0, 12
        subu    $t0, $zero, $t0
        andi    $t0, $t0, 0xffff
        lui     $t1, TILT_SIN
        or      $t0, $t0, $t1
        ctc2    $t0, $3
        mult    $t2, $v1                # RT33 = cx*cy
        mflo    $t0
        sra     $t0, $t0, 12
        ctc2    $t0, $4

        # Every point: x and z on the grid, y the height of the wave there.
        li      $s2, POINTS
        move    $s3, $zero              # $s3: row (z)
row:    move    $s4, $zero              # $s4: column (x)
point:  sll     $a0, $s1, 2             # wave: sin(4 frame + 20 column + 12 row)
        li      $t0, 20
        mult    $t0, $s4
        mflo    $t0
        addu    $a0, $a0, $t0
        li      $t0, 12
        mult    $t0, $s3
        mflo    $t0
        addu    $a0, $a0, $t0
        jal     sincos
        andi    $a0, $a0, 255
        li      $t0, AMPLITUDE
        mult    $t0, $v0
        mflo    $t5
        sra     $t5, $t5, 12            # $t5: height, -36..36
        li      $t0, SPACING            # x = (column - 5.5) * SPACING
        mult    $t0, $s4
        mflo    $t1
        addiu   $t1, $t1, -SPACING * (N - 1) / 2
        li      $t0, SPACING            # z = (row - 5.5) * SPACING
        mult    $t0, $s3
        mflo    $t2
        addiu   $t2, $t2, -SPACING * (N - 1) / 2
        subu    $t3, $zero, $t5         # y = -height: y grows downwards
        sll     $t3, $t3, 16
        andi    $t1, $t1, 0xffff
        or      $t1, $t1, $t3
        mtc2    $t1, $0                 # VXY0 = y << 16 | x
        mtc2    $t2, $1                 # VZ0 = z
        addiu   $t0, $t5, AMPLITUDE     # (two instructions before the GTE sees them)
        sll     $t0, $t0, 1             # colour from the height: 0..144
        rtps                            # rotate, translate, project
        sll     $t1, $t0, 1             # red 0..288, clamped to 255 below
        sltiu   $t2, $t1, 256
        bnez    $t2, 1f
        nop
        li      $t1, 255
1:      addiu   $t2, $t0, 0x60          # green 60h..F0h
        sll     $t2, $t2, 8
        or      $t1, $t1, $t2
        lui     $t2, 0x00ff             # blue: full
        or      $t1, $t1, $t2
        mfc2    $t0, $14                # SXY2: the point on screen, y << 16 | x
        sw      $t1, 4($s2)
        sw      $t0, 0($s2)
        addiu   $s2, $s2, 8
        addiu   $s4, $s4, 1
        li      $t0, N
        bne     $s4, $t0, point
        nop
        addiu   $s3, $s3, 1
        bne     $s3, $t0, row
        nop

        # Lines to the right and down neighbours: GP0(50h), Gouraud lines (colour, point,
        # colour, point), and a 2x2 dot (GP0 60h) on each point.
        li      $s2, POINTS
        move    $s3, $zero
        li      $s5, N - 1
lines_row:
        move    $s4, $zero
lines_point:
        lw      $t0, 0($s2)             # this point
        lw      $t1, 4($s2)
        beq     $s4, $s5, 2f            # the last column has no right neighbour
        nop
        lw      $t2, 8($s2)
        lw      $t3, 12($s2)
        jal     line
        nop
2:      beq     $s3, $s5, 3f            # the last row has no neighbour below
        nop
        lw      $t2, N * 8($s2)
        lw      $t3, N * 8 + 4($s2)
        jal     line
        nop
3:      jal     gpu_wait
        nop
        li      $t2, 0x60ffffff         # the dot, white
        sw      $t2, GP0-IO($fp)
        li      $t2, 0x00010001         # its top left corner: one up and left
        subu    $t2, $t0, $t2
        sw      $t2, GP0-IO($fp)
        li      $t2, 0x00020002
        sw      $t2, GP0-IO($fp)
        addiu   $s2, $s2, 8
        addiu   $s4, $s4, 1
        li      $t2, N
        bne     $s4, $t2, lines_point
        nop
        addiu   $s3, $s3, 1
        bne     $s3, $t2, lines_row
        nop

        b       frame
        addiu   $s1, $s1, 1

# A Gouraud line from $t0 (colour $t1) to $t2 (colour $t3).
line:   move    $t7, $ra
        jal     gpu_wait
        nop
        lui     $t4, 0x5000
        or      $t4, $t4, $t1
        sw      $t4, GP0-IO($fp)
        sw      $t0, GP0-IO($fp)
        sw      $t3, GP0-IO($fp)
        jr      $t7
        sw      $t2, GP0-IO($fp)

# Sine and cosine of the angle $a0 (256 steps a turn) in $v0 and $v1, 1.3.12.
sincos: andi    $t0, $a0, 255
        addiu   $t1, $t0, 64
        andi    $t1, $t1, 255
        la      $t2, sine
        sll     $t0, $t0, 1
        addu    $t0, $t0, $t2
        sll     $t1, $t1, 1
        addu    $t1, $t1, $t2
        lh      $v0, 0($t0)
        lh      $v1, 0($t1)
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

# Sends the $a1 words at $a0 to GP0 when it is ready for a command; gp0_data does not wait for that
# (GPUSTAT bit 26 stays clear while the GPU receives the data of a VRAM copy), but both wait for
# room in the FIFO (bit 28) before every word, so none is lost.
gp0_send:
        move    $t7, $ra
        jal     gpu_wait
        nop
        move    $ra, $t7
gp0_data:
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

# GP0(38h): a Gouraud quad over the screen
background:
        .word   0x38502010, 0, 0x00502010, 320
        .word   0x00200818, (240 << 16) | 0, 0x00200818, (240 << 16) | 320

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

