; REG_LSPCMODE's raster counter: every value from $0F8 to $1FF once a frame, in order. RESULTS has how often
; each line was seen changing in one frame, and the line on which the blank's interrupt came.

OWN_VBLANK      equ     1
                include "test.inc"

test            move.w  #7,REG_IRQACK
                move.w  #$1FF,d0
                bsr.w   wait_raster
                move.w  #$0F8,d0
                bsr.w   wait_raster
                move.w  #264-1,d6
                move.w  #$0F8,d2                ; the line expected next
.line           move.b  d0,REG_DIPSW
.same           move.w  REG_LSPCMODE,d1
                lsr.w   #7,d1
                cmp.w   d1,d2
                bne.s   .same
                addq.w  #1,RESULTS
                addq.w  #1,d2
                dbra    d6,.line
                expect_w #$200,d2
                move.w  #4,REG_IRQACK           ; the one behind us
                move.w  #$2000,sr
.blank          tst.w   RESULTS+2
                beq.s   .blank
                expect_w #$1F0,RESULTS+2
                bra.w   pass

vblank          move.w  REG_LSPCMODE,d0
                lsr.w   #7,d0
                move.w  d0,RESULTS+2
                move.w  #4,REG_IRQACK
                rte
