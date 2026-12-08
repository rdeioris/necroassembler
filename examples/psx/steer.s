# Steer: the bouncing ball from bounce.s, steered with the pad in port 1.
# Each frame the pad is read through SIO0 as in input.s; the d-pad turns the ball (Left
# and Right set where it goes across, Up and Down where it goes down) and Cross held makes
# it twice as fast. It still bounces off the edges. In the debugger, run it and use the
# arrow keys and Z (Cross), a gamepad, or the on-screen pad beside the GPU view.
#
#   necro -t psx -o steer.exe examples/psx/steer.s          (ball.tim next to steer.s)

BACKGROUND      = 0x02402010    # GP0(02h) fill, colour 0x00BBGGRR: a dark blue
SCREEN_W        = 320
SCREEN_H        = 240

# registers kept across the frame
#   $s0  buffer being drawn: 0 (VRAM lines 0-239) or 1 (lines 240-479)
#   $s1  x of the sprite's top left corner     $s3  pixels it moves across each frame
#   $s2  y                                     $s4  pixels it moves down each frame
#   $s5  the buttons, 1 = pressed (bit 4-7 Up Right Down Left, 14 Cross)
#   $fp  IO, the base of the hardware registers

SPEED           = 2             # pixels a frame, each way

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)   # no interrupts: the vertical blank is polled
        move    $s0, $zero
        li      $s1, 40                 # start at 40, 30
        li      $s2, 30
        li      $s3, SPEED              # moving right and down
        li      $s4, SPEED
        jal     gpu_init
        nop
        jal     pad_init
        nop
        jal     ball_load               # the picture and its colours into VRAM
        nop

frame:  jal     vsync                   # wait for the beam to leave the picture
        nop
        jal     swap                    # show what we drew, draw into the other buffer
        nop
        jal     clear
        nop
        jal     draw_sprite
        nop
        jal     read_pad
        nop
        move    $s5, $v0
        jal     steer
        nop
        jal     move
        nop
        andi    $t0, $s5, 0x4000        # Cross: a second step this frame
        beqz    $t0, frame
        nop
        jal     move
        nop
        b       frame
        nop

# The d-pad sets the direction: a button held points that way, the other axis keeps going.
steer:  andi    $t0, $s5, 0x80          # Left
        beqz    $t0, 1f
        andi    $t0, $s5, 0x20          # Right
        li      $s3, -SPEED
1:      beqz    $t0, 2f
        andi    $t0, $s5, 0x10          # Up
        li      $s3, SPEED
2:      beqz    $t0, 3f
        andi    $t0, $s5, 0x40          # Down
        li      $s4, -SPEED
3:      beqz    $t0, 4f
        nop
        li      $s4, SPEED
4:      jr      $ra
        nop

# ---------------------------------------------------------------------------- drawing

# Fills the buffer being drawn with the background. GP0(02h) takes VRAM coordinates: the
# drawing offset does not apply to it.
clear:  move    $t6, $ra
        jal     gpu_wait
        nop
        li      $t0, BACKGROUND
        sw      $t0, GP0-IO($fp)
        subu    $t0, $zero, $s0         # 0 or -1 ...
        andi    $t0, $t0, 240           # ... so 0 or 240: the buffer's first line
        sll     $t0, $t0, 16
        sw      $t0, GP0-IO($fp)        # top left: y << 16 | x
        li      $t0, (SCREEN_H << 16) | SCREEN_W
        jr      $t6
        sw      $t0, GP0-IO($fp)        # size: height << 16 | width

# GP0(64h): a textured rectangle of any size. Four words: the command with a colour that
# tints the texture (80h is 1.0, the texture's own colours), the top left corner, where the
# texture is (CLUT, v, u), and the size. The texture page comes from GP0(E1h), in gpu_init.
draw_sprite:
        move    $t6, $ra
        jal     gpu_wait
        nop
        li      $t0, 0x64808080         # GP0(64h), tint 80h 80h 80h
        sw      $t0, GP0-IO($fp)
        sll     $t0, $s2, 16            # y << 16 | x
        or      $t0, $t0, $s1
        sw      $t0, GP0-IO($fp)
        li      $t0, (ball_clut << 16) | (ball_v << 8) | ball_u
        sw      $t0, GP0-IO($fp)
        li      $t0, (ball_h << 16) | ball_w
        jr      $t6
        sw      $t0, GP0-IO($fp)

