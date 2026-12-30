; The fix layer: a map by columns, over the sprites and over the backdrop; its 16 palettes; the first and last
; columns.

                include "test.inc"
                include "draw.inc"

test            bsr.w   palettes
                lea     table(pc),a0
                bsr.w   sprites
                lea     PALETTES,a0             ; colour 1 of the 16: grey, brighter and brighter
                moveq   #16-1,d0
                moveq   #0,d1
.colour         move.w  d1,2(a0)
                lea     $20(a0),a0
                add.w   #$0111,d1
                dbra    d0,.colour

                move.w  #$20,REG_VRAMMOD        ; row 2, the picture's first: every column
                move.w  #FIXMAP+2,REG_VRAMADDR
                lea     REG_VRAMRW,a1
                move.w  #$F000+"0",d1
                moveq   #40-1,d0
.row            move.w  d1,(a1)
                addq.w  #1,d1
                dbra    d0,.row
                move.w  #FIXMAP+29,REG_VRAMADDR ; row 29, the last
                move.w  #$F000+"A",d1
                moveq   #40-1,d0
.last           move.w  d1,(a1)
                nop
                nop
                dbra    d0,.last
                move.w  #FIXMAP+4*32+8,REG_VRAMADDR
                move.w  #$0041,d1               ; the palettes, on the sprites
                moveq   #16-1,d0
.pal            move.w  d1,(a1)
                add.w   #$1001,d1
                dbra    d0,.pal
                bsr.w   shown
                bra.w   pass

table           sprite  1,32,40,2,$0FFF,1,$0100
                sprite  2,0,0,CHAINED,$0FFF,3,$0200
                sprite  3,0,0,CHAINED,$0FFF,5,$0100
                dc.w    0

                .srom
                incbin  "../../../crates/necroassembler/src/platform/neogeo_font.bin"
                .prom
