# Input: a controller on screen whose buttons light up as they are pressed.
# The pad in port 1 is read every frame through SIO0, the serial port shared by the
# controllers and memory cards: the CPU selects the port, then exchanges bytes with the pad
# (01h, 42h, 00h, 00h, 00h). The last two answers hold the 16 buttons, 0 when pressed. The
# row of lights at the top shows those 16 bits; the d-pad also moves the diamond.
#
#   necro -t psx -o input.exe examples/psx/input.s

# registers kept across the frame
#   $s0  buffer being drawn: 0 (VRAM lines 0-239) or 1 (lines 240-479)
#   $s1  the buttons, 1 = pressed (bit 0 Select, 3 Start, 4-7 Up Right Down Left,
#        8 L2, 9 R2, 10 L1, 11 R1, 12-15 Triangle Circle Cross Square)
#   $s2  x, $s3 y: the diamond
#   $fp  IO, the base of the hardware registers

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)   # no interrupts: the vertical blank is polled
        move    $s0, $zero
        li      $s2, 160
        li      $s3, 60
        jal     gpu_init
        nop
        jal     pad_init
        nop

frame:  jal     vsync
        nop
        jal     swap
        nop
        jal     read_pad
        nop
        move    $s1, $v0

        # move the diamond with the d-pad, inside 12..308, 44..76
        andi    $t0, $s1, 0x80          # left
        beqz    $t0, 1f
        slti    $t1, $s2, 14
        bnez    $t1, 1f
        nop
        addiu   $s2, $s2, -2
1:      andi    $t0, $s1, 0x20          # right
        beqz    $t0, 1f
        slti    $t1, $s2, 307
        beqz    $t1, 1f
        nop
        addiu   $s2, $s2, 2
1:      andi    $t0, $s1, 0x10          # up
        beqz    $t0, 1f
        slti    $t1, $s3, 46
        bnez    $t1, 1f
        nop
        addiu   $s3, $s3, -2
1:      andi    $t0, $s1, 0x40          # down
        beqz    $t0, 1f
        slti    $t1, $s3, 75
        beqz    $t1, 1f
        nop
        addiu   $s3, $s3, 2
1:
        # the background and the body of the controller
        la      $a0, background
        jal     gp0_send
        li      $a1, 4 * 3

        # the 16 bits, lowest on the left: 12x8 rectangles, GP0(60h)
        li      $t4, 0                  # bit
        li      $t5, (14 << 16) | 64    # y << 16 | x
bits:   srlv    $t0, $s1, $t4
        andi    $t0, $t0, 1
        li      $t1, 0x60204020         # off: dark green
        beqz    $t0, 1f
        nop
        li      $t1, 0x6040ff40         # on: bright green
1:      jal     gpu_wait
        nop
        sw      $t1, GP0-IO($fp)
        sw      $t5, GP0-IO($fp)
        li      $t0, (8 << 16) | 10
        sw      $t0, GP0-IO($fp)
        addiu   $t4, $t4, 1
        li      $t0, 16
        bne     $t4, $t0, bits
        addiu   $t5, $t5, 12

        # the buttons: bright when pressed, a quarter as bright when not
        la      $s4, buttons
button: lw      $t1, 0($s4)             # bit << 24 | colour
        lw      $t2, 4($s4)             # y << 16 | x
        lw      $t3, 8($s4)             # h << 16 | w
        srl     $t0, $t1, 24
        srlv    $t0, $s1, $t0
        andi    $t0, $t0, 1
        bnez    $t0, 1f
        nop
        srl     $t1, $t1, 2             # released: each component / 4
        li      $t0, 0x3f3f3f
        and     $t1, $t1, $t0
1:      lui     $t0, 0x00ff             # the colour, GP0(60h): variable-size rectangle
        ori     $t0, $t0, 0xffff
        and     $t1, $t1, $t0
        lui     $t0, 0x6000
        or      $t1, $t1, $t0
        jal     gpu_wait
        nop
        sw      $t1, GP0-IO($fp)
        sw      $t2, GP0-IO($fp)
        sw      $t3, GP0-IO($fp)
        addiu   $s4, $s4, 12
        la      $t0, buttons_end
        bne     $s4, $t0, button
        nop

        # the symbols: GP0(48h) polylines and GP0(40h) lines, in white
        la      $a0, symbols
        li      $s4, 5                  # five lists of commands, each with its length first
