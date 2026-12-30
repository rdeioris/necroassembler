; The DMC's DMA stalls (tools/vm/compare.py --target nes). Each sample byte the DMC fetches halts
; the CPU: the NESdev wiki's "DMA" gives a load (the first byte, after a $4015 write starts a
; sample with the buffer empty) and a reload (each next byte) 4 cycles each when the CPU is reading,
; 3 for a load that lands so, more when the CPU is writing (not here: the CPU is in DEX / BNE).
;
; The stall is measured against the next vertical blank: rate 15 (54 cycles a bit), the sample at
; $C000; after sync (T), $4015 = $10 (or $00 for the reference) at T + 61 + p, then from
; T + 29653 + p + o (without the stalls) the 9-cycle poll of $2002 bit 7 (common.inc), o = 0-8.
; The sample, 1 byte (a load) or 17 (a load and 16 reloads), ends long before the poll.
;
;   $0300+o  rounds until the flag read set, no sample
;   $0309+o  1 byte, p = 0    $0312+o  1 byte, p = 1    $031B+o  17 bytes, p = 0
;
;   necro -t nes -o dmcdma.nes tests/vm/nes/dmcdma.s

.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 1

.org $C000
    .include "common.inc"

main:
    LDA #0
    STA sweep
.next:
    LDA #0
    STA SND_CHN                 ; the DMC stopped
    LDA #$0F
    STA DMC_FREQ                ; rate 15, no IRQ, no loop
    LDA #0
    STA DMC_START               ; the sample at $C000
    LDX sweep
    LDA LENGTH,X
    STA DMC_LEN
    JSR sync                    ; T + 9
    BIT PPUSTATUS               ; read at T + 12
    LDX sweep
    LDA PARITY,X
    JSR dfrac                   ; 31 + p
    LDX sweep
    LDA ENABLE,X
    STA SND_CHN                 ; written at T + 61 + p
    LDX sweep
    LDA OFFSET,X
    JSR dfrac                   ; 31 + o
    LDY #23
    JSR wait_y                  ; 29520
    LDX #1
    JSR wait_x                  ; 16
    JSR poll_vbl                ; first read at T + 29653 + p + o, and the stalls
    TXA
    LDX sweep
    STA RESULTS,X
    INC sweep
    LDA sweep
    CMP #36
    BNE .next
    LDA #0
    STA SND_CHN
    JMP finish

nmi:
irq:
    RTI

.align 256
ENABLE:
    .db $00, $00, $00, $00, $00, $00, $00, $00, $00
    .db $10, $10, $10, $10, $10, $10, $10, $10, $10
    .db $10, $10, $10, $10, $10, $10, $10, $10, $10
    .db $10, $10, $10, $10, $10, $10, $10, $10, $10
LENGTH:
    .db 0, 0, 0, 0, 0, 0, 0, 0, 0
    .db 0, 0, 0, 0, 0, 0, 0, 0, 0
    .db 0, 0, 0, 0, 0, 0, 0, 0, 0
    .db 1, 1, 1, 1, 1, 1, 1, 1, 1
PARITY:
    .db 0, 0, 0, 0, 0, 0, 0, 0, 0
    .db 0, 0, 0, 0, 0, 0, 0, 0, 0
    .db 1, 1, 1, 1, 1, 1, 1, 1, 1
    .db 0, 0, 0, 0, 0, 0, 0, 0, 0
OFFSET:
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8

.goto $FFFA
    .dw nmi, reset, irq

.org $0000 $1FFF
