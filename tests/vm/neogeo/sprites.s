; Sprites one by one: the place of tiles, both flips, the order of drawing, and the wrap past each edge.

                include "test.inc"
                include "draw.inc"

test            bsr.w   palettes
                lea     table(pc),a0
                bsr.w   sprites
                bsr.w   shown
                bra.w   pass

table           sprite  1,16,16,2,$0FFF,1,$0100         ; tiles 0 and 1
                sprite  2,48,16,2,$0FFF,1,$0101         ; flipped left to right
                sprite  3,80,16,2,$0FFF,1,$0102         ; top to bottom: each tile, not their order
                sprite  4,112,16,2,$0FFF,1,$0103
                sprite  5,160,16,2,$0FFF,3,$0100        ; the later sprite is above
                sprite  6,168,24,2,$0FFF,5,$0200
                sprite  8,504,64,2,$0FFF,7,$0300        ; past the left edge: its right half shows
                sprite  9,312,64,2,$0FFF,7,$0300        ; past the right one
                sprite  10,64,-8,2,$0FFF,9,$0100        ; past the top
                sprite  11,96,216,2,$0FFF,9,$0100       ; past the bottom
                sprite  12,200,64,0,$0FFF,11,$0100      ; no tiles: not there
                sprite  13,240,64,1,$0FFF,17,$0200
                dc.w    0
