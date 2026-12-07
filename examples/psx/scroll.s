# Scroll: a tiled sky drifting diagonally behind hills that scroll twice as fast.
# The PlayStation has no tile layers or scroll registers: the GPU redraws the picture every
# frame, and scrolling is a matter of where things are drawn. The sky is a single 320x240
# textured rectangle whose texture coordinates start at the scroll position; a texture
# window (GP0 E2h) makes the 32x32 tile repeat forever in both directions. The hills are
# 32x32 tiles from a map, drawn with the drawing offset (GP0 E5h) moved left by the fine
# scroll: the GPU adds it to every position, so the code only deals in whole tiles.
#
#   necro -t psx -o scroll.exe examples/psx/scroll.s

TEX_X           = 320           # three 32x32 tiles: sky, grass, brick, side by side
DRAW_MODE       = 0xe1000600 | 0x100 | (TEX_X / 64)    # GP0(E1h): dither, draw on the
                                # shown area, 15-bit texels (bits 7-8 = 2), page at x 320
BUFFER          = 0x80100000    # where the tiles are built before going to VRAM
GROUND          = 208           # y of the lowest row of hills

# registers kept across the frame
#   $s0  buffer being drawn: 0 (VRAM lines 0-239) or 1 (lines 240-479)
#   $s1  frame counter: the scroll positions follow from it
#   $s4  first VRAM line of the buffer being drawn
#   $fp  IO, the base of the hardware registers

start:  la      $fp, IO
        sw      $zero, I_MASK-IO($fp)   # no interrupts: the vertical blank is polled
        move    $s0, $zero
        move    $s1, $zero
        jal     gpu_init
        nop
        jal     make_tiles
        nop

frame:  jal     vsync
        nop
        jal     swap
        nop
        subu    $s4, $zero, $s0
        andi    $s4, $s4, 240

        # The sky. E2h: texture coordinates are ANDed with NOT (mask * 8) and ORed with
        # (offset AND mask) * 8: a mask of 1Ch keeps 5 bits, a 32-texel tile at offset 0.
        la      $a0, sky_window
        jal     gp0_send
        li      $a1, 1
        jal     gpu_wait
        nop
        li      $t0, 0x64808080         # GP0(64h): textured rectangle
        sw      $t0, GP0-IO($fp)
        sw      $zero, GP0-IO($fp)      # at 0,0
        andi    $t0, $s1, 0xff          # u: one texel a frame to the right
        srl     $t1, $s1, 1             # v: half a texel a frame down
        andi    $t1, $t1, 0xff
        sll     $t1, $t1, 8
        or      $t0, $t0, $t1
        sw      $t0, GP0-IO($fp)        # v << 8 | u (no CLUT: 15-bit texels)
        li      $t0, (240 << 16) | 320  # the whole screen
        sw      $t0, GP0-IO($fp)

        # The hills: two pixels a frame. The drawing offset takes the fine part (0-31
        # pixels to the left), the map the coarse part (which column comes first).
        la      $a0, no_window
        jal     gp0_send
        li      $a1, 1
        sll     $t0, $s1, 1             # hill scroll position
        andi    $t1, $t0, 31
        subu    $t1, $zero, $t1         # x offset: -fine (11 bits, signed)
        andi    $t1, $t1, 0x7ff
        sll     $t2, $s4, 11            # y offset: the buffer's first line
        or      $t1, $t1, $t2
        lui     $t2, 0xe500             # GP0(E5h): drawing offset
        or      $t1, $t1, $t2
        sw      $t1, GP0-IO($fp)
        srl     $s2, $t0, 5             # $s2: first map column
        move    $s3, $zero              # $s3: x on screen, 0, 32, ... 320
column: andi    $t0, $s2, 15
        la      $t1, map
        addu    $t0, $t0, $t1
        lbu     $t5, 0($t0)             # $t5: height in tiles
        li      $t4, GROUND             # $t4: y, going up
tile:   addiu   $t5, $t5, -1
        li      $t6, 64                 # u: brick, or grass on the top tile
        bnez    $t5, 1f
        nop
        li      $t6, 32
