; Where the TIA puts its objects: RESP0, RESM0 and RESBL written in different cycles of a line (in
; HBLANK and after), the wide players' extra pixel, RESMP0 at the player's centre, and HMOVE written
; at different cycles (the comb's, a late HMOVE's and the visible ones' moves).
;
; Each measurement resets one object, then measures where it is with common.inc's ruler. Only the
; object measured is drawn: one pixel wide.
;
; Results (RESULTS + n):
;  0-17  P0 reset in cycles 2, 10, 18, 20, 21, 22, 23, 24, 25, 26, 30, 40, 50, 60, 70, 73, 74, 75
; 18-25  M0 reset in cycles 2, 20, 21, 22, 23, 24, 25, 40
; 26-33  BL reset in cycles 2, 20, 21, 22, 23, 24, 25, 40
; 34-37  P0 double (NUSIZ0 5) and quad (7) reset in cycle 40, then 20
; 38-40  M0 locked to P0 (RESMP0) reset in cycle 30, P0 normal, double, quad
; 41-53  P0 reset in cycle 30 and moved by HMP0 = $70 (7 left) with HMOVE in cycle 2, 10, 20, 22,
;        24, 30, 40, 50, 60, 70, 73, 74, 75
; 54-55  the same with HMP0 = $80 (8 right), HMOVE in cycle 2, 73
; 56-58  the same with HMP0 = 0, HMOVE in cycle 2, 40, 73
; 59-64  the same with HMP0 = $70, HMOVE in cycle 16, 17, 18, 19, 21, 23 (where the comb stops)
;
;   python3 tools/vm/compare.py --target atari2600 --necro target/release/necro \
;       --vm target/release/necro-vm tests/vm/atari2600/positions.s

.org $F000
.include "common.inc"

.macro m0_at k, n
    at_cycle k, RESM0
    LDY #n
    JSR ruler_m0
.endmacro

.macro bl_at k, n
    at_cycle k, RESBL
    LDY #n
    JSR ruler_bl
.endmacro

.macro wide_at nusiz, k, n
    LDA #nusiz
    STA NUSIZ0
    p0_at k, n
    LDA #0
    STA NUSIZ0
.endmacro

; M0 locked to P0 for two lines, then measured.
.macro locked nusiz, n
    LDA #nusiz
    STA NUSIZ0
    at_cycle 30, RESP0
    LDA #2
    STA RESMP0
    STA WSYNC
    STA WSYNC
    LDA #0
    STA RESMP0
    LDY #n
    JSR ruler_m0
    LDA #0
    STA NUSIZ0
.endmacro

; P0 reset in cycle 30, then an HMOVE in cycle h with HMP0 = hm; two lines for its compares to end.
.macro hmove_at hm, h, n
    LDA #hm
    STA HMP0
    at_cycle 30, RESP0
    at_cycle h, HMOVE
    STA WSYNC
    STA WSYNC
    STA HMCLR
    LDY #n
    JSR ruler_p0
.endmacro

main:
    p0_at 2, 0
    p0_at 10, 1
    p0_at 18, 2
    p0_at 20, 3
    p0_at 21, 4
    p0_at 22, 5
    p0_at 23, 6
    p0_at 24, 7
    p0_at 25, 8
    p0_at 26, 9
    p0_at 30, 10
    p0_at 40, 11
    p0_at 50, 12
    p0_at 60, 13
    p0_at 70, 14
    p0_at 73, 15
    p0_at 74, 16
    p0_at 75, 17

    m0_at 2, 18
    m0_at 20, 19
    m0_at 21, 20
    m0_at 22, 21
    m0_at 23, 22
    m0_at 24, 23
    m0_at 25, 24
    m0_at 40, 25

    bl_at 2, 26
    bl_at 20, 27
    bl_at 21, 28
    bl_at 22, 29
    bl_at 23, 30
    bl_at 24, 31
    bl_at 25, 32
    bl_at 40, 33

    wide_at 5, 40, 34
    wide_at 7, 40, 35
    wide_at 5, 20, 36
    wide_at 7, 20, 37

    locked 0, 38
    locked 5, 39
    locked 7, 40

    hmove_at $70, 2, 41
    hmove_at $70, 10, 42
    hmove_at $70, 20, 43
    hmove_at $70, 22, 44
    hmove_at $70, 24, 45
    hmove_at $70, 30, 46
    hmove_at $70, 40, 47
    hmove_at $70, 50, 48
    hmove_at $70, 60, 49
    hmove_at $70, 70, 50
    hmove_at $70, 73, 51
    hmove_at $70, 74, 52
    hmove_at $70, 75, 53
    hmove_at $80, 2, 54
    hmove_at $80, 73, 55
    hmove_at 0, 2, 56
    hmove_at 0, 40, 57
    hmove_at 0, 73, 58
    hmove_at $70, 16, 59
    hmove_at $70, 17, 60
    hmove_at $70, 18, 61
    hmove_at $70, 19, 62
    hmove_at $70, 21, 63
    hmove_at $70, 23, 64

    JMP finish

.goto $FFFC
    .dw reset, reset
