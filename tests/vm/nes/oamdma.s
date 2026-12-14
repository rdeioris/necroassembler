; OAM DMA's length (tools/vm/compare.py --target nes). A $4014 write halts the CPU while 256
; bytes are copied: the NESdev wiki's "DMA" gives 513 cycles, 514 when the write's next cycle is a
; put cycle (an alignment cycle first), plus one halt cycle as the CPU stops on a read.
;
; The length is measured against the next vertical blank: after sync (T), a write at T + 60 + p
; (p = 0, 1) to $4014, or to RAM ($0400) for the reference, then from T + 29139 + p + o (without
; the DMA's cycles) the 9-cycle poll of $2002 bit 7 (common.inc), o = 0-8. The flag rises about
; T + 29781; the DMA's length is how much later the polls see it than without.
;
;   $0300+o  rounds until the flag read set, no DMA
;   $0309+o  DMA, p = 0       $0312+o  DMA, p = 1
;
;   necro -t nes -o oamdma.nes tests/vm/nes/oamdma.s

.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 1

.org $C000
    .include "common.inc"

ptr = $04                       ; where the timed write goes: $4014 or $0400

main:
    LDA #0
    STA sweep
.next:
    LDX sweep
    LDA TARGET_LO,X
    STA ptr
    LDA TARGET_HI,X
    STA ptr + 1
    JSR sync                    ; T + 9
    BIT PPUSTATUS               ; read at T + 12
    LDX sweep
    LDA PARITY,X
    JSR dfrac                   ; 31 + p
    LDA #2                      ; page $02
    LDY #0
    STA (ptr),Y                 ; written at T + 60 + p
    LDX sweep
    LDA OFFSET,X
    JSR dfrac                   ; 31 + o
    LDY #22
    JSR wait_y                  ; 28237
    LDX #155
    JSR wait_x                  ; 786
    JSR poll_vbl                ; first read at T + 29139 + p + o, and the DMA
    TXA
    LDX sweep
    STA RESULTS,X
    INC sweep
    LDA sweep
    CMP #27
    BNE .next
    JMP finish

nmi:
irq:
    RTI

.align 256
TARGET_LO:
    .db $00, $00, $00, $00, $00, $00, $00, $00, $00
    .db $14, $14, $14, $14, $14, $14, $14, $14, $14
    .db $14, $14, $14, $14, $14, $14, $14, $14, $14
TARGET_HI:
    .db $04, $04, $04, $04, $04, $04, $04, $04, $04
    .db $40, $40, $40, $40, $40, $40, $40, $40, $40
    .db $40, $40, $40, $40, $40, $40, $40, $40, $40
PARITY:
    .db 0, 0, 0, 0, 0, 0, 0, 0, 0
    .db 0, 0, 0, 0, 0, 0, 0, 0, 0
    .db 1, 1, 1, 1, 1, 1, 1, 1, 1
OFFSET:
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8

.goto $FFFA
    .dw nmi, reset, irq

.org $0000 $1FFF
