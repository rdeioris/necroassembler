; Sprite 0 hit's timing (tools/vm/compare.py --target nes). Every nametable is filled with a solid
; tile and sprite 0 (solid too) is at Y = 99 (drawn from line 100) and X = 40, 41 or 42, with
; both left columns shown; so the hit comes on line 100's pixel X. The NESdev wiki's "PPU
; rendering" draws pixel x on dot x + 1 and says the hit at x = 0 is "treated as starting at
; cycle 2"; necro-vm sets the flag on dot x + 2 (timing::SPRITE0_HIT_LAG).
;
; Each measurement: after sync (T), sprite 0 rewritten through $2003/$2004, rendering turned on
; at T + 2632 (line 2: after the pre-render line, so the odd-frame dot doesn't come into it), then
; from T + 13709 + o the 9-cycle poll of $2002 bit 6 (common.inc) for o = 0-8. Line 100 dot 42
; is about T + 13768, a dot being a third of a cycle. Rendering goes off in the next vertical blank.
;
;   $0300+o      rounds until the flag read set, X = 40, o = 0-8
;   $0309+o      X = 41       $0312+o  X = 42
;
;   necro -t nes -o sprite0.nes tests/vm/nes/sprite0.s

.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 1

.org $C000
    .include "common.inc"

main:
    LDA #1
    JSR fill_nametables         ; solid tile 1 everywhere, attributes included
    LDA #0
    STA PPUCTRL
    STA PPUSCROLL
    STA PPUSCROLL
    LDA #$FF                    ; every sprite off the screen (Y = $FF)...
    LDX #0
.oam:
    STA $0200,X
    INX
    BNE .oam
    LDA #2
    STA OAMDMA                  ; ...through OAM DMA
    LDA #0
    STA sweep
.next:
    JSR sync                    ; T + 9
    BIT PPUSTATUS               ; read at T + 12: clears the flag that has just risen
    LDA #0
    STA OAMADDR
    LDA #99
    STA OAMDATA                 ; Y
    LDA #1
    STA OAMDATA                 ; tile 1
    LDA #0
    STA OAMDATA                 ; attributes: palette 0, in front, not flipped
    LDX sweep
    LDA XPOS,X
    STA OAMDATA                 ; X; T + 47
    LDY #2
    JSR wait_y                  ; 2577
    LDA #$1E
    STA PPUMASK                 ; background and sprites on, left columns too: T + 2632
    LDX sweep
    LDA OFFSET,X
    JSR dfrac                   ; 31 + o
    LDY #8
    JSR wait_y                  ; 10275
    LDX #147
    JSR wait_x                  ; 746
    JSR poll_hit                ; first read at T + 13709 + o
    TXA
    LDX sweep
    STA RESULTS,X
    BIT PPUSTATUS
.vbl:
    BIT PPUSTATUS
    BPL .vbl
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
XPOS:
    .db 40, 40, 40, 40, 40, 40, 40, 40, 40
    .db 41, 41, 41, 41, 41, 41, 41, 41, 41
    .db 42, 42, 42, 42, 42, 42, 42, 42, 42
OFFSET:
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8

.goto $FFFA
    .dw nmi, reset, irq

; CHR ROM: tile 1 solid (colour 1 everywhere).
.org $0000 $1FFF
.goto $0010
    .db $FF, $FF, $FF, $FF, $FF, $FF, $FF, $FF
    .db $00, $00, $00, $00, $00, $00, $00, $00
