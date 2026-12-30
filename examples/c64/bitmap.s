; Bitmap: a frame, two diagonals and a sine wave drawn dot by dot on the 320x200 hi-res bitmap.
; In bitmap mode (BMM, bit 5 of SCROLY) the VIC-II reads 8000 bytes of dots instead of
; characters: here at $2000, chosen by bit 3 of VMCSB. The bytes go in 8x8 cells like the
; characters they replace: the 8 bytes of a cell are its 8 lines, then comes the next cell to
; the right, 320 bytes a cell row. Each cell's two colours come from the screen RAM: the high
; nibble for the 1 dots, the low nibble for the 0 dots; here every cell row has its own colour.
;
;   necro -t c64 -o bitmap.prg examples/c64/bitmap.s

.org $0801
.basic_sys

ptr     = $FB
x_lo    = $02                   ; the dot to plot: x (0-319) and y (0-199)
x_hi    = $03
py      = $04
count   = $05

BITMAP  = $2000
SCREEN  = $0400

start:
    LDA #0
    STA EXTCOL
    LDA #%00111011
    STA SCROLY                  ; bitmap mode, display on, 25 rows, YSCROLL 3
    LDA #%00011000
    STA VMCSB                   ; screen (colours) at $0400, bitmap at $2000
    LDA #%11001000
    STA SCROLX                  ; 40 columns, not multicolour

    ; clear the bitmap: $2000-$3FFF
    LDA #<BITMAP
    STA ptr
    LDA #>BITMAP
    STA ptr+1
    LDA #0
    TAY
.clear:
    STA (ptr),Y
    INY
    BNE .clear
    INC ptr+1
    LDX ptr+1
    CPX #>(BITMAP + $2000)
    BNE .clear

    ; the colours: a colour per cell row on black, 40 cells a row
    LDA #<SCREEN
    STA ptr
    LDA #>SCREEN
    STA ptr+1
    LDX #0                      ; the cell row
.colour_row:
    LDA row_colours,X
    LDY #39
.colour:
    STA (ptr),Y
    DEY
    BPL .colour
    LDA ptr
    CLC
    ADC #40
    STA ptr
    BCC .no_carry
    INC ptr+1
.no_carry:
    INX
    CPX #25
    BNE .colour_row

    ; ---- the frame: top and bottom lines, x = 0-319
    JSR x_start
.horizontal:
    LDA #0
    STA py
    JSR plot
    LDA #199
    STA py
    JSR plot
    JSR x_next
    BNE .horizontal

    ; ---- the sides and the diagonals: y = 0-199
    LDA #0
    STA py
.vertical:
    LDA #0
    STA x_hi
    STA x_lo
    JSR plot                    ; (0, y)
    LDA #<319
    STA x_lo
    LDA #>319
    STA x_hi
    JSR plot                    ; (319, y)
    LDA py
    CLC
    ADC #60
    STA x_lo
    LDA #0
    STA x_hi
    JSR plot                    ; (60 + y, y)
    LDA #259 - 256
    SEC
    SBC py
    STA x_lo
    LDA #1
    SBC #0
    STA x_hi
    JSR plot                    ; (259 - y, y)
    INC py
    LDA py
    CMP #200
    BNE .vertical

    ; ---- the sine wave: y = 36 + sine(x) / 2
    JSR x_start
.wave:
    LDX x_lo
    LDA sine,X
    LSR
    CLC
    ADC #36
    STA py
    JSR plot
    JSR x_next
    BNE .wave

.done:
    JMP .done

; x = 0
x_start:
    LDA #0
    STA x_lo
    STA x_hi
    RTS

; x = x + 1; Z = 1 when it reaches 320
x_next:
    INC x_lo
    BNE .compare
    INC x_hi
.compare:
    LDA x_hi
    CMP #>320
    BNE .end
    LDA x_lo
    CMP #<320
.end:
    RTS

