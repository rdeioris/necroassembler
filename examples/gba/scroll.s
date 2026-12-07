; Scroll: clouds drifting over a tiled floor, two layers scrolling at different speeds.
; BG1, a 256x256 checkerboard floor, scrolls slowly down and to the right; BG0, a 512x256 layer of
; clouds, scrolls faster to the left while bobbing up and down. Both use the hardware scroll
; registers REG_BGxHOFS and REG_BGxVOFS, written once a frame in the vertical blank.
;
;   necro -t gba -o scroll.gba examples/gba/scroll.s

@ Scrolling a tiled background:
@
@ * Each text background (modes 0 and 1) has a horizontal and a vertical offset register,
@   9 bits each: the pixel of the map shown at the top left corner of the screen. The map wraps
@   around at its edges, so increasing an offset forever scrolls forever.
@ * The registers are write-only: keep the values in RAM (here in registers) and write them
@   during the vertical blank, so that the whole picture moves at once instead of tearing.
@ * A background's size (REG_BGxCNT bits 14-15) picks 256x256, 512x256, 256x512 or 512x512.
@   A 512-wide map is two 32x32 screen blocks side by side: columns 0-31 in the first, 32-63 in
@   the next one.
@ * Colour 0 of a 4bpp tile is transparent: the clouds' layer shows the floor around them.

        .cartridge
        .cartridge_title "SCROLL"

FLOOR_MAP  = VRAM + 28 * 0x800      @ BG1: one screen block (256x256)
CLOUD_MAP  = VRAM + 29 * 0x800      @ BG0: screen blocks 29 and 30 (512x256)
FLOOR_TILE = 1                      @ tiles 1 and 2: light and dark floor
CLOUD_TILE = 3                      @ tiles 3-10: a 32x16 cloud, 4 tiles wide, 2 high

        .arm
start:
        ldr     r0, =REG_DISPCNT    @ forced blank while loading
        mov     r1, #0x80
        strh    r1, [r0]

        ldr     r0, =VRAM           @ clear the tiles and maps: tile 0 stays all transparent
        mov     r1, #0x10000
        bl      clear

        ldr     r0, =palette        @ 10 background colours
        ldr     r1, =PALRAM
        mov     r2, #10
.pal:   ldrh    r3, [r0], #2
        strh    r3, [r1], #2
        subs    r2, r2, #1
        bne     .pal

        ldr     r0, =floor_art      @ tiles 1 and 2
        ldr     r1, =VRAM + FLOOR_TILE * 32
        mov     r2, #1
        mov     r3, #2
        bl      art_to_tiles
        ldr     r0, =cloud_art      @ tiles 3-10
        ldr     r1, =VRAM + CLOUD_TILE * 32
        mov     r2, #4
        mov     r3, #2
        bl      art_to_tiles

        @ BG1's map: a checkerboard of the two floor tiles, in squares of 2x2 tiles
        ldr     r0, =FLOOR_MAP
        mov     r1, #0              @ r1 = cell 0-1023: row in bits 5-9, column in bits 0-4
.floor: eor     r2, r1, r1, lsr #5  @ (column xor row), bit 1
        mov     r2, r2, lsr #1
        and     r2, r2, #1
        add     r2, r2, #FLOOR_TILE
        strh    r2, [r0], #2
        add     r1, r1, #1
        cmp     r1, #1024
        bne     .floor

        @ BG0's map: twelve clouds at random places of the 64x32 map
        ldr     r5, =1103515245     @ r5, r6: a linear congruential random number generator
        ldr     r6, =12345
        mov     r7, #12
.cloud: mla     r6, r5, r6, r5      @ random column 0-59 (the cloud is 4 columns wide)
        mov     r1, r6, lsr #26     @ 0-63
        cmp     r1, #60
        subhs   r1, r1, #4
        mla     r6, r5, r6, r5      @ random row 0-29
        mov     r2, r6, lsr #27     @ 0-31
        cmp     r2, #30
        subhs   r2, r2, #2
        bl      put_cloud
        subs    r7, r7, #1
        bne     .cloud

        @ BG0: priority 0, character block 0, screen block 29, size 1 (512x256)
        ldr     r0, =REG_BG0CNT
        ldr     r1, =0 | (29 << 8) | (1 << 14)
        strh    r1, [r0]
        @ BG1: priority 1, character block 0, screen block 28, size 0 (256x256)
        ldr     r0, =REG_BG1CNT
        ldr     r1, =1 | (28 << 8)
        strh    r1, [r0]
        ldr     r0, =REG_DISPCNT    @ mode 0, BG0 and BG1 on
        ldr     r1, =(1 << 8) | (1 << 9)
        strh    r1, [r0]

        mov     r11, #0             @ r11 = frame counter
