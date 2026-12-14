; Lo-res: moving diagonal stripes, the 16 colours, and four lines of text under them.
; Lo-res graphics show the text page's memory as 40x48 coloured blocks: each byte is two blocks
; on top of each other, the low nibble above and the high nibble below, one of 16 colours each.
; With MIXSET the bottom four text rows stay text. The soft switches are flipped by reading
; them: TXTCLR (graphics), LORES, MIXSET and LOWSCR (page 1, $0400-$07FF).
;
;   necro -t apple2 -o lores.bin examples/apple2/lores.s

.org $0803

ptr     = $06                   ; the current screen row
y_top   = $08                   ; the block row of the top nibble (2 * text row)
sum     = $09
top     = $0A
phase   = $0B                   ; moves the stripes
row     = $0C
src     = $0D

STRIPE_ROWS = 16                ; text rows 0-15: the stripes (block rows 0-31)
CHART_ROW   = 16                ; text rows 16-19: the colour chart (block rows 32-39)

start:
    BIT TXTCLR                  ; graphics...
    BIT LORES                   ; ...lo-res...
    BIT MIXSET                  ; ...with 4 lines of text at the bottom...
    BIT LOWSCR                  ; ...from page 1

    ; the text rows: spaces, then the captions
    LDX #20
.clear_text:
    JSR row_address
    LDY #39
    LDA #$A0
.space:
    STA (ptr),Y
    DEY
    BPL .space
    INX
    CPX #24
    BNE .clear_text

    LDX #21
    LDA #<caption
    LDY #>caption
    JSR print
    LDX #23
    LDA #<digits
    LDY #>digits
    JSR print

    ; the chart's rows black first: they still hold the spaces of the text page ($A0), which
    ; lo-res shows as grey and black stripes either side of the chart
    LDX #CHART_ROW
.black_row:
    JSR row_address
    LDY #39
    LDA #$00
.black:
    STA (ptr),Y
    DEY
    BPL .black
    INX
    CPX #CHART_ROW + 4
    BNE .black_row

    ; the colour chart: colour c in columns 4 + 2c and 5 + 2c, both nibbles
    LDX #CHART_ROW
.chart_row:
    JSR row_address
    LDY #0
.chart:
    TYA
    STA top
    ASL
    ASL
    ASL
    ASL
    ORA top                     ; the colour in both blocks
    STY sum
    PHA
    TYA
    ASL
    CLC
    ADC #4
    TAY
    PLA
    STA (ptr),Y
    INY
    STA (ptr),Y
    LDY sum
    INY
    CPY #16
    BNE .chart
    INX
    CPX #CHART_ROW + 4
    BNE .chart_row

    ; ---- the stripes, forever: colour = ((x + y) / 4 + phase) mod 16
.frame:
    LDX #0
.stripe_row:
    STX row
    JSR row_address
    TXA
    ASL
    STA y_top
    LDY #39
.block:
    TYA
    CLC
    ADC y_top
    STA sum                     ; x + y of the top block
    LSR
    LSR
    CLC
    ADC phase
    AND #$0F
    STA top
    LDA sum
    CLC
    ADC #1                      ; x + y of the block below it
    LSR
    LSR
    CLC
    ADC phase
    ASL                         ; into the high nibble (the bits above fall out)
    ASL
    ASL
    ASL
    ORA top
    STA (ptr),Y
    DEY
    BPL .block
    LDX row
    INX
    CPX #STRIPE_ROWS
    BNE .stripe_row

    JSR wait
    DEC phase                   ; the stripes move down and to the right
    JMP .frame

; About 1/20 of a second: 40 * 256 * 5 cycles.
wait:
    LDX #40
    LDY #0
.loop:
    DEY
    BNE .loop
    DEX
    BNE .loop
    RTS

; X = text row: ptr = its address.
row_address:
    TXA
    ASL
    TAY
    LDA text_rows,Y
    STA ptr
    LDA text_rows+1,Y
    STA ptr+1
    RTS

; X = text row, A/Y = the string (ending in 0): writes it from column 0, in normal letters.
print:
    STA src
    STY src+1
    JSR row_address
    LDY #0
.char:
    LDA (src),Y
    BEQ .end
    ORA #$80
    STA (ptr),Y
    INY
    BNE .char
.end:
    RTS

text_rows:
    .dw $0400, $0480, $0500, $0580, $0600, $0680, $0700, $0780
    .dw $0428, $04A8, $0528, $05A8, $0628, $06A8, $0728, $07A8
    .dw $0450, $04D0, $0550, $05D0, $0650, $06D0, $0750, $07D0

caption:    .db "    LO-RES: 40X48 BLOCKS, 16 COLOURS", 0
digits:     .db "    0 1 2 3 4 5 6 7 8 9 A B C D E F", 0
