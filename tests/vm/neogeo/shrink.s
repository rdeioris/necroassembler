; Both shrinkings: the sixteen widths of a tile, heights of a four-tile strip, and strips of 33 tiles that
; repeat every (shrinking + 1) * 2 lines.

                include "test.inc"
                include "draw.inc"

test            bsr.w   palettes
                lea     table(pc),a0
                bsr.w   sprites
                bsr.w   shown
                bra.w   pass

n               set     0
table
                rept    16
                sprite  n+1,n*18+8,8,1,n<<8|$FF,1,$0100
n               set     n+1
                endr
                sprite  20,8,32,4,$0FFF,1,$0100
                sprite  21,28,32,4,$0FC0,1,$0200
                sprite  22,48,32,4,$0F80,1,$0100
                sprite  23,68,32,4,$0F40,1,$0200
                sprite  24,88,32,4,$0F1B,1,$0100
                sprite  25,108,32,4,$0F00,1,$0200
                sprite  26,140,32,32,$0F40,1,$0100      ; the lower half reads the table backwards from the end
                sprite  27,170,32,33,$0F3F,1,$0200
                sprite  28,200,32,33,$0F1B,1,$0100
                sprite  29,230,32,33,$0F0F,1,$0200
                sprite  30,260,32,4,$077F,1,$0300
                dc.w    0
