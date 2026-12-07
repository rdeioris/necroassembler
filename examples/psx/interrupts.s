# Interrupts: a vertical blank handler draws every frame, a timer handler counts time.
# The main program only sets things up, then loops doing nothing. The vertical blank
# interrupt (IRQ 0) swaps the frame buffers and draws a bouncing ball and the clock; timer 2
# interrupts (IRQ 6) 100 times a second and moves the clock on: the top row lights a
# tenth of a second at a time, the row below fills with the seconds. Both reach the CPU
# through I_STAT/I_MASK as its hardware interrupt 2, and the exception vector at $80000080.
#
#   necro -t psx -o interrupts.exe examples/psx/interrupts.s

TIMER_HZ        = 100
T2_RATE         = 33868800 / 8 / TIMER_HZ   # timer 2 counts the CPU clock / 8: 42336
SAVE            = 0x80100000    # where the handler keeps the registers it uses

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)   # nothing may interrupt during the set-up
        jal     gpu_init
        nop
        la      $gp, state              # the handler's variables: $gp points at them

        # 1. The exception vector. With a BIOS, its kernel owns $80000080 and programs hook
        # its handler; the stand-in BIOS used here has none, so we write our own jump
        # there, through KSEG1 ($A0000080: the same RAM, uncached).
        la      $t0, vector
        li      $t1, RAM_UNCACHED + 0x80
        li      $t2, 4
1:      lw      $t3, 0($t0)
        addiu   $t0, $t0, 4
        sw      $t3, 0($t1)
        addiu   $t2, $t2, -1
        bnez    $t2, 1b
        addiu   $t1, $t1, 4

        # 2. Timer 2: count the CPU clock / 8 up to T2_RATE, then interrupt and restart.
        li      $t0, T2_RATE
        sh      $t0, T2_TARGET-IO($fp)
        li      $t0, 0x0258             # mode: reset at the target (bit 3), IRQ at the target
        sh      $t0, T2_MODE-IO($fp)    # (4), repeatedly (6), clock / 8 (bits 8-9 = 2)

        # 3. Acknowledge anything pending, unmask vblank (bit 0) and timer 2 (bit 6).
        sw      $zero, I_STAT-IO($fp)
        li      $t0, 0x41
        sw      $t0, I_MASK-IO($fp)

        # 4. COP0 SR: exceptions to $80000080 (BEV, bit 22, off), hardware interrupt 2
        # allowed (bit 10), interrupts on (IEc, bit 0).
        mfc0    $t0, $12
        lui     $t1, 0x0040
        nor     $t1, $t1, $zero
        and     $t0, $t0, $t1
        ori     $t0, $t0, 0x0401
        mtc0    $t0, $12

idle:   b       idle                    # from now on everything happens in the handler
        nop

# The code copied to the vector: 4 instructions, jumping to the handler.
vector: la      $k0, handler
        jr      $k0
        nop

# ---------------------------------------------------------------------------- handler

# Every exception lands here with the interrupted address in EPC. $k0 and $k1 are reserved
# for this; any other register used must be saved and restored (the handler also owns $s0,
# $s7 and $gp, which the main program leaves alone).
handler:
        li      $k0, SAVE
        sw      $at, 0($k0)
        sw      $v0, 4($k0)
        sw      $a0, 8($k0)
        sw      $a1, 12($k0)
        sw      $t0, 16($k0)
        sw      $t1, 20($k0)
        sw      $t2, 24($k0)
        sw      $t3, 28($k0)
        sw      $t4, 32($k0)
        sw      $t5, 36($k0)
        sw      $t6, 40($k0)
        sw      $t7, 44($k0)
        sw      $t8, 48($k0)
        sw      $t9, 52($k0)
        sw      $ra, 56($k0)

        lw      $t0, I_STAT-IO($fp)     # what is asking, and allowed to
        lw      $t1, I_MASK-IO($fp)
        nop
        and     $s7, $t0, $t1
        nor     $t0, $s7, $zero         # acknowledge those: 0 in their I_STAT bits
        sw      $t0, I_STAT-IO($fp)

        andi    $t0, $s7, 0x40          # timer 2
        beqz    $t0, 1f
        nop
        jal     on_timer
        nop
1:      andi    $t0, $s7, 0x01          # vertical blank
        beqz    $t0, 2f
        nop
        jal     on_vblank
        nop

2:      li      $k0, SAVE
        lw      $at, 0($k0)
        lw      $v0, 4($k0)
        lw      $a0, 8($k0)
        lw      $a1, 12($k0)
        lw      $t0, 16($k0)
        lw      $t1, 20($k0)
        lw      $t2, 24($k0)
        lw      $t3, 28($k0)
        lw      $t4, 32($k0)
        lw      $t5, 36($k0)
        lw      $t6, 40($k0)
        lw      $t7, 44($k0)
        lw      $t8, 48($k0)
        lw      $t9, 52($k0)
        lw      $ra, 56($k0)
        mfc0    $k0, $14                # EPC: where to go back to
        nop
        jr      $k0
        rfe                             # in the delay slot: pops SR's interrupt-enable bits

