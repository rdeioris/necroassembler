; Chains: the sprites after the first take its line, height and vertical shrinking, each starting where the
; one before it ends, whatever their own say. Below, a strip of 33 tiles, which covers every line and repeats.

                include "test.inc"
                include "draw.inc"

test            bsr.w   palettes
                lea     table(pc),a0
                bsr.w   sprites
                bsr.w   shown
                bra.w   pass

table           sprite  1,20,16,3,$0FFF,1,$0100
                sprite  2,300,100,CHAINED,$0FFF,4,$0200         ; its own place is ignored
                sprite  3,0,0,CHAINED,$07FF,7,$0100             ; 8 pixels wide
                sprite  4,0,0,CHAINED,$0F40,10,$0200            ; its own vertical shrinking too
                sprite  6,120,16,4,$0F7F,1,$0100                ; a shrunk one shrinks its chain
                sprite  7,0,0,CHAINED,$0FFF,5,$0200
                sprite  8,0,0,CHAINED,$03FF,9,$0100
                sprite  10,200,40,33,$0FFF,1,$0100
                sprite  11,0,0,CHAINED,$0FFF,1,$0300
                sprite  12,496,150,1,$0FFF,17,$0200             ; from past the left edge into the picture
                sprite  13,0,0,CHAINED,$0FFF,18,$0200
                dc.w    0
