; The interrupts: the reset's is pending at the start and has been acknowledged, the blank's comes once a
; frame and stays until REG_IRQACK, the timer's is above it.

OWN_VBLANK      equ     1
OWN_TIMER       equ     1
                include "test.inc"

blanks          equ     $100100
timers          equ     $100102
order           equ     $100104                 ; what ran, a nibble each
keep            equ     $100106                 ; the blank's handler leaves the interrupt pending

test            move.w  #7,REG_IRQACK
                move.w  #$2000,sr
                move.w  #$1F8,d0                ; past a blank: the next is a frame on
                bsr.w   wait_raster
                clr.w   blanks
                bsr.w   .next_frame
                expect_w #1,blanks
                bsr.w   .next_frame
                expect_w #2,blanks

                move.w  #$2700,sr               ; masked: pending until SR lets it in
                bsr.w   .next_frame
                expect_w #2,blanks
                move.w  #$2000,sr
                nop
                nop
                expect_w #3,blanks

                move.w  #$2700,sr               ; acknowledged before it is taken: gone
                bsr.w   .next_frame
                move.w  #4,REG_IRQACK
                move.w  #$2000,sr
                nop
                nop
                expect_w #3,blanks

                move.w  #1,keep                 ; not acknowledged: taken again at once
                bsr.w   .next_frame
                expect_w #5,blanks

                move.w  #$2700,sr               ; both pending: the timer's level 2 first
                clr.w   order
                move.w  #$90,REG_LSPCMODE       ; the timer's interrupt, reloaded at zero
                move.w  #0,REG_TIMERHIGH
                move.w  #1000,REG_TIMERLOW
                move.w  #$B0,REG_LSPCMODE       ; and now by this write
                move.w  #1000,REG_TIMERLOW
                bsr.w   .next_frame
                move.w  #$10,REG_LSPCMODE       ; no more reloads: this one is the last
                move.w  #$2000,sr
                nop
                nop
                expect_w #$0021,order
                bra.w   pass

.next_frame     move.w  #$100,d0
                bsr.w   wait_raster
                move.w  #$1F8,d0
                bra.w   wait_raster

vblank          addq.w  #1,blanks
                move.w  order,-(sp)
                lsl.w   (sp)
                lsl.w   (sp)
                lsl.w   (sp)
                lsl.w   (sp)
                or.w    #1,(sp)
                move.w  (sp)+,order
                tst.w   keep
                beq.s   .ack
                clr.w   keep
                rte
.ack            move.w  #4,REG_IRQACK
                rte

timer           move.w  #2,REG_IRQACK
                addq.w  #1,timers
                move.w  order,-(sp)
                lsl.w   (sp)
                lsl.w   (sp)
                lsl.w   (sp)
                lsl.w   (sp)
                or.w    #2,(sp)
                move.w  (sp)+,order
                rte