1:      jal     gpu_wait
        nop
        li      $t0, 0x64808080
        sw      $t0, GP0-IO($fp)
        sll     $t0, $t4, 16
        or      $t0, $t0, $s3
        sw      $t0, GP0-IO($fp)        # y << 16 | x
        sw      $t6, GP0-IO($fp)        # v = 0, u
        li      $t0, (32 << 16) | 32
        sw      $t0, GP0-IO($fp)
        bnez    $t5, tile
        addiu   $t4, $t4, -32
        addiu   $s3, $s3, 32
        li      $t0, 352                # 11 columns: one more than fits, for the fine scroll
        bne     $s3, $t0, column
        addiu   $s2, $s2, 1

        b       frame
        addiu   $s1, $s1, 1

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


# Builds the three tiles in RAM, 96x32 15-bit pixels (blue << 10 | green << 5 | red), and
# copies them to VRAM with GP0(A0h).
#   sky:   diamonds, d = |x - 16| + |y - 16| shading the blue
#   grass: 8 lines of grass over bricks;  brick: bricks only
make_tiles:
        move    $t6, $ra
        li      $a0, BUFFER
        move    $t4, $zero              # $t4: y
tile_y: move    $t5, $zero              # $t5: x across the three tiles
tile_x: andi    $t0, $t5, 31            # $t0: x in the tile
        srl     $t1, $t5, 5             # $t1: which tile
        bnez    $t1, bricks
        nop
        addiu   $t2, $t0, -16           # sky
        abs     $t2, $t2
        addiu   $t3, $t4, -16
        abs     $t3, $t3
        addu    $t2, $t2, $t3           # d, 0..32
        srl     $t3, $t2, 2
        addiu   $v0, $t3, 2             # red 2..10
        addiu   $t3, $t3, 6             # green 6..14
        sll     $t3, $t3, 5
        or      $v0, $v0, $t3
        srl     $t3, $t2, 1
        addiu   $t3, $t3, 12            # blue 12..28
        sll     $t3, $t3, 10
        b       store
        or      $v0, $v0, $t3

bricks: li      $t3, 1                  # the grass tile has grass on its first 8 lines
        bne     $t1, $t3, brick
        sltiu   $t3, $t4, 8
        beqz    $t3, brick
        li      $t3, 26                 # grass: green fading down, red and blue low
        subu    $t3, $t3, $t4
        sll     $t3, $t3, 5
        b       store
        ori     $v0, $t3, (4 << 10) | 6

brick:  srl     $t2, $t4, 3             # brick row; odd rows are shifted by 8
        andi    $t2, $t2, 1
        sll     $t2, $t2, 3
        addu    $t2, $t2, $t0
        andi    $t2, $t2, 15
        li      $t3, 15
        beq     $t2, $t3, mortar        # the last column of each brick
        andi    $t2, $t4, 7
        li      $t3, 7
        beq     $t2, $t3, mortar        # the last line of each brick
        xor     $t2, $t0, $t4           # brick: brown, a little uneven
        andi    $t2, $t2, 3
        addiu   $v0, $t2, 20
        b       store
        ori     $v0, $v0, (5 << 10) | (10 << 5)
mortar: li      $v0, (12 << 10) | (13 << 5) | 13

store:  sh      $v0, 0($a0)
        addiu   $a0, $a0, 2
        addiu   $t5, $t5, 1
        li      $t0, 96
        bne     $t5, $t0, tile_x
        nop
        addiu   $t4, $t4, 1
        li      $t0, 32
        bne     $t4, $t0, tile_y
        nop

        la      $a0, tiles_header       # A0h, destination, size, then the pixels
        jal     gp0_send
        li      $a1, 3
        li      $a0, BUFFER
        jal     gp0_data
        li      $a1, 96 * 32 / 2
        la      $a0, flush
        jal     gp0_send
        li      $a1, 1
        jr      $t6
        nop

# --------------------------------------------------------------------------------- data

        .align  2
draw_setup:
        .word   DRAW_MODE               # rectangles take their texture page from here
        .word   0xe2000000              # GP0(E2h): no texture window
        .word   0xe6000000              # GP0(E6h): no mask bit
flush:  .word   0x01000000              # GP0(01h): clear the texture cache
sky_window:
        .word   0xe2000000 | (0x1c << 5) | 0x1c     # repeat u and v every 32 texels
no_window:
        .word   0xe2000000
tiles_header:
        .word   0xa0000000, TEX_X, (32 << 16) | 96

# The hills: the height of each column in tiles, looping every 16 columns
map:    .byte   1, 1, 2, 2, 1, 1, 1, 2, 3, 3, 2, 1, 1, 2, 3, 2
