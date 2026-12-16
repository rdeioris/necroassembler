; Text: a framed message on the 40x24 text screen, in normal, inverse and flashing letters.
; Text page 1 is the memory at $0400-$07FF, one byte per character, but its rows are not in
; order: the screen is three bands of 8 rows, row r of a band starting $80 * r after the band's
; start ($0400, $0428, $0450). The code of a character picks its look: $80-$FF normal (the ASCII
; code with bit 7 set), $00-$3F inverse, $40-$7F flashing. The II+ has upper case only.
; The program writes the screen itself: no Monitor or Applesoft routine is called.
;
;   necro -t apple2 -o text.bin examples/apple2/text.s

.org $0803

ptr     = $06                   ; zero page pointer to a screen row
src     = $08                   ; pointer to a string
col     = $0A
style   = $0B                   ; AND mask, then ORA mask, applied to each character
style_or = $0C
msg_index = $0D

NORMAL  = $80                   ; bit 7 set
INVERSE = $00                   ; codes $00-$3F
FLASH   = $40                   ; codes $40-$7F

start:
    BIT TXTSET                  ; text mode...
    BIT LOWSCR                  ; ...page 1
    BIT MIXCLR

    ; clear the screen: all 24 rows of spaces ($A0, a normal space)
    LDX #23
.clear_row:
    JSR row_address
    LDY #39
    LDA #$A0
.clear_char:
    STA (ptr),Y
    DEY
    BPL .clear_char
    DEX
    BPL .clear_row

    ; the frame: rows 0 and 23 and columns 0 and 39 in inverse spaces ($20)
    LDX #0
    JSR inverse_row
    LDX #23
    JSR inverse_row
    LDX #22
.sides:
    JSR row_address
    LDA #$20
    LDY #0
    STA (ptr),Y
    LDY #39
    STA (ptr),Y
    DEX
    BNE .sides

    ; the messages: row, column, style, string
    LDX #0
.message:
    LDA messages,X              ; row; $FF ends the list
    BMI .done
    STX msg_index
    PHA
    LDA messages+1,X
    STA col
    LDA messages+2,X
    STA style
    LDA messages+3,X
    STA style_or
    LDA messages+4,X
    STA src
    LDA messages+5,X
    STA src+1
    PLA
    TAX
    JSR print
    LDA msg_index
    CLC
    ADC #6
    TAX
    BNE .message                ; always

.done:
    JMP .done                   ; nothing more to do: the screen stays

; X = row: ptr = the address of its first character. The rows' addresses are in a table.
row_address:
    TXA
    ASL
    TAY
    LDA text_rows,Y
    STA ptr
    LDA text_rows+1,Y
    STA ptr+1
    RTS

; X = row: fills it with inverse spaces.
inverse_row:
    JSR row_address
    LDY #39
    LDA #$20
.loop:
    STA (ptr),Y
    DEY
    BPL .loop
    RTS

; X = row, col = column, src = string ending in 0: writes it, each character's ASCII code
; ANDed with style and ORed with style_or.
print:
    JSR row_address
    LDA ptr
    CLC
    ADC col
    STA ptr                     ; no carry: a row never crosses a page
    LDY #0
.char:
    LDA (src),Y
    BEQ .end
    AND style
    ORA style_or
    STA (ptr),Y
    INY
    BNE .char
.end:
    RTS

; The start of each text row, page 1.
text_rows:
    .dw $0400, $0480, $0500, $0580, $0600, $0680, $0700, $0780
    .dw $0428, $04A8, $0528, $05A8, $0628, $06A8, $0728, $07A8
    .dw $0450, $04D0, $0550, $05D0, $0650, $06D0, $0750, $07D0

; row, column, AND mask, OR mask, string
messages:
    .db 4, 8, $FF, NORMAL
    .dw hello
    .db 7, 4, $FF, NORMAL
    .dw line1
    .db 9, 4, $FF, NORMAL
    .dw line2
    .db 13, 12, $3F, INVERSE
    .dw inverse
    .db 15, 12, $3F, FLASH
    .dw flashing
    .db 19, 4, $FF, NORMAL
    .dw chars
    .db $FF

hello:      .db "HELLO FROM THE APPLE ][", 0
line1:      .db "40 COLUMNS, 24 ROWS, $0400-$07FF", 0
line2:      .db "THREE BANDS OF 8 ROWS, $28 APART", 0
inverse:    .db "INVERSE LETTERS", 0
flashing:   .db "FLASHING LETTERS", 0
chars:      .db "0123456789 !\"#$%&'()*+,-./:;<=>?", 0
