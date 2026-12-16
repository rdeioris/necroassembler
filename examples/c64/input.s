; Input: joystick 2 moves a ball, and an 8x8 grid shows the keyboard matrix as it is scanned.
; CIA 1 reads both. The keyboard is a matrix of 8 columns and 8 rows: the program drives one
; column low on port A ($DC00) and reads the rows on port B ($DC01), where a 0 is a key down.
; Joystick 2 is wired to port A's lines too (bit 0 up, 1 down, 2 left, 3 right, 4 fire, 0 while
; pressed): with no column driven, reading port A gives the stick. That shared wiring is why
; moving the stick can make keys seem pressed. The grid has a line per column (PA0-PA7) and a
; cell per row (PB0-PB7), lit in reverse video while the key is down; ? marks the keys without
; a character (RETURN, the cursor keys, the function keys, SHIFT...), _ the space bar.
;
;   necro -t c64 -o input.prg examples/c64/input.s

.org $0801
.basic_sys

ptr     = $FB
cptr    = $FD
column  = $02
rows    = $03                   ; port B for the column being shown
index   = $04                   ; column * 8 + row: the key's place in the glyph table
ball_x  = $05
ball_y  = $06
stick   = $07
colour  = $08
ticks   = $09
src     = $22

GRID_ROW = 3                    ; the grid's first line and column on the screen
GRID_COL = 24
TOP      = 13                   ; the ball stays in rows 13-24
BALL     = $51                  ; a filled circle

start:
    LDA #$7F
    STA CIAICR                  ; no timer IRQ: nothing else touches the CIA's ports
    LDA CIAICR
    LDA #$FF
    STA CIDDRA                  ; port A: outputs (the columns)
    LDA #$00
    STA CIDDRB                  ; port B: inputs (the rows)

    LDA #0
    STA EXTCOL
    STA BGCOL0
    LDX #0
.clear:
    LDA #$20
    STA $0400,X
    STA $0500,X
    STA $0600,X
    STA $06E8,X
    LDA #15                     ; light grey
    STA $D800,X
    STA $D900,X
    STA $DA00,X
    STA $DAE8,X
    INX
    BNE .clear

    LDX #0
    LDY #1
    LDA #<title
    STA src
    LDA #>title
    STA src+1
    JSR print
    LDX #11
    LDY #1
    LDA #<help
    STA src
    LDA #>help
    STA src+1
    JSR print

    LDA #20
    STA ball_x
    LDA #18
    STA ball_y

.frame:
    LDA #250
.wait:
    CMP RASTER
    BNE .wait
    JSR scan_keyboard
    JSR joystick
    JMP .frame

; Drives each column low in turn and shows its 8 keys.
scan_keyboard:
    LDA #0
    STA column
.column:
    LDX column
    LDA column_bits,X
    STA CIAPRA                  ; this column low, the others high
    LDA CIAPRB
    STA rows                    ; a 0 bit is a key down
    TXA
    CLC
    ADC #GRID_ROW
    TAX
    LDY #GRID_COL
    JSR locate
    LDA column
    ASL
    ASL
    ASL
    STA index
    LDY #0
.key:
    LDX index
    LDA key_glyphs,X
    LSR rows                    ; C = this row's bit
    BCS .up
    ORA #$80                    ; down: reverse video
.up:
    STA (ptr),Y
    INC index
    INY
    INY                         ; a cell every other column
    CPY #16
    BNE .key
    INC column
    LDA column
    CMP #8
    BNE .column
    RTS

; Reads the stick: fire picks the ball's colour, and every 4 frames it moves a cell.
joystick:
    LDA #$FF
    STA CIAPRA                  ; no column: only the stick pulls port A's lines low
    LDA CIAPRA
    STA stick
    LDX #7                      ; yellow...
    AND #%00010000
    BNE .no_fire
    LDX #2                      ; ...red while fire is held
.no_fire:
    STX colour

    INC ticks
    LDA ticks
    AND #3
    BNE .draw
    LDX ball_y                  ; rub the ball out where it was
    LDY ball_x
    JSR locate
    LDY #0
    LDA #$20
    STA (ptr),Y

    LSR stick                   ; bit 0: up
    BCS .no_up
    LDA ball_y
    CMP #TOP + 1
    BCC .no_up
    DEC ball_y
.no_up:
    LSR stick                   ; bit 1: down
    BCS .no_down
    LDA ball_y
    CMP #24
    BCS .no_down
    INC ball_y
.no_down:
    LSR stick                   ; bit 2: left
    BCS .no_left
    LDA ball_x
    BEQ .no_left
    DEC ball_x
.no_left:
    LSR stick                   ; bit 3: right
    BCS .draw
    LDA ball_x
    CMP #39
    BCS .draw
    INC ball_x
.draw:
    LDX ball_y
    LDY ball_x
    JSR locate
    LDY #0
    LDA #BALL
    STA (ptr),Y
    LDA colour
    STA (cptr),Y
    RTS

; X = row, Y = column: ptr and cptr = the screen and colour RAM addresses there.
locate:
    TXA
    ASL
    TAX
    TYA
    CLC
    ADC screen_rows,X
    STA ptr
    STA cptr
    LDA screen_rows+1,X
    ADC #0
    STA ptr+1
    CLC
    ADC #$D4                    ; colour RAM is $D400 above the screen
    STA cptr+1
    RTS

; X = row, Y = column: writes the string at src (ASCII, ending in 0) there.
print:
    JSR locate
    LDY #0
.char:
    LDA (src),Y
    BEQ .end
    CMP #$40
    BCC .code
    AND #$3F
.code:
    STA (ptr),Y
    INY
    BNE .char
.end:
    RTS

column_bits:
    .db %11111110, %11111101, %11111011, %11110111, %11101111, %11011111, %10111111, %01111111

; The keys' screen codes, a line per column, a byte per row (PB0 first).
key_glyphs:
    .db $3F, $3F, $3F, $3F, $3F, $3F, $3F, $3F   ; PA0
    .db $33, $17, $01, $34, $1A, $13, $05, $3F   ; PA1
    .db $35, $12, $04, $36, $03, $06, $14, $18   ; PA2
    .db $37, $19, $07, $38, $02, $08, $15, $16   ; PA3
    .db $39, $09, $0A, $30, $0D, $0B, $0F, $0E   ; PA4
    .db $2B, $10, $0C, $2D, $2E, $3A, $00, $2C   ; PA5
    .db $3F, $2A, $3B, $3F, $3F, $3D, $3F, $2F   ; PA6
    .db $31, $3F, $3F, $32, $1F, $3F, $11, $3F   ; PA7

screen_rows:
    .dw $0400, $0428, $0450, $0478, $04A0, $04C8, $04F0, $0518
    .dw $0540, $0568, $0590, $05B8, $05E0, $0608, $0630, $0658
    .dw $0680, $06A8, $06D0, $06F8, $0720, $0748, $0770, $0798
    .dw $07C0

title:  .db "INPUT: JOYSTICK 2 AND THE KEYBOARD", 0
help:   .db "PRESS KEYS: THEIR CELLS LIGHT UP ABOVE", 0
