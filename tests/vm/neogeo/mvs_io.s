; What only the MVS has: the backup RAM with its lock, and the clock chip, through the calls and by its pins.

                .include "test.inc"

test            tst.b   BIOS_MVS_FLAG
                beq.w   pass
                move.b  d0,REG_SRAMUNLOCK
                move.w  #$1234,$D08000
                expect_w #$1234,$D08000
                move.b  #$56,$D08001
                expect_w #$1256,$D08000
                move.b  d0,REG_SRAMLOCK
                move.w  #$FFFF,$D08000
                expect_w #$1256,$D08000

; the last second of a 28 February, a Thursday, and the one after it. (MAME ends every February there, against
; the chip's data sheet: a leap year's is in the chip's own tests)
                lea     thursday(pc),a0
                bsr.w   set_time
                jsr     BIOS_READ_CALENDAR
                expect_l #$91022804,BIOS_YEAR
                expect_w #$2359,BIOS_HOUR
                bsr.w   next_second
                expect_l #$91030105,BIOS_YEAR
                expect_w #0,BIOS_HOUR

; two digits of the month, and the century's end on a Saturday
                lea     saturday(pc),a0
                bsr.w   set_time
                jsr     BIOS_READ_CALENDAR
                expect_l #$99123106,BIOS_YEAR
                bsr.w   next_second
                expect_l #$00010100,BIOS_YEAR
                expect_w #0,BIOS_HOUR

; the pulse of 64 Hz: four of its cycles, in lines
                moveq   #4,d0
                bsr.w   command
                bsr.w   edge
                moveq   #0,d6
                moveq   #4-1,d5
.cycle          bsr.w   edge
                dbra    d5,.cycle
                move.w  d6,RESULTS
                bra.w   pass

thursday        dc.b    $91,$02,$28,$04,$23,$59,$59
saturday        dc.b    $99,$12,$31,$06,$23,$59,$59
                even

set_time        lea     BIOS_YEAR,a1
                moveq   #7-1,d0
.next           move.b  (a0)+,(a1)+
                dbra    d0,.next
                jmp     BIOS_SETUP_CALENDAR

; Reads the clock until its seconds are 0
next_second     move.b  d0,REG_DIPSW
                jsr     BIOS_READ_CALENDAR
                tst.b   BIOS_SECOND
                bne.s   next_second
                rts

; Command d0, by the pins
command         moveq   #4-1,d2
.bit            move.b  d0,d1
                and.b   #1,d1
                move.b  d1,REG_RTCCTRL
                or.b    #2,d1
                move.b  d1,REG_RTCCTRL
                lsr.b   #1,d0
                dbra    d2,.bit
                move.b  #4,REG_RTCCTRL
                move.b  #0,REG_RTCCTRL
                rts

; Waits for the pulse to rise, counting the lines in d6
edge            bsr.s   line
                btst    #6,REG_STATUS_A
                bne.s   edge
.low            bsr.s   line
                btst    #6,REG_STATUS_A
                beq.s   .low
                rts
line            move.b  d0,REG_DIPSW
                move.w  REG_LSPCMODE,d0
                lsr.w   #7,d0
.same           move.w  REG_LSPCMODE,d1
                lsr.w   #7,d1
                cmp.w   d0,d1
                beq.s   .same
                addq.w  #1,d6
                rts
