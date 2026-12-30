; The collision latches: each scenario draws one line with some objects on it, then stores the
; eight collision registers' bits 7-6 (CXM0P ... CXPPMM), and CXCLR clears them for the next.
;
; Results (RESULTS + 8 * k + register):
;  k = 0  P0 and P1 ($FF, 8 pixels) overlapping at about pixel 57: CXPPMM bit 7 only
;  k = 1  every object on the same pixels, the playfield too: every latch
;  k = 2  P0 (one pixel) reset in HBLANK (pixel 3) over the playfield (PF0 = $F0: pixels 0-15),
;         with an HMOVE right after WSYNC on its line: the comb blanks pixels 0-7, but P0-PF still
;         latches (as in MAME 0.276)
;  k = 3  the same without the HMOVE: P0-PF
;  k = 4  as k = 1, with VBLANK on: no latches (as in MAME 0.276)
;
;   python3 tools/vm/compare.py --target atari2600 --necro target/release/necro \
;       --vm target/release/necro-vm tests/vm/atari2600/collisions.s

.org $F000
.include "common.inc"

; The registers' bits 7-6 to RESULTS + 8k ... + 8k + 7, then CXCLR.
.macro store k
    LDX #0
.next\@:
    LDA CXM0P,X
    AND #$C0
    STA RESULTS + 8 * k,X
    INX
    CPX #8
    BNE .next\@
    STA CXCLR
.endmacro

; Everything off.
.macro all_off
    LDA #0
    STA GRP0
    STA GRP1
    STA ENAM0
    STA ENAM1
    STA ENABL
    STA PF0
    STA PF1
    STA PF2
    STA VBLANK
.endmacro

main:
    LDA #0
    STA PF2                     ; no ruler here
    ; P0 at 57 and P1 at 60, 8 pixels each
    at_cycle 40, RESP0
    at_cycle 41, RESP1
    LDA #$FF
    STA GRP0
    STA GRP1
    STA WSYNC
    STA CXCLR
    STA WSYNC
    STA WSYNC
    store 0

    ; the missiles and the ball 8 pixels wide on the same pixels: reset in cycle 41 too, and
    ; the playfield under them all (PF1 = $FF: pixels 16-47 and 96-127; PF2 = $FF: 48-79)
    LDA #$30
    STA NUSIZ0
    STA NUSIZ1
    STA CTRLPF
    at_cycle 41, RESM0
    at_cycle 41, RESM1
    at_cycle 41, RESBL
    LDA #2
    STA ENAM0
    STA ENAM1
    STA ENABL
    LDA #$FF
    STA PF2
    STA WSYNC
    STA CXCLR
    STA WSYNC
    STA WSYNC
    store 1

    ; k = 4 first, while everything is set up: VBLANK on
    LDA #2
    STA VBLANK
    STA WSYNC
    STA CXCLR
    STA WSYNC
    STA WSYNC
    store 4
    all_off
    LDA #0
    STA NUSIZ0
    STA NUSIZ1
    STA CTRLPF

    ; P0 one pixel at pixel 3, over PF0, drawn on one line only (on before its pixel, off before
    ; its pixel on the next line), with and without an HMOVE
    at_cycle 10, RESP0
    LDA #$F0
    STA PF0
    LDA #$80
    STA WSYNC
    STA HMOVE                   ; HMP0 is 0: the comb, no move
    STA GRP0
    STA CXCLR
    LDA #0
    STA WSYNC
    STA GRP0
    store 2
    LDA #$80
    STA WSYNC
    STA GRP0
    STA CXCLR
    LDA #0
    STA WSYNC
    STA GRP0
    store 3

    JMP finish

.goto $FFFC
    .dw reset, reset
