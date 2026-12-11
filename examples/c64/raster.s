; Raster bars: three colour bars bouncing up and down, changed line by line from a raster IRQ.
; The VIC-II raises an IRQ when its beam reaches the line in RASTER ($D012, bit 8 in SCROLY).
; The program turns off the CIA's timer IRQ, points the RAM IRQ vector CINV ($0314) at its
; handler and asks for a raster IRQ. The handler changes the border colour at the start of each
; line, then picks the next frame's line from a sine table. With the screen blanked (DEN off) the
; whole picture is border and there are no badlines to steal cycles.
; The system's IRQ code pushes A, X and Y before it jumps through CINV, so the handler pulls them
; back itself and ends with RTI.
;
;   necro -t c64 -o raster.prg examples/c64/raster.s

.org $0801
.basic_sys

phase   = $02

start:
    SEI                         ; no IRQ while the vector changes
    LDA #$7F
    STA CIAICR                  ; CIA 1: no timer IRQ
    STA CI2ICR                  ; CIA 2: no NMI
    LDA CIAICR                  ; reading clears what is pending
    LDA CI2ICR

    LDA #<irq
    STA CINV
    LDA #>irq
    STA CINV+1

    LDA #%00001011
    STA SCROLY                  ; DEN = 0 (blank), 25 rows, YSCROLL 3, raster bit 8 = 0
    LDA #30
    STA RASTER                  ; the first IRQ's line
    LDA #0
    STA EXTCOL
    LDA #1
    STA IRQMSK                  ; raster IRQ on
    STA VICIRQ                  ; clear an old request
    CLI

.idle:
    JMP .idle                   ; everything else happens in the IRQ

; ---- the raster IRQ
irq:
    LDA #1
    STA VICIRQ                  ; acknowledge: the VIC drops IRQ
    LDX #0
.line:
    LDA RASTER
.next:
    CMP RASTER
    BEQ .next                   ; wait for the beam to start a new line
    LDA bar_colours,X
    STA EXTCOL
    INX
    CPX #BAR_LINES
    BNE .line

    ; the next frame's line: phase moves along the sine
    INC phase
    LDA phase
    AND #63
    TAX
    LDA sine,X
    STA RASTER

    PLA                         ; Y, X and A, as the system pushed them
    TAY
    PLA
    TAX
    PLA
    RTI

; One colour per line: three bars, each dark to light to dark, and black after them.
bar_colours:
    .db 9, 2, 8, 10, 15, 7, 1, 7, 15, 10, 8, 2, 9, 0
    .db 11, 5, 13, 3, 13, 1, 1, 13, 3, 13, 5, 11, 0
    .db 6, 11, 4, 14, 3, 15, 1, 15, 3, 14, 4, 11, 6, 0
bar_end:
BAR_LINES = bar_end - bar_colours

; The bars' first line: 115 + 85 * sin(2 pi i / 64)
sine:
    .db 115, 123, 132, 140, 148, 155, 162, 169, 175, 181, 186, 190, 194, 196, 198, 200
    .db 200, 200, 198, 196, 194, 190, 186, 181, 175, 169, 162, 155, 148, 140, 132, 123
    .db 115, 107, 98, 90, 82, 75, 68, 61, 55, 49, 44, 40, 36, 34, 32, 30
    .db 30, 30, 32, 34, 36, 40, 44, 49, 55, 61, 68, 75, 82, 90, 98, 107
