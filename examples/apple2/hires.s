; Hi-res: bands and slanted lines in the six colours that come from the dots' positions.
; Hi-res page 1 is $2000-$3FFF: 192 lines of 40 bytes, each byte 7 dots (bit 0 leftmost) and a
; palette bit (bit 7). The colours are NTSC artifacts: a lone dot on an even column is violet,
; on an odd column green; with the palette bit set they are blue and orange instead. Two dots
; side by side are white. Lines are interleaved like the text rows, in three levels: line y is
; at $2000 + (y mod 8) * $400 + (y / 8 mod 8) * $80 + (y / 64) * $28.
;
;   necro -t apple2 -o hires.bin examples/apple2/hires.s

.org $0803

ptr     = $06                   ; the current line's address
src     = $08
even    = $0A                   ; the band's bytes for even and odd columns
odd     = $0B
lines   = $0C                   ; lines left in the band
line    = $0D
px      = $0E                   ; plot: x (0-255), y, palette ($00 or $80)
py      = $0F
pal     = $10
count   = $11
step    = $12

start:
    BIT TXTCLR
    BIT HIRES
    BIT MIXSET                  ; the last 4 text rows under 160 lines of graphics
    BIT LOWSCR

    ; clear page 1
    LDA #0
    STA ptr
    TAY
    LDX #$20
.clear_page:
    STX ptr+1
.clear:
    STA (ptr),Y
    INY
    BNE .clear
    INX
    CPX #$40
    BNE .clear_page

    ; the captions, in text rows 20-23 (the text page shows through in mixed mode)
    LDX #20
.text_row:
    JSR text_address            ; (it leaves X alone)
    LDY #39
    LDA #$A0
.space:
    STA (ptr),Y
    DEY
    BPL .space
    INX
    CPX #24
    BNE .text_row
    LDX #21
    LDA #<caption
    LDY #>caption
    JSR print
    LDX #23
    LDA #<names
    LDY #>names
    JSR print

    ; ---- five bands of 16 lines, one per colour
    LDX #0
.band:
    TXA
    PHA
    LDA band_even,X
    STA even
    LDA band_odd,X
    STA odd
    LDA band_top,X
    STA line
    LDA #16
    STA lines
.band_line:
    LDY line
    JSR line_address
    LDY #2                      ; columns 2-37
.band_byte:
    LDA even
    STA (ptr),Y
    INY
    LDA odd
    STA (ptr),Y
    INY
    CPY #38
    BNE .band_byte
    INC line
    DEC lines
    BNE .band_line
    PLA
    TAX
    INX
    CPX #5
    BNE .band

    ; ---- four slanted lines of single dots, two columns apart: even columns, then odd, each
    ; without and then with the palette bit
    LDX #0
.slant:
    LDA slant_x,X
    STA px
    LDA slant_pal,X
    STA pal
    LDA #128
    STA py
    LDA #24
    STA count
    STX step
.dot:
    JSR plot
    INC px
    INC px
    INC py
    DEC count
    BNE .dot
    LDX step
    INX
    CPX #4
    BNE .slant

.done:
    JMP .done

; Y = line (0-191): ptr = its address in page 1.
;   high byte: $20 + (y mod 8) * 4 + (y / 16 mod 4)    low byte: (y / 8 mod 2) * $80 + (y / 64) * $28
line_address:
    TYA
    AND #7
    ASL
    ASL
    STA ptr+1
    TYA
    LSR
    LSR
    LSR
    LSR
    AND #3
    ORA ptr+1
    ORA #$20
    STA ptr+1
    TYA
    AND #8
    ASL
    ASL
    ASL
    ASL                         ; bit 3 of y to bit 7
    STA ptr
    TYA
    ROL
    ROL
    ROL
    AND #3                      ; y / 64, through the carry
    TAX
    LDA ptr
    CLC
    ADC times_28,X
    STA ptr
    RTS

times_28:
    .db $00, $28, $50

; Sets the dot at px, py with palette bit pal. The byte is x / 7, the bit x mod 7.
plot:
    LDY py
    JSR line_address
    LDA px
    LDY #0
.div:
    CMP #7
    BCC .divided
    SBC #7                      ; C = 1
    INY
    BNE .div                    ; always
.divided:
    TAX
    LDA (ptr),Y
    ORA dot_bits,X
    AND #$7F
    ORA pal
    STA (ptr),Y
    RTS

dot_bits:
    .db $01, $02, $04, $08, $10, $20, $40

; X = text row: ptr = its address.
text_address:
    TXA
    ASL
    TAY
    LDA text_rows,Y
    STA ptr
    LDA text_rows+1,Y
    STA ptr+1
    RTS

; X = text row, A/Y = the string: writes it from column 0.
print:
    STA src
    STY src+1
    JSR text_address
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

;              violet green blue orange white
band_even:  .db $55,   $2A,  $D5, $AA,   $7F
band_odd:   .db $2A,   $55,  $AA, $D5,   $7F
band_top:   .db 4,     28,   52,  76,    100

;              violet green blue orange
slant_x:    .db 16,    67,   118, 169
slant_pal:  .db $00,   $00,  $80, $80

caption:    .db "  HI-RES: 280X192 DOTS, ARTIFACT COLOUR", 0
names:      .db " VIOLET  GREEN  BLUE  ORANGE  WHITE", 0
