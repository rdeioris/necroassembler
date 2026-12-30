; The timer's interrupt and its three reloads, timed by the raster counter: a line is 384 pixels.
;
;   RESULTS     the lines between two interrupts, reloaded at zero with ten lines
;   RESULTS+2   the line of one loaded at the blank with 100 lines
;   RESULTS+4   the line of one loaded by a write at line $120, 20 lines on

OWN_TIMER       equ     1
                include "test.inc"

hits            equ     $100100
last            equ     $100102

test            move.w  #7,REG_IRQACK
                move.w  #$90,REG_LSPCMODE       ; at zero
                clr.w   REG_TIMERHIGH
                move.w  #384*10-1,REG_TIMERLOW
                move.w  #$B0,REG_LSPCMODE       ; and on a write
                move.w  #$130,d0
                bsr.w   wait_raster
                move.w  #384*10-1,REG_TIMERLOW
                move.w  #$2000,sr
.first          cmp.w   #1,hits
                bne.s   .first
                move.w  last,d3
.second         cmp.w   #2,hits
                bne.s   .second
                move.w  last,d4
                sub.w   d3,d4
                move.w  d4,RESULTS
                expect_w #10,d4

                move.w  #$50,REG_LSPCMODE       ; at the blank only
                move.w  #384*100/65536,REG_TIMERHIGH
                move.w  #(384*100)&$FFFF,REG_TIMERLOW
                bsr.w   settle
.blank          tst.w   hits
                beq.s   .blank
                move.w  last,RESULTS+2          ; $1F0 + 100, past $1FF and on from $0F8
                expect_w #$1F0+100-264,last
                bsr.w   settle
.again          tst.w   hits
                beq.s   .again
                expect_w #$1F0+100-264,last

                move.w  #$30,REG_LSPCMODE       ; on a write only
                clr.w   REG_TIMERHIGH
                bsr.w   settle
                move.w  #$120,d0
                bsr.w   wait_raster
                move.w  #384*20,REG_TIMERLOW
.write          tst.w   hits
                beq.s   .write
                move.w  last,RESULTS+4
                expect_w #$120+20,last
                bsr.w   settle                  ; once
                move.w  #$180,d0
                bsr.w   wait_raster
                expect_w #0,hits

                move.w  #$20,REG_LSPCMODE       ; no interrupt when it is off
                move.w  #100,REG_TIMERLOW
                move.w  #$190,d0
                bsr.w   wait_raster
                expect_w #0,hits
                bra.w   pass

; Lets what is loaded run out over a frame and a half, then forgets it, at line $1E0
settle          move.b  d0,REG_DIPSW
                moveq   #1,d2
.frame          move.w  #$150,d0
                bsr.w   wait_raster
                move.w  #$1E0,d0
                bsr.w   wait_raster
                dbra    d2,.frame
                clr.w   hits
                rts

timer           move.w  REG_LSPCMODE,d0
                lsr.w   #7,d0
                move.w  d0,last
                addq.w  #1,hits
                move.w  #2,REG_IRQACK
                rte
