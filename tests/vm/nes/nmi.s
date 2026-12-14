; The vertical blank NMI (tools/vm/compare.py --target nes): when it is taken, and how far apart.
;
; Arrival: for j = 0-4, after sync (T): NMIs on at T+18, then from T + 29577 + j a loop of
; INX / JMP (5 cycles) runs until the NMI; X tells which round it came in (the flag rises about
; T + 29781; the NMI is taken after the instruction the CPU sees it in).
;
; Intervals: NMIs on, a loop counting Y:X (INX / BNE: 5 cycles a count, 9 when X wraps and Y
; counts) restarted from 0 by each NMI, which keeps the count: 29780 2/3 cycles a frame (rendering
; off) is 5956 counts, plus or minus the NMI's own cycles. The first interval is partial.
;
;   $0300+j  the arrival round, j = 0-4
;   $0308+k  the low bytes of intervals k = 0-5    $0310+k  the high bytes
;
;   necro -t nes -o nmi.nes tests/vm/nes/nmi.s

.cartridge
.cartridge_prg_roms 1
.cartridge_chr_roms 1

.org $C000
    .include "common.inc"

mode    = $02                   ; bit 7 set: counting intervals
count   = $03                   ; intervals kept
lo      = $04
hi      = $05

ARRIVAL = RESULTS
LOW     = RESULTS + 8
HIGH    = RESULTS + 16

main:
    LDA #0
    STA sweep
arrival_next:
    JSR sync                    ; T + 9
    BIT PPUSTATUS               ; read at T + 12: clears the flag that has just risen
    LDA #$80
    STA PPUCTRL                 ; NMIs on (T + 18)
    LDA sweep
    JSR dfrac                   ; 31 + j
    LDY #23
    JSR wait_y                  ; 29520
    LDX #0                      ; the loop from T + 29577 + j
.count:
    INX
    JMP .count

; The arrival NMI: keep X, NMIs off, drop the interrupt's return and go on with the next j.
arrived:
    TXA
    LDX sweep
    STA ARRIVAL,X
    LDA #0
    STA PPUCTRL
    PLA
    PLA
    PLA
    INC sweep
    LDA sweep
    CMP #5
    BNE arrival_next

    LDA #$80
    STA mode
    BIT PPUSTATUS
.wait:
    BIT PPUSTATUS               ; start just after a vertical blank, so the first NMI is a frame away
    BPL .wait
    LDX #0
    LDY #0
    LDA #$80
    STA PPUCTRL
.loop:
    INX
    BNE .loop
    INY
    JMP .loop

nmi:
    BIT mode
    BPL arrived
    STX lo
    STY hi
    LDX count
    LDA lo
    STA LOW,X
    LDA hi
    STA HIGH,X
    INX
    STX count
    CPX #6
    BEQ .stop
    LDX #0
    LDY #0
    RTI
.stop:
    LDA #0
    STA PPUCTRL
    JMP finish

irq:
    RTI

.goto $FFFA
    .dw nmi, reset, irq

.org $0000 $1FFF
