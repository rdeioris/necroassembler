; Sprites: four bats flapping their wings across a night sky.
; Each bat is a 16x16 hardware sprite (OBJ) with three frames of animation, drawn from ASCII art
; into OBJ VRAM; a copy of OAM in IWRAM is updated every frame and copied to OAM in the vertical
; blank. The sky and the ground are a tiled background (BG0).
;
;   necro -t gba -o sprites.gba examples/gba/sprites.s

@ Sprites on the GBA:
@
@ * OAM ($07000000) has 128 entries of 8 bytes: attribute 0 (Y, shape, colours, bit 9 = hide),
@   attribute 1 (X in 9 bits, flips, size), attribute 2 (tile number, priority, palette) and a
@   fourth halfword used only for rotation and scaling. Shape and size together give the
@   dimensions: square shape with size 1 is 16x16.
@ * Sprite tiles live in OBJ VRAM ($06010000), 32 bytes a 4bpp tile. With REG_DISPCNT bit 6
@   set (1D mapping) a 16x16 sprite uses four consecutive tiles: top left, top right, bottom
@   left, bottom right. Attribute 2's tile number counts 32-byte tiles from $06010000.
@ * Sprite colours are the second half of palette RAM ($05000200).
@ * X is 9 bits and wraps at 512, so X = 496 shows a sprite 16 pixels off the left edge,
@   partly visible: that is how a sprite enters from the left.

        .cartridge
        .cartridge_title "SPRITES"

SHADOW_OAM = IWRAM                  @ 1 KiB copy of OAM, written during the frame
BAT_X      = IWRAM + 0x400          @ the bats' X positions, a word each
NUM_BATS   = 4
SKY_MAP    = VRAM + 31 * 0x800      @ BG0 map in screen block 31

        .arm
start:
        ldr     r0, =REG_DISPCNT    @ forced blank while loading
        mov     r1, #0x80
        strh    r1, [r0]

        @ palettes: BG colours from PALRAM, OBJ colours from PALRAM + $200
        ldr     r0, =bg_palette
        ldr     r1, =PALRAM
        mov     r2, #8
        bl      copy16
        ldr     r0, =obj_palette
        ldr     r1, =PALRAM + 0x200
        mov     r2, #4
        bl      copy16

        @ background tiles 0-3 (sky, star, grass, earth) in character block 0
        ldr     r0, =bg_art
        ldr     r1, =VRAM
        mov     r2, #1              @ 1 tile wide
        mov     r3, #4              @ 4 tiles high: tiles 0, 1, 2, 3 in that order
        bl      art_to_tiles

        @ the three bat frames, 2x2 tiles each, in OBJ VRAM: tiles 0-3, 4-7, 8-11
        ldr     r0, =bat_art
        ldr     r1, =VRAM + 0x10000
        mov     r2, #2
        mov     r3, #2
        bl      art_to_tiles        @ r0 and r1 advance past each frame
        mov     r2, #2
        mov     r3, #2
        bl      art_to_tiles
        mov     r2, #2
        mov     r3, #2
        bl      art_to_tiles

        @ the background map: sky with stars scattered at random, grass on row 17, earth below
        ldr     r0, =SKY_MAP
        ldr     r5, =1103515245     @ r5, r6: a linear congruential random number generator
        mov     r6, #1
        mov     r1, #0              @ r1 = cell index 0-1023
.map:   mov     r3, r1, lsr #5      @ r3 = row
        cmp     r3, #17
        moveq   r2, #2              @ row 17: grass
        movhi   r2, #3              @ below: earth
        bhs     .put
        mla     r6, r5, r6, r5      @ sky: seed = seed * a + a, a star when 5 bits of it are 0
        mov     r2, #0
        tst     r6, #0x1f0000
        moveq   r2, #1
.put:   strh    r2, [r0], #2
        add     r1, r1, #1
        cmp     r1, #1024
        bne     .map

        @ the shadow OAM: every entry hidden (attribute 0 bit 9 without rotation = hide)
        ldr     r0, =SHADOW_OAM
        mov     r1, #0x200
        mov     r2, #128
.hide:  strh    r1, [r0], #8
        subs    r2, r2, #1
        bne     .hide

        @ the bats' starting X positions
        ldr     r0, =bat_start_x
        ldr     r1, =BAT_X
        mov     r2, #NUM_BATS
