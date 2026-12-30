; The auto-animation counter: it steps every speed + 1 frames, through 8 values.

                include "test.inc"

test            move.w  #$0000,REG_LSPCMODE     ; every frame
                bsr.w   frame
                bsr.w   frame
                move.w  d3,d4
                bsr.w   frame
                addq.w  #1,d4
                and.w   #7,d4
                expect_w d4,d3
                bsr.w   frame
                addq.w  #1,d4
                and.w   #7,d4
                expect_w d4,d3

                move.w  #$0300,REG_LSPCMODE     ; every fourth
.step           move.w  d3,d4
                bsr.w   frame
                cmp.w   d4,d3
                beq.s   .step
                moveq   #3-1,d6
.hold           move.w  d3,d4
                bsr.w   frame
                expect_w d4,d3
                dbra    d6,.hold
                bsr.w   frame
                addq.w  #1,d4
                and.w   #7,d4
                expect_w d4,d3
                bra.w   pass

; The next frame's counter, in d3
frame           move.w  #$150,d0
                bsr.w   wait_raster
                move.w  #$1F4,d0
                bsr.w   wait_raster
                move.w  REG_LSPCMODE,d3
                and.w   #7,d3
                rts
