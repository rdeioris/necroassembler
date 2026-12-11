; Badlines: FLD, flexible line distance, makes the whole screen bounce down and up.
; On a badline, a line where the low 3 bits of RASTER equal YSCROLL (SCROLY bits 0-2) inside
; the display window, the VIC-II stops the CPU for about 40 cycles to fetch the next row of
; screen codes and colours, and only then draws that character row. A raster IRQ just above
; the window rewrites YSCROLL on every line so that it never matches: no badline comes, the
; VIC draws no character rows, and the text waits. After a number of lines from a bounce table
; YSCROLL goes back to 3, the next matching line is a badline, and the text starts there,
; that many lines lower. The border and background between are the background colour.
; The system pushed A, X and Y before jumping through CINV: the handler restores them.
;
;   necro -t c64 -o badlines.prg examples/c64/badlines.s

.org $0801
.basic_sys

phase   = $02
lines   = $03                   ; this frame's FLD lines
ptr     = $FB

IRQ_LINE = $2E                  ; above the first badline ($30-$37)
NORMAL   = %00011011            ; DEN, 25 rows, YSCROLL 3, raster bit 8 = 0

start:
    SEI
    LDA #$7F
    STA CIAICR
    STA CI2ICR
    LDA CIAICR
    LDA CI2ICR

    LDA #6
    STA EXTCOL
    LDA #0
    STA BGCOL0

    ; fill the screen: each row says its number, in colours
    LDA #$00
    STA ptr
    LDA #$04
    STA ptr+1
    LDX #0                      ; the row
.row:
    LDY #0
.char:
    LDA row_text,Y
    CMP #$40
    BCC .code
    AND #$3F
.code:
    STA (ptr),Y
    INY
    CPY #40
    BNE .char
    ; the row's number in the last two columns
    TXA
    LSR
    LSR
    LSR
    LSR
    ORA #$30
    LDY #38
    STA (ptr),Y
    TXA
    AND #15
    TAY
    LDA hex_digits,Y
    LDY #39
    STA (ptr),Y
    ; colour RAM: the same place, $D400 higher
    LDA ptr+1
    PHA
    CLC
    ADC #$D4
    STA ptr+1
    TXA
    AND #7
    TAY
    LDA row_colours,Y
    LDY #39
.colour:
    STA (ptr),Y
    DEY
    BPL .colour
    PLA
    STA ptr+1
    LDA ptr
    CLC
    ADC #40
    STA ptr
    BCC .next
    INC ptr+1
.next:
    INX
    CPX #25
    BNE .row

    LDA #<irq
    STA CINV
    LDA #>irq
    STA CINV+1
    LDA #NORMAL
    STA SCROLY
    LDA #IRQ_LINE
    STA RASTER
    LDA #1
    STA IRQMSK
    STA VICIRQ
    CLI
.idle:
    JMP .idle

; ---- the raster IRQ, on line $2E
irq:
    LDA #1
    STA VICIRQ
    LDX lines
    BEQ .done
.line:
    LDA RASTER
.wait:
    CMP RASTER
    BEQ .wait                   ; a new line, L, has started
    LDA RASTER
    CLC
    ADC #2                      ; YSCROLL = (L + 2) AND 7: neither this line nor the next
    AND #7                      ; can match it
    ORA #NORMAL & $F8
    STA SCROLY
    DEX
    BNE .line
.done:
    LDA #NORMAL
    STA SCROLY                  ; YSCROLL 3 again: the next line with RASTER AND 7 = 3 is a badline

    ; the next frame's distance
    INC phase
    LDA phase
    AND #63
    TAX
    LDA bounce,X
    STA lines

    PLA
    TAY
    PLA
    TAX
    PLA
    RTI

row_text:
    .db "  FLD: NO BADLINE, NO TEXT ROW.  ROW $  "

hex_digits:
    .db "0123456789", 1, 2, 3, 4, 5, 6   ; screen codes: A-F are 1-6

row_colours:
    .db 1, 15, 12, 11, 12, 15, 1, 7

; FLD lines per frame: 72 * |sin(pi i / 64)|
bounce:
    .db 0, 4, 7, 11, 14, 17, 21, 24, 28, 31, 34, 37, 40, 43, 46, 48
    .db 51, 53, 56, 58, 60, 62, 63, 65, 67, 68, 69, 70, 71, 71, 72, 72
    .db 72, 72, 72, 71, 71, 70, 69, 68, 67, 65, 63, 62, 60, 58, 56, 53
    .db 51, 48, 46, 43, 40, 37, 34, 31, 28, 24, 21, 17, 14, 11, 7, 4