.bx:    ldr     r3, [r0], #4
        str     r3, [r1], #4
        subs    r2, r2, #1
        bne     .bx

        ldr     r0, =REG_BG0CNT     @ BG0: character block 0, screen block 31, priority 3
        ldr     r1, =(31 << 8) | 3  @ (sprites have priority 0, in front)
        strh    r1, [r0]
        @ mode 0, 1D sprite mapping (bit 6), BG0 (bit 8) and sprites (bit 12) on
        ldr     r0, =REG_DISPCNT
        ldr     r1, =(1 << 6) | (1 << 8) | (1 << 12)
        strh    r1, [r0]

        mov     r11, #0             @ r11 = frame counter
main:
        @ move and animate each bat in the shadow OAM
        ldr     r10, =SHADOW_OAM
        ldr     r9, =BAT_X
        ldr     r8, =bat_table
        mov     r7, #0              @ r7 = bat number
.bat:   ldrb    r0, [r8], #1        @ base Y
        ldrb    r1, [r8], #1        @ speed in pixels a frame
        ldrb    r2, [r8], #1        @ phase of the bobbing
        ldrb    r3, [r8], #1        @ animation speed: a step every 2^n frames

        ldr     r4, [r9]            @ X += speed; past the right edge, back to -16
        add     r4, r4, r1
        cmp     r4, #240
        subge   r4, r4, #256
        str     r4, [r9], #4

        add     r5, r2, r11         @ Y = base + sine[(frame + phase) / 2 mod 32]
        mov     r5, r5, lsr #1
        and     r5, r5, #31
        ldr     r6, =bob
        ldrsb   r5, [r6, r5]
        add     r0, r0, r5

        mov     r5, r11, lsr r3     @ animation step = (frame >> shift + bat) mod 4
        add     r5, r5, r7
        and     r5, r5, #3
        ldr     r6, =anim
        ldrb    r5, [r6, r5]        @ step 0-3 -> frame 0, 1, 2, 1
        mov     r5, r5, lsl #2      @ 4 tiles a frame

        and     r0, r0, #0xff       @ attribute 0: Y, square shape, 16 colours
        strh    r0, [r10], #2
        ldr     r6, =0x1ff          @ attribute 1: X (9 bits), size 1 (16x16 when square)
        and     r4, r4, r6
        orr     r4, r4, #1 << 14
        strh    r4, [r10], #2
        strh    r5, [r10], #4       @ attribute 2: tile, priority 0, palette 0
        add     r7, r7, #1
        cmp     r7, #NUM_BATS
        bne     .bat

        bl      wait_vblank         @ now copy the shadow OAM: 1 KiB, during the vertical blank
        ldr     r0, =SHADOW_OAM
        ldr     r1, =OAM
        mov     r2, #1024 / 32
.oam:   ldmia   r0!, {r3-r10}
        stmia   r1!, {r3-r10}
        subs    r2, r2, #1
        bne     .oam

        add     r11, r11, #1
        b       main

@ ---------------------------------------------------------------------------------------------
@ wait_vblank: returns at the start of the vertical blank (VCOUNT reaches 160)
wait_vblank:
        ldr     r0, =REG_VCOUNT
.in:    ldrh    r1, [r0]            @ if already in the blank, wait for it to end first
        cmp     r1, #160
        bhs     .in
.out:   ldrh    r1, [r0]
        cmp     r1, #160
        blo     .out
        bx      lr

@ copy16: r0 = source, r1 = destination, r2 = halfwords
copy16:
        ldrh    r3, [r0], #2
        strh    r3, [r1], #2
        subs    r2, r2, #1
        bne     copy16
        bx      lr

@ art_to_tiles: r0 = ASCII art ('.' = colour 0, '1'-'9' = colours 1-9), r2 tiles wide and
@ r3 tiles high (rows of r2 * 8 characters); r1 = 4bpp tiles, written left to right, top to
@ bottom. Returns r0 and r1 just past the art and the tiles.
art_to_tiles:
        push    {r4-r9, lr}
        mov     r8, r2, lsl #3      @ r8 = characters in a row of the art
        mov     r9, r0              @ r9 = this row of tiles in the art
.trow:  mov     r7, #0              @ r7 = tile column
.tile:  add     r4, r9, r7, lsl #3  @ r4 = this tile's first row
        mov     r6, #8              @ 8 rows
.row:   mov     r0, #0              @ r0 = 8 pixels, a nibble each, left pixel in bits 0-3
        mov     r5, #0
.px:    ldrb    lr, [r4, r5]
        subs    lr, lr, #'0'        @ a digit becomes its value, '.' (below '0') becomes 0
        movlt   lr, #0
        mov     r12, r5, lsl #2
        orr     r0, r0, lr, lsl r12
        add     r5, r5, #1
        cmp     r5, #8
        bne     .px
        str     r0, [r1], #4
        add     r4, r4, r8          @ next row of the art
        subs    r6, r6, #1
        bne     .row
        add     r7, r7, #1
        cmp     r7, r2
        bne     .tile
        add     r9, r9, r8, lsl #3  @ next row of tiles: 8 rows of the art further
        subs    r3, r3, #1
        bne     .trow
        mov     r0, r9
        pop     {r4-r9, pc}

