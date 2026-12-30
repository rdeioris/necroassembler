; Scroll: two landscapes slide past at different speeds, each a chain of 32 sprites.
; The Neo Geo has no background planes: a background is sprites side by side. X has 9 bits, so 32 columns of
; 16 pixels go all the way round, and a chain of them scrolls for ever by moving its first sprite: one word a
; layer and frame. The columns' tiles are written once.
;
;   necro -t neogeo -o scroll.neo examples/neogeo/scroll.s

FAR             equ     1                       ; sprites 1-32: the hills
NEAR            equ     33                      ; sprites 33-64: the ground, drawn over them
COLUMNS         equ     32
ROWS            equ     14                      ; 224 lines
CHAINED         equ     $40
CLOUD_ROW       equ     2

frames          equ     RAMSTART

                dc.l    $10F300, $C00402        ; the stack, and the system ROM's start
                dcb.l   23, fault
                dc.l    vblank
                dcb.l   38, fault
                .cartridge start
                .cartridge_name "SCROLL"

start:          lea     palette(pc),a0
                lea     PALETTES+1*32,a1
                moveq   #16-1,d0
.colour:        move.w  (a0)+,(a1)
                move.w  (a1),d1                 ; the hills' palette 2: the same colours, half as bright
                lsr.w   #1,d1
                and.w   #$0777,d1
                add.w   #$0346,d1
                move.w  d1,32(a1)
                addq.w  #2,a1
                dbra    d0,.colour
                move.w  #$8000,PALETTES+2*32
                move.w  #$06BF,BACKDROP         ; the sky

                lea     hills(pc),a0
                move.w  #FAR,d6
                move.w  #2<<8,d7
                bsr.s   layer
                lea     ground(pc),a0
                move.w  #NEAR,d6
                move.w  #1<<8,d7
                bsr.s   layer
                move.w  #$2000,sr
.forever:       stop    #$2000
                bra.s   .forever

; Makes a layer: the table at a0, sprites from d6 on, palette d7. A column in the table is four bytes: its
; height in tiles, the tile on its top, the one that fills it, and what is over it (0 nothing): a tree, two
; tiles high, or half a cloud, in the sky's third row.
layer:          lea     REG_VRAMRW,a1
                moveq   #COLUMNS-1,d5
                move.w  d6,d3
.column:        move.w  #1,REG_VRAMMOD
                move.w  d3,d0
                lsl.w   #6,d0
                move.w  d0,REG_VRAMADDR         ; the sprite's tiles in SCB1
                moveq   #0,d4
                move.b  (a0)+,d4
                moveq   #ROWS,d2
                sub.w   d4,d2                   ; d2: the row of the top
                moveq   #0,d4                   ; d4: this row
.row:           moveq   #0,d0
                cmp.w   d2,d4
                bcs.s   .above
                beq.s   .top
                move.b  1(a0),d0                ; under the top: the filling
                bra.s   .put
.top:           move.b  (a0),d0
                bra.s   .put
.above:         move.b  2(a0),d1
                cmp.b   #TREE,d1
                beq.s   .tree
                cmp.w   #CLOUD_ROW,d4
                bne.s   .put
                move.b  d1,d0
                bra.s   .put
.tree:          move.w  d2,d1
                sub.w   d4,d1                   ; d1: rows over the top
                cmp.w   #2,d1
                bhi.s   .put
                bcs.s   .trunk
                moveq   #TREE,d0
                bra.s   .put
.trunk:         moveq   #TRUNK,d0
.put:           move.w  d0,(a1)
                addq.w  #1,d4
                nop
                move.w  d7,(a1)
                cmp.w   #ROWS,d4
                bne.s   .row
                addq.w  #3,a0

                move.w  #$200,REG_VRAMMOD       ; SCB2, SCB3 and SCB4 are $200 words apart
                move.w  d3,d0
                add.w   #SCB2,d0
                move.w  d0,REG_VRAMADDR
                move.w  #$0FFF,(a1)
                move.w  #496<<7|ROWS,d0         ; the first column: line 0
                cmp.w   d3,d6
                beq.s   .first
                moveq   #CHAINED,d0
.first:         move.w  d0,(a1)
                addq.w  #1,d3
                move.b  d0,REG_DIPSW
                dbra    d5,.column
                rts