; Sets the dot at x_lo/x_hi, py. Its byte is BITMAP + (y / 8) * 320 + (x AND $1F8) + (y AND 7),
; its bit 7 - (x AND 7): the leftmost dot is bit 7.
plot:
    LDA py
    LSR
    LSR
    LSR
    TAX                         ; the cell row
    LDA py
    AND #7
    CLC
    ADC cell_rows_lo,X          ; (no carry: the low bytes are multiples of 64)
    STA ptr
    LDA cell_rows_hi,X
    STA ptr+1
    LDA x_lo
    AND #$F8
    CLC
    ADC ptr
    STA ptr
    LDA ptr+1
    ADC x_hi
    STA ptr+1
    LDA x_lo
    AND #7
    TAX
    LDY #0
    LDA (ptr),Y
    ORA dot_bits,X
    STA (ptr),Y
    RTS

dot_bits:
    .db $80, $40, $20, $10, $08, $04, $02, $01

; BITMAP + 320 * cell row
cell_rows_lo:
    .db $00, $40, $80, $C0, $00, $40, $80, $C0, $00, $40, $80, $C0, $00, $40, $80, $C0, $00, $40, $80, $C0, $00, $40, $80, $C0, $00
cell_rows_hi:
    .db $20, $21, $22, $23, $25, $26, $27, $28, $2A, $2B, $2C, $2D, $2F, $30, $31, $32, $34, $35, $36, $37, $39, $3A, $3B, $3C, $3E

; the dots' colour (high nibble) on black (low nibble), per cell row
row_colours:
    .db $70, $70, $D0, $D0, $50, $50, $30, $30, $E0, $E0, $60, $60, $40, $40
    .db $A0, $A0, $20, $20, $80, $80, $90, $90, $10, $10, $F0

; 127.5 + 127.5 * sin(2 pi i / 256)
sine:
    .db 128, 131, 134, 137, 140, 143, 146, 149, 152, 155, 158, 162, 165, 167, 170, 173
    .db 176, 179, 182, 185, 188, 190, 193, 196, 198, 201, 203, 206, 208, 211, 213, 215
    .db 218, 220, 222, 224, 226, 228, 230, 232, 234, 235, 237, 238, 240, 241, 243, 244
    .db 245, 246, 248, 249, 250, 250, 251, 252, 253, 253, 254, 254, 254, 255, 255, 255
    .db 255, 255, 255, 255, 254, 254, 254, 253, 253, 252, 251, 250, 250, 249, 248, 246
    .db 245, 244, 243, 241, 240, 238, 237, 235, 234, 232, 230, 228, 226, 224, 222, 220
    .db 218, 215, 213, 211, 208, 206, 203, 201, 198, 196, 193, 190, 188, 185, 182, 179
    .db 176, 173, 170, 167, 165, 162, 158, 155, 152, 149, 146, 143, 140, 137, 134, 131
    .db 128, 124, 121, 118, 115, 112, 109, 106, 103, 100, 97, 93, 90, 88, 85, 82
    .db 79, 76, 73, 70, 67, 65, 62, 59, 57, 54, 52, 49, 47, 44, 42, 40
    .db 37, 35, 33, 31, 29, 27, 25, 23, 21, 20, 18, 17, 15, 14, 12, 11
    .db 10, 9, 7, 6, 5, 5, 4, 3, 2, 2, 1, 1, 1, 0, 0, 0
    .db 0, 0, 0, 0, 1, 1, 1, 2, 2, 3, 4, 5, 5, 6, 7, 9
    .db 10, 11, 12, 14, 15, 17, 18, 20, 21, 23, 25, 27, 29, 31, 33, 35
    .db 37, 40, 42, 44, 47, 49, 52, 54, 57, 59, 62, 65, 67, 70, 73, 76
    .db 79, 82, 85, 88, 90, 93, 97, 100, 103, 106, 109, 112, 115, 118, 121, 124