@ ---------------------------------------------------------------------------------------------
.macro rgb red, green, blue
        .hword  (red) | ((green) << 5) | ((blue) << 10)
.endmacro

bg_palette:
        rgb     2, 3, 9             @ 0: backdrop
        rgb     3, 4, 12            @ 1: sky
        rgb     31, 31, 20          @ 2: star
        rgb     8, 22, 6            @ 3: grass
        rgb     4, 14, 4            @ 4: dark grass
        rgb     12, 8, 4            @ 5: earth
        rgb     9, 6, 3             @ 6: dark earth
        rgb     16, 26, 31          @ 7: faint star
obj_palette:
        rgb     0, 0, 0             @ 0: transparent
        rgb     12, 5, 16           @ 1: body
        rgb     20, 10, 24          @ 2: wings
        rgb     31, 28, 6           @ 3: eyes

bg_art:
        .ascii  "11111111"          @ tile 0: sky
        .ascii  "11111111"
        .ascii  "11111111"
        .ascii  "11111111"
        .ascii  "11111111"
        .ascii  "11111111"
        .ascii  "11111111"
        .ascii  "11111111"
        .ascii  "11111111"          @ tile 1: a star
        .ascii  "11171111"
        .ascii  "11727111"
        .ascii  "17222711"
        .ascii  "11727111"
        .ascii  "11171111"
        .ascii  "11111111"
        .ascii  "11111111"
        .ascii  "13111131"          @ tile 2: grass
        .ascii  "33313333"
        .ascii  "34333433"
        .ascii  "44344443"
        .ascii  "44444444"
        .ascii  "55455545"
        .ascii  "55555555"
        .ascii  "56555565"
        .ascii  "55555555"          @ tile 3: earth
        .ascii  "55565555"
        .ascii  "55555556"
        .ascii  "65555555"
        .ascii  "55555655"
        .ascii  "55655555"
        .ascii  "55555555"
        .ascii  "55555565"

bat_art:
        .ascii  "................"  @ frame 0: wings up
        .ascii  "2..............2"
        .ascii  "22............22"
        .ascii  "222..........222"
        .ascii  "2222.1....1.2222"
        .ascii  ".22221111112222."
        .ascii  "..222131131222.."
        .ascii  "...2211111122..."
        .ascii  "....21111112...."
        .ascii  ".....111111....."
        .ascii  "......1..1......"
        .ascii  "................"
        .ascii  "................"
        .ascii  "................"
        .ascii  "................"
        .ascii  "................"
        .ascii  "................"  @ frame 1: wings level
        .ascii  "................"
        .ascii  "................"
        .ascii  "................"
        .ascii  ".....1....1....."
        .ascii  "2....111111....2"
        .ascii  "22..21311312..22"
        .ascii  "2222211111122222"
        .ascii  ".22221111112222."
        .ascii  "...2.111111.2..."
        .ascii  "......1..1......"
        .ascii  "................"
        .ascii  "................"
        .ascii  "................"
        .ascii  "................"
        .ascii  "................"
        .ascii  "................"  @ frame 2: wings down
        .ascii  "................"
        .ascii  "................"
        .ascii  "................"
        .ascii  ".....1....1....."
        .ascii  ".....111111....."
        .ascii  "....21311312...."
        .ascii  "...2211111122..."
        .ascii  "..222111111222.."
        .ascii  ".2222.1111.2222."
        .ascii  "2222..1..1..2222"
        .ascii  "222..........222"
        .ascii  "22............22"
        .ascii  "2..............2"
        .ascii  "................"
        .ascii  "................"

        .align  2
bat_start_x:
        .word   10, 90, 170, -40
bat_table:                          @ base Y, speed, bobbing phase, animation shift
        .byte   24, 1, 0, 3
        .byte   56, 2, 20, 2
        .byte   88, 1, 40, 3
        .byte   104, 2, 10, 2
anim:   .byte   0, 1, 2, 1          @ animation step -> frame
bob:                                @ 6 * sin(2 * pi * n / 32)
        .byte   0, 1, 2, 3, 4, 5, 5, 6, 6, 6, 5, 5, 4, 3, 2, 1
        .byte   0, -1, -2, -3, -4, -5, -5, -6, -6, -6, -5, -5, -4, -3, -2, -1
