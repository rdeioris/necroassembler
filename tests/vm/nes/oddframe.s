; The odd frame's short pre-render line (tools/vm/compare.py --target nes). The NESdev wiki's "PPU
; frame timing": with rendering on, every other frame (the odd ones) skips the pre-render line's
; last dot, so its vertical blank comes a dot (a third of a cycle) early.
;
; After sync (T, whose read started on the dot the flag rose), with rendering off, the background
; is turned on at T + 2602 (line 2: after the pre-render line) or left off; then the 9-cycle poll
; of $2002 bit 7 (common.inc) from T + 59497 + o (the flag two frames on: T's dot + 178684 dots, a
; read in cycle T + 59562 starting 2 dots after it; a dot earlier, T + 59561 starts on it) or from
; T + 89006 + o (three frames on: T + 89342 + 0, 1 or 2 dots), o = 0-8. Two pre-render lines are
; passed with rendering on before the third rise, one before the second: one of them is an odd
; frame's. Rendering goes off in the vertical blank the poll ends in.
;
;   $0300+o  the second rise, rendering off (the reference)
;   $0309+o  the second rise, rendering on     $0312+o  the third rise, rendering on
;
;   necro -t nes -o oddframe.nes tests/vm/nes/oddframe.s

.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 1

.org $C000
    .include "common.inc"

main:
    LDA #0
    STA sweep
.next:
    JSR sync                    ; T + 9
    BIT PPUSTATUS               ; read at T + 12
    LDY #2
    JSR wait_y                  ; 2577
    LDX sweep
    LDA MASK,X
    STA PPUMASK                 ; T + 2602
    LDX sweep
    LDA OFFSET,X
    JSR dfrac                   ; 31 + o
    LDX sweep
    LDY WAIT,X
    JSR wait_y                  ; 1283 * 44 + 11 = 56463 or 1283 * 67 + 11 = 85972
    LDX #72
    JSR wait_x                  ; 371
    JSR poll_vbl                ; first read at T + 59497 + o or T + 89006 + o
    TXA
    LDX sweep
    STA RESULTS,X
    LDA #0
    STA PPUMASK
    INC sweep
    LDA sweep
    CMP #27
    BNE .next
    JMP finish

nmi:
irq:
    RTI

.align 256
MASK:
    .db $00, $00, $00, $00, $00, $00, $00, $00, $00
    .db $08, $08, $08, $08, $08, $08, $08, $08, $08
    .db $08, $08, $08, $08, $08, $08, $08, $08, $08
WAIT:
    .db 44, 44, 44, 44, 44, 44, 44, 44, 44
    .db 44, 44, 44, 44, 44, 44, 44, 44, 44
    .db 67, 67, 67, 67, 67, 67, 67, 67, 67
OFFSET:
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8

.goto $FFFA
    .dw nmi, reset, irq

.org $0000 $1FFF
