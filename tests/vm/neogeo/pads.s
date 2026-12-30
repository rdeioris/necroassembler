; The pads' ports as they are, then through SYSTEM_IO. The Rust test holds buttons down from the start:
; pad 1 Up, A and Start, pad 2 Right, D and Select. RESULTS has what the ports read, for each model's figures.

                include "test.inc"

test            move.b  REG_P1CNT,RESULTS
                move.b  REG_P2CNT,RESULTS+1
                move.b  REG_STATUS_B,RESULTS+2
                move.b  REG_STATUS_A,RESULTS+3
                move.b  REG_SYSTYPE,RESULTS+4
                move.b  REG_DIPSW,RESULTS+5
                expect_b #$EE,RESULTS
                expect_b #$77,RESULTS+1

                jsr     SYS_IO                  ; just pressed
                expect_b #$11,BIOS_P1CURRENT
                expect_b #$11,BIOS_P1CHANGE
                expect_b #$11,BIOS_P1REPEAT
                expect_b #$00,BIOS_P1PREVIOUS
                expect_b #$88,BIOS_P2CURRENT
                expect_b #$09,BIOS_STATCURNT_RAW
                jsr     SYS_IO                  ; held
                expect_b #$11,BIOS_P1CURRENT
                expect_b #$00,BIOS_P1CHANGE
                expect_b #$00,BIOS_P1REPEAT
                expect_b #$11,BIOS_P1PREVIOUS
                moveq   #15-1,d6
.held           jsr     SYS_IO                  ; it repeats 16 frames after the press
                dbra    d6,.held
                expect_b #$11,BIOS_P1REPEAT
                jsr     SYS_IO
                expect_b #$00,BIOS_P1REPEAT
                bra.w   pass
