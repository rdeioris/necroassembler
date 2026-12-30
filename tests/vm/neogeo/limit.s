; 100 sprites of one tile on the same lines, 3 pixels apart: the last four are dropped. Below, 96.

                include "test.inc"
                include "draw.inc"

test            bsr.w   palettes
                lea     table(pc),a0
                bsr.w   sprites
                bsr.w   shown
                bra.w   pass

n               set     0
table
                rept    100
                sprite  n+1,n*3,32,1,$0FFF,(n&31)+1,$0100
n               set     n+1
                endr
n               set     0
                rept    96
                sprite  n+201,n*3,80,1,$0FFF,(n&31)+1,$0200
n               set     n+1
                endr
                dc.w    0
