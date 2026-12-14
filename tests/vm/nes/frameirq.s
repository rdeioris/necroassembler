; The frame counter's IRQ flag (tools/vm/compare.py --target nes). A $4017 write of $00 restarts
; the 4-step sequence with its IRQ on; the NESdev wiki's "APU Frame Counter" has the flag set at
; APU cycle 14914 of the sequence (CPU cycle 29828, then again on 29829 and 29830), the sequence
; starting 4 or 3 CPU cycles after the write, on a get cycle (timing::FRAME_WRITE_DELAY, FRAME_IRQ_4).
;
; Each measurement: $4017 = $40 (IRQ off, flag cleared by a $4015 read) before sync (T); the $00
; written at W = T + 56 + p (p = 0, 1: the write's two parities against the APU's get/put cycles);
; from W + 29782 + o the 9-cycle poll of $4015 bit 6 (common.inc), o = 0-8. IRQs stay masked.
;
;   $0300+o  rounds until the flag read set, p = 0      $0309+o  p = 1
;
;   necro -t nes -o frameirq.nes tests/vm/nes/frameirq.s

.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 1

.org $C000
    .include "common.inc"

main:
    LDA #0
    STA sweep
.next:
    LDA #$40
    STA JOY2
    LDA SND_CHN
    JSR sync                    ; T + 9
    BIT PPUSTATUS               ; read at T + 12
    LDX sweep
    LDA PARITY,X
    JSR dfrac                   ; 31 + p
    LDA #0
    STA JOY2                    ; W = T + 56 + p
    LDX sweep
    LDA OFFSET,X
    JSR dfrac                   ; 31 + o
    LDY #23
    JSR wait_y                  ; 29520
    LDX #39
    JSR wait_x                  ; 206
    JSR poll_frame_irq          ; first read at W + 29782 + o
    TXA
    LDX sweep
    STA RESULTS,X
    INC sweep
    LDA sweep
    CMP #18
    BNE .next
    LDA #$40
    STA JOY2
    JMP finish

nmi:
irq:
    RTI

.align 256
PARITY:
    .db 0, 0, 0, 0, 0, 0, 0, 0, 0
    .db 1, 1, 1, 1, 1, 1, 1, 1, 1
OFFSET:
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8
    .db 0, 1, 2, 3, 4, 5, 6, 7, 8

.goto $FFFA
    .dw nmi, reset, irq

.org $0000 $1FFF