main:
        bl      wait_vblank
        ldr     r0, =IO

        mov     r1, r11, lsr #1     @ the floor: the offsets decrease, so the picture moves
        rsb     r1, r1, #0          @ right half a pixel a frame...
        strh    r1, [r0, #REG_BG1HOFS - IO]
        mov     r1, r11, lsr #2     @ ...and down a quarter of a pixel a frame
        rsb     r1, r1, #0
        strh    r1, [r0, #REG_BG1VOFS - IO]

        mov     r1, r11             @ the clouds: a pixel a frame the other way: the offset
        strh    r1, [r0, #REG_BG0HOFS - IO] @ grows, so the picture moves left
        mov     r1, r11, lsr #2     @ and up and down: the offset follows a sine
        and     r1, r1, #31
        ldr     r2, =wave
        ldrsb   r1, [r2, r1]
        strh    r1, [r0, #REG_BG0VOFS - IO] @ negative values work: only 9 bits count

        add     r11, r11, #1
        b       main

@ ---------------------------------------------------------------------------------------------
@ put_cloud: the 4x2 tiles of the cloud at column r1, row r2 of BG0's 64x32 map
put_cloud:
        push    {r4-r7, lr}
        mov     r4, #CLOUD_TILE     @ r4 = tile number
        mov     r7, #2              @ 2 rows
.row:   mov     r6, #4              @ 4 columns
        mov     r3, r1
.col:   ldr     r0, =CLOUD_MAP      @ the cell's address: columns 32-63 are in the second
        cmp     r3, #32             @ screen block, 2 KiB further
        addhs   r0, r0, #0x800
        and     r12, r3, #31
        add     r12, r12, r2, lsl #5    @ cell = row * 32 + column
        add     r0, r0, r12, lsl #1
        strh    r4, [r0]
        add     r4, r4, #1
        add     r3, r3, #1
        subs    r6, r6, #1
        bne     .col
        add     r2, r2, #1
        subs    r7, r7, #1
        bne     .row
        pop     {r4-r7, pc}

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

@ clear: r0 = address, r1 = bytes (a multiple of 32)
clear:
        push    {r4-r9}
        mov     r2, #0
        mov     r3, #0
        mov     r4, #0
        mov     r5, #0
        mov     r6, #0
        mov     r7, #0
        mov     r8, #0
        mov     r9, #0
.loop:  stmia   r0!, {r2-r9}
        subs    r1, r1, #32
        bne     .loop
        pop     {r4-r9}
        bx      lr

@ art_to_tiles: r0 = ASCII art ('.' = colour 0, '1'-'9' = colours 1-9), r2 tiles wide and
@ r3 tiles high (rows of r2 * 8 characters); r1 = 4bpp tiles, written left to right, top to
@ bottom
art_to_tiles:
        push    {r4-r9, lr}
        mov     r8, r2, lsl #3      @ r8 = characters in a row of the art
        mov     r9, r0              @ r9 = this row of tiles in the art
.trow:  mov     r7, #0              @ r7 = tile column
.tile:  add     r4, r9, r7, lsl #3  @ r4 = this tile's first row
        mov     r6, #8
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
        add     r4, r4, r8
        subs    r6, r6, #1
        bne     .row
        add     r7, r7, #1
        cmp     r7, r2
        bne     .tile
        add     r9, r9, r8, lsl #3
        subs    r3, r3, #1
        bne     .trow
        pop     {r4-r9, pc}

@ ---------------------------------------------------------------------------------------------
.macro rgb red, green, blue
        .hword  (red) | ((green) << 5) | ((blue) << 10)
.endmacro

palette:
        rgb     0, 0, 0             @ 0: backdrop (hidden: the floor covers the screen)
        rgb     18, 22, 28          @ 1: cloud outline
        rgb     31, 31, 31          @ 2: cloud
        rgb     24, 26, 30          @ 3: cloud shade
        rgb     26, 20, 12          @ 4: light floor
        rgb     30, 25, 17          @ 5: light floor, highlight
        rgb     20, 14, 8           @ 6: light floor, shadow
        rgb     12, 8, 6            @ 7: dark floor
        rgb     16, 11, 8           @ 8: dark floor, highlight
        rgb     8, 5, 4             @ 9: dark floor, shadow

floor_art:
        .ascii  "55555556"          @ tile 1: light, bevelled
        .ascii  "54444446"
        .ascii  "54444446"
        .ascii  "54444446"
        .ascii  "54444446"
        .ascii  "54444446"
        .ascii  "54444446"
        .ascii  "66666666"
        .ascii  "88888889"          @ tile 2: dark, bevelled
        .ascii  "87777779"
        .ascii  "87777779"
        .ascii  "87777779"
        .ascii  "87777779"
        .ascii  "87777779"
        .ascii  "87777779"
        .ascii  "99999999"

cloud_art:                          @ 32x16: tiles 3-6 on top, 7-10 below
        .ascii  "................................"
        .ascii  "............1111................"
        .ascii  "..........11222211......1111...."
        .ascii  ".........1222222221...11222211.."
        .ascii  "......11122222222221112222222211"
        .ascii  ".....12222222222222222222222221."
        .ascii  "...112222222222222222222222221.."
        .ascii  "..1222222222222222222222222221.."
        .ascii  ".12222222222222222222222222221.."
        .ascii  ".122222222222222222222222222221."
        .ascii  "1222222222222222222222222222221."
        .ascii  "1222233222222222222222223322221."
        .ascii  ".12233333322222222222333333331.."
        .ascii  "..113333333333333333333333311..."
        .ascii  "....111111111111111111111111...."
        .ascii  "................................"

wave:                               @ 12 * sin(2 * pi * n / 32)
        .byte   0, 2, 5, 7, 8, 10, 11, 12, 12, 12, 11, 10, 8, 7, 5, 2
        .byte   0, -2, -5, -7, -8, -10, -11, -12, -12, -12, -11, -10, -8, -7, -5, -2
