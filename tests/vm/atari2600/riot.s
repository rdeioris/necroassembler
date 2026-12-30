; The RIOT's timer. Each measurement writes the timer right after WSYNC and reads it once, d cycles
; later (so no read disturbs the next): where the decrements fall after the write, the interval,
; the underflow to $FF and its flag, and the rate after it. Then reads one after another after an
; underflow, to see what a read of INTIM does to the 1-cycle rate.
;
; W is the write's cycle (STA abs: its 4th); a read (LDA abs, its 4th cycle) d cycles of delay later
; is in cycle W + 4 + d. d runs 0, 2, 3, ... 16 (a single cycle can't be delayed): 16 reads.
;
; Results (RESULTS + n):
;  0-15  INTIM after TIM8T = 2, d = 0, 2, 3, ... 16
; 16-31  TIMINT after TIM8T = 2, the same
; 32-47  INTIM after TIM1T = 3, the same
; 48-51  INTIM after TIM1T = 1 and 6 cycles, then three more reads 7 cycles apart
; 52-55  TIMINT, then INTIM three times 7 cycles apart, after TIM1T = 1 and 6 cycles
; 56-61  INTIM after TIM64T = 1, d = 56, 58, 60, 62, 64, 66
;
;   python3 tools/vm/compare.py --target atari2600 --necro target/release/necro \
;       --vm target/release/necro-vm tests/vm/atari2600/riot.s

.org $F000
.include "common.inc"

.macro once t, v, d, reg, n
    LDA #v
    STA WSYNC
    STA t
    delay d
    LDA reg
    STA RESULTS + n
.endmacro

.macro sweep t, v, reg, n
    once t, v, 0, reg, n
.repeat 15, i
    once t, v, i + 2, reg, n + i + 1
.endrepeat
.endmacro

main:
    sweep TIM8T, 2, INTIM, 0
    sweep TIM8T, 2, TIMINT, 16
    sweep TIM1T, 3, INTIM, 32

    LDA #1
    STA WSYNC
    STA TIM1T
    delay 6
    LDA INTIM
    STA RESULTS + 48
    LDA INTIM
    STA RESULTS + 49
    LDA INTIM
    STA RESULTS + 50
    LDA INTIM
    STA RESULTS + 51

    LDA #1
    STA WSYNC
    STA TIM1T
    delay 6
    LDA TIMINT
    STA RESULTS + 52
    LDA INTIM
    STA RESULTS + 53
    LDA INTIM
    STA RESULTS + 54
    LDA INTIM
    STA RESULTS + 55

    once TIM64T, 1, 56, INTIM, 56
    once TIM64T, 1, 58, INTIM, 57
    once TIM64T, 1, 60, INTIM, 58
    once TIM64T, 1, 62, INTIM, 59
    once TIM64T, 1, 64, INTIM, 60
    once TIM64T, 1, 66, INTIM, 61

    JMP finish

.goto $FFFC
    .dw reset, reset
