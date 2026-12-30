; The YM2610's timers: how long they take, their flags and their interrupt. The counts stay in RESULTS.

                .include "test.inc"
                .include "sound.inc"

test            bsr.w   z80_ready
                ask     $10
                answer  0,RESULTS+1
                answer  1,RESULTS
                ask     $11
                answer  2,RESULTS+3
                answer  3,RESULTS+2
                ask     $12
                answer  4,RESULTS+4
                expect_b #0,RESULTS+4
                ask     $13
                answer  5,RESULTS+5
                expect_b #2,RESULTS+5
; A: 512 samples of 144 clocks are 1117 turns of 66; B: 256 samples, 558 turns. A few go to the flag's reset
                move.w  RESULTS,d3
                sub.w   #1117-10,d3
                cmp.w   #12,d3
                bhi.w   fail
                move.w  RESULTS+2,d3
                sub.w   #558-10,d3
                cmp.w   #12,d3
                bhi.w   fail
                bra.w   pass

                .mrom
                .z80    "ym_timers_sound.s"
