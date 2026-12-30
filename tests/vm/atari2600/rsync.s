; RSYNC: where the line restarts. Player 0 is reset in cycle 30 of a line and measured with
; common.inc's ruler, first as it is at power-on, then after each of three RSYNC strobes (written
; in cycle 20 of a line). If the line restarted a whole number of CPU cycles after the strobe, the
; player would land on the same pixel each time; a restart a clock or two inside a CPU cycle
; moves every later line's cycles against the beam, and the player with them.
;
; Results (RESULTS + n): 0 P0 at power-on's phase, 1-3 after one, two and three RSYNCs; 4 INTIM
; read right after the STA WSYNC that follows an RSYNC in cycle 20 and a TIM1T = $FF write: how
; long the restarted line kept the CPU waiting.
;
;   python3 tools/vm/compare.py --target atari2600 --necro target/release/necro \
;       --vm target/release/necro-vm tests/vm/atari2600/rsync.s

.org $F000
.include "common.inc"

.macro strobe_rsync
    at_cycle 20, RSYNC
    STA WSYNC
    STA WSYNC
.endmacro

main:
    p0_at 30, 0
    strobe_rsync
    p0_at 30, 1
    strobe_rsync
    p0_at 30, 2
    strobe_rsync
    p0_at 30, 3

    at_cycle 20, RSYNC
    LDA #$FF
    STA TIM1T
    STA WSYNC
    LDA INTIM
    STA RESULTS + 4

    JMP finish

.goto $FFFC
    .dw reset, reset