; One word a layer: the ground goes a pixel a frame, the hills one every four.
vblank:         move.w  #4,REG_IRQACK
                move.b  d0,REG_DIPSW
                addq.w  #1,frames
                move.w  #NEAR-FAR,REG_VRAMMOD
                move.w  #SCB4+FAR,REG_VRAMADDR
                move.w  frames,d0
                neg.w   d0
                move.w  d0,d1
                asr.w   #2,d1
                lsl.w   #7,d1
                move.w  d1,REG_VRAMRW
                lsl.w   #7,d0
                move.w  d0,REG_VRAMRW
                rte

fault:          bra.s   fault                   ; the watchdog resets the machine

; scenery.bmp's colours: grass, earth, stone, white, the hills, bricks, a cloud's shade, a tree.
palette:        dc.w    $8000, $07D3, $0292, $0852, $0531, $0A99, $7FFF, $09AC
                dc.w    $067A, $0558, $0C64, $0EDB, $0DDF, $0151, $0742, $0420

GRASS           equ     1
EARTH           equ     2
STONES          equ     3
UP              equ     4
DOWN            equ     5
INSIDE          equ     6
BRICKS          equ     7
CLOUD_L         equ     8
CLOUD_R         equ     9
TREE            equ     10
TRUNK           equ     11
SNOW_UP         equ     12
SNOW_DOWN       equ     13

hills:          dc.b    4,UP,INSIDE,0, 5,UP,INSIDE,0, 6,UP,INSIDE,0, 7,SNOW_UP,INSIDE,0
                dc.b    7,SNOW_DOWN,INSIDE,0, 6,DOWN,INSIDE,0, 5,DOWN,INSIDE,CLOUD_L, 5,UP,INSIDE,CLOUD_R
                dc.b    6,UP,INSIDE,0, 6,DOWN,INSIDE,0, 5,DOWN,INSIDE,0, 4,DOWN,INSIDE,0
                dc.b    3,INSIDE,INSIDE,0, 4,UP,INSIDE,0, 5,UP,INSIDE,CLOUD_L, 6,UP,INSIDE,CLOUD_R
                dc.b    7,UP,INSIDE,0, 8,SNOW_UP,INSIDE,0, 8,SNOW_DOWN,INSIDE,0, 7,DOWN,INSIDE,0
                dc.b    6,DOWN,INSIDE,0, 5,DOWN,INSIDE,0, 4,DOWN,INSIDE,0, 4,UP,INSIDE,0
                dc.b    5,UP,INSIDE,CLOUD_L, 5,DOWN,INSIDE,CLOUD_R, 5,UP,INSIDE,0, 6,UP,INSIDE,0
                dc.b    6,DOWN,INSIDE,0, 5,DOWN,INSIDE,0, 4,DOWN,INSIDE,0, 3,INSIDE,INSIDE,0
ground:         dc.b    2,GRASS,EARTH,0, 2,GRASS,STONES,0, 2,GRASS,EARTH,TREE, 2,GRASS,EARTH,0
                dc.b    2,GRASS,EARTH,0, 3,GRASS,STONES,0, 3,GRASS,EARTH,0, 3,GRASS,EARTH,TREE
                dc.b    3,GRASS,EARTH,0, 2,GRASS,STONES,0, 2,GRASS,EARTH,0, 5,BRICKS,BRICKS,0
                dc.b    4,BRICKS,BRICKS,0, 4,BRICKS,BRICKS,0, 5,BRICKS,BRICKS,0, 2,GRASS,EARTH,0
                dc.b    2,GRASS,STONES,0, 2,GRASS,EARTH,TREE, 2,GRASS,EARTH,TREE, 2,GRASS,EARTH,0
                dc.b    2,GRASS,EARTH,0, 1,GRASS,EARTH,0, 1,GRASS,EARTH,0, 1,GRASS,EARTH,TREE
                dc.b    1,GRASS,EARTH,0, 2,GRASS,EARTH,0, 3,GRASS,STONES,0, 3,GRASS,EARTH,0
                dc.b    3,GRASS,EARTH,TREE, 3,GRASS,STONES,0, 3,GRASS,EARTH,0, 2,GRASS,EARTH,0

                .crom
scenery:        .tiles  "scenery.bmp"           ; its first tile is empty
