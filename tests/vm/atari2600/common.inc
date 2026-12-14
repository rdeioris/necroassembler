; Shared by the tests/vm/atari2600 programs, which tools/vm/compare.py --target atari2600 runs in
; necro-vm and in MAME and whose 128 bytes of RAM it compares. Included right after `.org $F000`;
; the including program defines `main`, jumped to once the TIA's registers and the RAM are clear.
;
; Each program measures something timing-sensitive, stores the results from RESULTS on and ends at
; `finish`, which writes $A5 to DONE and spins: the RAM is the same however long it is run after.
; The stack (from $FF) holds only the rulers' returns, so the RAM below $FE is all results. The
; programs never turn VSYNC on: the TIA counts its lines and draws its objects without frames.
;
; Cycle k of a line: the k-th CPU cycle after the one WSYNC releases RDY on, counted from 0 (the
; instruction after STA WSYNC starts on cycle 0); a write in cycle k takes effect on colour clock
; 3k + 3 here (see crates/necro-vm/src/atari2600/timing.rs).

DONE    = $80                   ; $A5 once the results are all stored
RESULTS = $81

; `d` cycles (0 or 2 and up) without touching A, X, Y or the TIA: NOPs, and a BIT of the zero page
; for an odd count.
.macro delay d
.if (d) & 1
    BIT DONE
.repeat (((d) | 1) - 1) / 2 - ((d) & 1)    ; (d - 3) / 2, never negative: both branches are assembled
    NOP
.endrepeat
.else
.repeat (d) / 2
    NOP
.endrepeat
.endif
.endmacro

; Writes A to register `r` in cycle `k` (2 and up) of the next line.
.macro at_cycle k, r
    STA WSYNC
    delay k - 2
    STA r
.endmacro

; A ruler: moves an object enabled at the start of a line (`v` to `en`) a pixel to the right a line
; (HMOVE right after WSYNC, with its HMxx register `hm` at $F0) until its collision with the
; playfield (bit 7 of `cx`) latches; the lines that took go to RESULTS + Y. Then the object is off,
; the HMxx registers 0. With the playfield's ruler PF2 = $80 (pixels 76-79 and 156-159), an object
; starting at pixel x < 76 takes 75 - x lines, one at 80 <= x < 156 takes 155 - x, one at 156-159
; wraps and takes 235 - x (the first line has already moved it a pixel).
.macro ruler en, v, hm, cx
    LDA #$F0
    STA hm
    LDX #0
    STA WSYNC
    STA HMOVE
    LDA #v
    STA en
    STA CXCLR
.line\@:
    STA WSYNC
    STA HMOVE
    BIT cx
    BMI .found\@
    INX
    BNE .line\@
.found\@:
    STX RESULTS,Y
    LDA #0
    STA en
    STA HMCLR
    RTS
.endmacro

; Player 0, one pixel wide, reset in cycle k and measured by the ruler into RESULTS + n.
.macro p0_at k, n
    at_cycle k, RESP0
    LDY #n
    JSR ruler_p0
.endmacro

; The TIA's registers but VSYNC, VBLANK, WSYNC and RSYNC (whose strobe would move the line), and the
; RAM, cleared; the ruler set; S = $FF.
reset:
    SEI
    CLD
    LDA #0
    LDX #$3F
.tia:
    STA $00,X
    DEX
    CPX #$03
    BNE .tia
    LDX #$7F
.ram:
    STA $80,X
    DEX
    BPL .ram
    LDX #$FF
    TXS
    LDA #$80
    STA PF2
    JMP main

ruler_p0:
    ruler GRP0, $80, HMP0, CXP0FB
ruler_m0:
    ruler ENAM0, 2, HMM0, CXM0FB
ruler_bl:
    ruler ENABL, 2, HMBL, CXBLPF

finish:
    LDA #$A5
    STA DONE
.spin:
    JMP .spin
