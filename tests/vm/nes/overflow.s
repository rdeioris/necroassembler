; Sprite overflow's timing (tools/vm/compare.py --target nes). Sprites 0-8 are at Y = 99, the rest
; off the screen, so the evaluation on line 99 (for line 100) finds a ninth sprite in range and sets
; $2002 bit 5. The NESdev wiki's "PPU sprite evaluation": from dot 65 each sprite's Y is read on an
; odd dot and written on the even one; one in range has its other three bytes copied too (8 dots a
; sprite), so with eight found the ninth's Y is read on dot 129 and the flag set about dot 130.
;
; Each measurement: after sync (T), rendering turned on at T + 2597 (line 1: after the pre-render
; line), then from T + 13621 + o the 9-cycle poll of $2002 bit 5 (common.inc), o = 0-8. Line 99
; dot 130 is about T + 13684. Rendering goes off in the next vertical blank.
;
;   $0300+o  rounds until the flag read set
;
;   necro -t nes -o overflow.nes tests/vm/nes/overflow.s

.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 1

.org $C000
    .include "common.inc"

main:
    LDA #1
    JSR fill_nametables         ; solid tile 1 everywhere
    LDA #0
    STA PPUCTRL
    STA PPUSCROLL
    STA PPUSCROLL
    LDX #0
.oam:
    LDA #$FF                    ; off the screen...
    CPX #9 * 4
    BCS .off
    LDA #99                     ; ...but sprites 0-8: Y = 99, tile 1, X = 16 * n
    STA $0200,X
    LDA #1
    STA $0201,X
    LDA #0
    STA $0202,X
    TXA
    ASL A
    ASL A
    STA $0203,X
    INX
    INX
    INX
    INX
    BNE .oam
.off:
    STA $0200,X
    INX
    BNE .oam
    LDA #2
    STA OAMDMA
    LDA #0
    STA sweep
.next:
    JSR sync                    ; T + 9
    BIT PPUSTATUS               ; read at T + 12: clears the flag that has just risen
    LDY #2
    JSR wait_y                  ; 2577
    LDA #$1E
    STA PPUMASK                 ; background and sprites on: T + 2597
    LDX sweep
    LDA OFFSET,X
    JSR dfrac                   ; 31 + o
    LDY #8
    JSR wait_y                  ; 10275
    LDX #136
    JSR wait_x                  ; 691
    JSR poll_overflow           ; first read at T + 13621 + o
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
    CMP #9
    BNE .next
    JMP finish

nmi:
irq:
    RTI

.align 256
OFFSET:
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8

.goto $FFFA
    .dw nmi, reset, irq

; CHR ROM: tile 1 solid (colour 1 everywhere).
.org $0000 $1FFF
.goto $0010
    .db $FF, $FF, $FF, $FF, $FF, $FF, $FF, $FF
    .db $00, $00, $00, $00, $00, $00, $00, $00