symbol: lw      $a1, 0($a0)
        jal     gp0_send
        addiu   $a0, $a0, 4
        addiu   $s4, $s4, -1
        bnez    $s4, symbol
        nop

        # the diamond: GP0(28h), a flat quad: top, right, left, bottom
        jal     gpu_wait
        nop
        li      $t0, 0x2800c0ff         # orange
        andi    $t1, $s1, 0xf000        # any face button: white
        beqz    $t1, 1f
        nop
        li      $t0, 0x28ffffff
1:      sw      $t0, GP0-IO($fp)
        sll     $t2, $s3, 16
        or      $t2, $t2, $s2           # centre
        li      $t1, -(8 << 16)         # top
        addu    $t0, $t2, $t1
        sw      $t0, GP0-IO($fp)
        addiu   $t0, $t2, 8             # right
        sw      $t0, GP0-IO($fp)
        addiu   $t0, $t2, -8            # left
        sw      $t0, GP0-IO($fp)
        li      $t1, 8 << 16            # bottom
        addu    $t0, $t2, $t1
        b       frame
        sw      $t0, GP0-IO($fp)

# ----------------------------------------------------------------------------- the pad

# SIO0 at 250 kHz, 8 bits, no parity: the pads' settings.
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

# GP0(60h) rectangles: colour (0x00BBGGRR), y << 16 | x, h << 16 | w
background:
        .word   0x60402010, 0, (240 << 16) | 320            # dark blue
        .word   0x60605858, (112 << 16) | 40, (88 << 16) | 240   # the body
        .word   0x60605858, (200 << 16) | 44, (28 << 16) | 64   # the grips
        .word   0x60605858, (200 << 16) | 212, (28 << 16) | 64

# bit << 24 | colour, y << 16 | x, h << 16 | w
buttons:
        .word   (4 << 24) | 0xe0e0e0, (128 << 16) | 77, (16 << 16) | 16    # up
        .word   (6 << 24) | 0xe0e0e0, (160 << 16) | 77, (16 << 16) | 16    # down
        .word   (7 << 24) | 0xe0e0e0, (144 << 16) | 61, (16 << 16) | 16    # left
        .word   (5 << 24) | 0xe0e0e0, (144 << 16) | 93, (16 << 16) | 16    # right
        .word   (0 << 24) | 0xe0e0e0, (150 << 16) | 130, (8 << 16) | 22    # select
        .word   (3 << 24) | 0xe0e0e0, (150 << 16) | 168, (8 << 16) | 22    # start
        .word   (8 << 24) | 0xe0e0e0, (90 << 16) | 52, (8 << 16) | 56      # L2
        .word   (10 << 24) | 0xe0e0e0, (100 << 16) | 52, (8 << 16) | 56    # L1
        .word   (9 << 24) | 0xe0e0e0, (90 << 16) | 212, (8 << 16) | 56     # R2
        .word   (11 << 24) | 0xe0e0e0, (100 << 16) | 212, (8 << 16) | 56   # R1
        .word   (12 << 24) | 0x60ff40, (126 << 16) | 227, (16 << 16) | 16  # triangle: green
        .word   (13 << 24) | 0x4040ff, (145 << 16) | 246, (16 << 16) | 16  # circle: red
        .word   (14 << 24) | 0xff8040, (164 << 16) | 227, (16 << 16) | 16  # cross: blue
        .word   (15 << 24) | 0xc060ff, (145 << 16) | 208, (16 << 16) | 16  # square: pink
buttons_end:

# Each list: its length in words, then GP0 words. Polylines end with 55555555h.
WHITE = 0xffffff
symbols:
        .word   6, 0x48000000 | WHITE                           # triangle
        .word   (129 << 16) | 235, (138 << 16) | 240, (138 << 16) | 230, (129 << 16) | 235
        .word   0x55555555
        .word   11, 0x48000000 | WHITE                          # circle: an octagon
        .word   (148 << 16) | 252, (148 << 16) | 256, (151 << 16) | 259, (155 << 16) | 259
        .word   (158 << 16) | 256, (158 << 16) | 252, (155 << 16) | 249, (151 << 16) | 249
        .word   (148 << 16) | 252, 0x55555555
        .word   3, 0x40000000 | WHITE, (168 << 16) | 231, (176 << 16) | 239  # cross: two lines
        .word   3, 0x40000000 | WHITE, (168 << 16) | 239, (176 << 16) | 231
        .word   7, 0x48000000 | WHITE                           # square
        .word   (149 << 16) | 212, (149 << 16) | 220, (157 << 16) | 220, (157 << 16) | 212
        .word   (149 << 16) | 212, 0x55555555