# 100 times a second: tenths and seconds.
on_timer:
        lw      $t0, TICKS($gp)
        nop
        addiu   $t0, $t0, 1
        sltiu   $t1, $t0, TIMER_HZ / 10
        bnez    $t1, 1f
        sw      $t0, TICKS($gp)
        sw      $zero, TICKS($gp)       # a tenth of a second
        lw      $t0, TENTHS($gp)
        nop
        addiu   $t0, $t0, 1
        sltiu   $t1, $t0, 10
        bnez    $t1, 1f
        sw      $t0, TENTHS($gp)
        sw      $zero, TENTHS($gp)      # a second
        lw      $t0, SECONDS($gp)
        nop
        addiu   $t0, $t0, 1
        sw      $t0, SECONDS($gp)
1:      jr      $ra
        nop

# 60 times a second: show the buffer drawn last time, draw the next one.
on_vblank:
        move    $t7, $ra
        lw      $s0, BUFFER($gp)        # swap uses $s0 for the buffer
        jal     swap
        nop
        sw      $s0, BUFFER($gp)

        jal     gpu_wait                # clear: GP0(02h), in VRAM coordinates
        subu    $t0, $zero, $s0
        andi    $t0, $t0, 240
        sll     $t0, $t0, 16
        li      $t1, 0x02402018
        sw      $t1, GP0-IO($fp)
        sw      $t0, GP0-IO($fp)
        li      $t0, (240 << 16) | 320
        sw      $t0, GP0-IO($fp)

        # the tenths: 10 lights, the current one yellow
        lw      $t4, TENTHS($gp)
        li      $t5, 10                 # count
        li      $a0, (24 << 16) | 40    # y << 16 | x
        li      $a1, (16 << 16) | 20    # size
        li      $t6, 28                 # step
3:      li      $t1, 0x60404040
        bnez    $t4, 4f
        nop
        li      $t1, 0x6000e0ff
4:      jal     rect
        addiu   $t4, $t4, -1
        addiu   $t5, $t5, -1
        bnez    $t5, 3b
        addu    $a0, $a0, $t6

        # the seconds: 30 lights, as many lit as seconds (mod 30)
        lw      $t0, SECONDS($gp)
        li      $t1, 30
        divu    $t0, $t1
        mfhi    $t4
        li      $t5, 30
        li      $a0, (48 << 16) | 40
        li      $a1, (8 << 16) | 6
        li      $t6, 9
5:      li      $t1, 0x6040ff40
        bnez    $t4, 6f
        addiu   $t4, $t4, -1
        li      $t1, 0x60404040
        move    $t4, $zero
6:      jal     rect
        nop
        addiu   $t5, $t5, -1
        bnez    $t5, 5b
        addu    $a0, $a0, $t6

        # the ball: moves 3 pixels a frame each way, bouncing inside 0..304, 72..224
        lw      $t0, BALL_X($gp)
        lw      $t1, BALL_DX($gp)
        nop
        addu    $t0, $t0, $t1
        bltz    $t0, 7f
        slti    $t2, $t0, 305
        bnez    $t2, 8f
        nop
7:      subu    $t1, $zero, $t1         # turn round
        addu    $t0, $t0, $t1
        addu    $t0, $t0, $t1
8:      sw      $t0, BALL_X($gp)
        sw      $t1, BALL_DX($gp)
        lw      $t2, BALL_Y($gp)
        lw      $t3, BALL_DY($gp)
        nop
        addu    $t2, $t2, $t3
        slti    $t4, $t2, 72
        bnez    $t4, 9f
        slti    $t4, $t2, 225
        bnez    $t4, 10f
        nop
9:      subu    $t3, $zero, $t3
        addu    $t2, $t2, $t3
        addu    $t2, $t2, $t3
10:     sw      $t2, BALL_Y($gp)
        sw      $t3, BALL_DY($gp)
        sll     $a0, $t2, 16
        or      $a0, $a0, $t0
        li      $a1, (16 << 16) | 16
        li      $t1, 0x604080ff         # orange (li makes two instructions: not in a delay slot)
        jal     rect
        nop

        jr      $t7
        nop

# GP0(60h): a rectangle of colour $t1 (with the command), at $a0, size $a1.
rect:   move    $v0, $ra
        jal     gpu_wait
        nop
        sw      $t1, GP0-IO($fp)
        sw      $a0, GP0-IO($fp)
        jr      $v0
        sw      $a1, GP0-IO($fp)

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

# the handler's variables, from $gp
TICKS   = 0             # timer interrupts in this tenth of a second
TENTHS  = 4
SECONDS = 8
BUFFER  = 12            # the buffer being drawn
BALL_X  = 16
BALL_DX = 20
BALL_Y  = 24
BALL_DY = 28
state:  .word   0, 0, 0, 0, 40, 3, 100, 2