# Moves the sprite one step, and turns it round at the edges of the screen. A step that
# leaves the screen is taken back: the sprite stays put for that frame and goes the other way.
move:   addu    $s1, $s1, $s3           # x += across
        sltiu   $t0, $s1, SCREEN_W - ball_w + 1     # 0 <= x <= 288? (a negative x is a
        bnez    $t0, 1f                 #   huge number unsigned, so one test does both)
        nop
        subu    $s3, $zero, $s3         # no: the other way ...
        addu    $s1, $s1, $s3           # ... and back where it was
1:      addu    $s2, $s2, $s4           # y += down
        sltiu   $t0, $s2, SCREEN_H - ball_h + 1
        bnez    $t0, 2f
        nop
        subu    $s4, $zero, $s4
        addu    $s2, $s2, $s4
2:      jr      $ra
        nop

# ---------------------------------------------------------------------------------- GPU

# Display 320x240 in 15-bit colour (GP1), then the drawing mode (GP0) with the sprite's
# texture page.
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
        li      $t0, 0xe1000600 | ball_tpage    # GP0(E1h): dither, may draw on the shown
        jr      $t6                             #   area, texture page of the ball
        sw      $t0, GP0-IO($fp)

# Waits for the vertical blank: I_STAT bit 0 goes up when it starts, interrupt enabled or
# not; writing 0 to the bit acknowledges it.
vsync:  lw      $t0, I_STAT-IO($fp)
        nop                             # load delay: $t0 is not ready yet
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

# --------------------------------------------------------------- from the TIM converter

# ball: 32x32 4bpp TIM at VRAM 640,0 (8x32 units), CLUT at 0,480
ball_tpage = 0x000A        # texture page 10, 0, 4bpp
ball_clut = 0x7800
ball_u = 0
ball_v = 0
ball_w = 32
ball_h = 32
        .align  2
ball:
        .incbin "ball.tim"

# Copies ball to VRAM: GP0(A0h) commands fed by DMA channel 2. Uses $t0-$t2.
ball_load:
        la      $t0, IO
        lw      $t1, DPCR-IO($t0)
        nop
        ori     $t1, $t1, 0x0800        # DMA 2 (GPU) on
        sw      $t1, DPCR-IO($t0)
        li      $t1, 0x04000002         # GP1(04h): DMA direction CPU -> GP0
        sw      $t1, GP1-IO($t0)
1:      lw      $t1, GPUSTAT-IO($t0)    # the CLUT: wait until the GPU takes a command
        lui     $t2, 0x0400
        and     $t1, $t1, $t2
        beqz    $t1, 1b
        nop
        lui     $t1, 0xa000             # GP0(A0h): copy to VRAM
        sw      $t1, GP0-IO($t0)
        li      $t1, 0x01E00000         # x 0, y 480
        sw      $t1, GP0-IO($t0)
        li      $t1, 0x00010010         # height, width: 16x1 units
        sw      $t1, GP0-IO($t0)
        la      $t1, ball + 20
        sw      $t1, D2_MADR-IO($t0)
        li      $t1, 0x00010008         # 1 blocks of 8 words
        sw      $t1, D2_BCR-IO($t0)
        li      $t1, 0x01000201         # from RAM, block mode, start
        sw      $t1, D2_CHCR-IO($t0)
2:      lw      $t1, D2_CHCR-IO($t0)
        lui     $t2, 0x0100
        and     $t1, $t1, $t2
        bnez    $t1, 2b                 # until the DMA is done
        nop
1:      lw      $t1, GPUSTAT-IO($t0)    # the image: wait until the GPU takes a command
        lui     $t2, 0x0400
        and     $t1, $t1, $t2
        beqz    $t1, 1b
        nop
        lui     $t1, 0xa000             # GP0(A0h): copy to VRAM
        sw      $t1, GP0-IO($t0)
        li      $t1, 0x00000280         # x 640, y 0
        sw      $t1, GP0-IO($t0)
        li      $t1, 0x00200008         # height, width: 8x32 units
        sw      $t1, GP0-IO($t0)
        la      $t1, ball + 64
        sw      $t1, D2_MADR-IO($t0)
        li      $t1, 0x00080010         # 8 blocks of 16 words
        sw      $t1, D2_BCR-IO($t0)
        li      $t1, 0x01000201         # from RAM, block mode, start
        sw      $t1, D2_CHCR-IO($t0)
2:      lw      $t1, D2_CHCR-IO($t0)
        lui     $t2, 0x0100
        and     $t1, $t1, $t2
        bnez    $t1, 2b                 # until the DMA is done
        nop
        lui     $t1, 0x0100             # GP0(01h): clear the texture cache
        sw      $t1, GP0-IO($t0)
        jr      $ra
        nop
