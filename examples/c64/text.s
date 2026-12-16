; Text: the 40x25 screen, its colour RAM, the whole character set and a line of moving colours.
; In text mode the VIC-II reads one screen code per character from the screen RAM ($0400-$07E7)
; and its colour from the colour RAM ($D800-$DBE7, 4 bits each). Screen codes are not PETSCII:
; @, A-Z and [ ] are $00-$1F, space to ? are $20-$3F, and +$80 is the same in reverse video.
; The program writes the memory itself (no KERNAL routine), then moves the colours once a frame,
; waiting for the raster to reach the bottom border.
;
;   necro -t c64 -o text.prg examples/c64/text.s

.org $0801
.basic_sys                      ; 10 SYS 2061: RUN starts the code below

ptr     = $FB                   ; screen RAM pointer
cptr    = $FD                   ; colour RAM pointer
src     = $22                   ; string pointer
colour  = $02
phase   = $03
row     = $04
col     = $05
index   = $06

SCREEN  = $0400
COLRAM  = $D800
RAINBOW_ROW = 5

start:
    LDA #0
    STA EXTCOL                  ; black border
    LDA #11
    STA BGCOL0                  ; dark grey background
    LDA #$14
    STA VMCSB                   ; screen at $0400, upper case characters at $1000

    ; clear the 1000 characters: 4 x 250
    LDX #0
.clear:
    LDA #$20                    ; space
    STA SCREEN,X
    STA SCREEN+250,X
    STA SCREEN+500,X
    STA SCREEN+750,X
    LDA #1                      ; white
    STA COLRAM,X
    STA COLRAM+250,X
    STA COLRAM+500,X
    STA COLRAM+750,X
    INX
    CPX #250
    BNE .clear

    ; the strings: row, column, colour, address; row $FF ends the list
    LDX #0
.string:
    LDA strings,X
    BMI .strings_done
    STA row
    LDA strings+1,X
    STA col
    LDA strings+2,X
    STA colour
    LDA strings+3,X
    STA src
    LDA strings+4,X
    STA src+1
    STX index
    JSR print
    LDA index
    CLC
    ADC #5
    TAX
    BNE .string                 ; always
.strings_done:

    ; the 256 characters, 32 a row from row 10, column 4, a colour per row
    LDX #0                      ; the character
.charset:
    TXA
    LSR
    LSR
    LSR
    LSR
    LSR                         ; its row, 0-7
    PHA
    CLC
    ADC #10
    STA row
    LDA #4
    STA col
    JSR locate
    PLA
    TAY
    LDA row_colours,Y
    STA colour
    TXA
    AND #31
    TAY                         ; its column
    TXA
    STA (ptr),Y
    LDA colour
    STA (cptr),Y
    INX
    BNE .charset

    ; ---- every frame: the rainbow row's colours move one character to the left
.frame:
    LDA #250
.wait:
    CMP RASTER                  ; line 250 is in the bottom border
    BNE .wait
    INC phase
    LDA #RAINBOW_ROW
    STA row
    LDA #0
    STA col
    JSR locate
    LDY #39
.rainbow:
    TYA
    CLC
    ADC phase
    LSR                         ; two characters per colour
    AND #15
    TAX
    LDA rainbow,X
    STA (cptr),Y
    DEY
    BPL .rainbow
    JMP .frame

; ptr, cptr = the screen and colour RAM addresses of row, col.
locate:
    LDA row
    ASL
    TAY
    LDA screen_rows,Y
    CLC
    ADC col
    STA ptr
    STA cptr
    LDA screen_rows+1,Y
    ADC #0
    STA ptr+1
    CLC
    ADC #>(COLRAM - SCREEN)     ; colour RAM is $D400 above the screen
    STA cptr+1
    RTS

; Writes the string at src (ASCII, ending in 0) at row, col, in colour.
print:
    JSR locate
    LDY #0
.char:
    LDA (src),Y
    BEQ .end
    CMP #$40
    BCC .same                   ; $20-$3F: the screen code is the ASCII code
    AND #$3F                    ; @ and A-Z ($40-$5A) are $00-$1A
.same:
    STA (ptr),Y
    LDA colour
    STA (cptr),Y
    INY
    BNE .char
.end:
    RTS

screen_rows:
    .dw $0400, $0428, $0450, $0478, $04A0, $04C8, $04F0, $0518
    .dw $0540, $0568, $0590, $05B8, $05E0, $0608, $0630, $0658
    .dw $0680, $06A8, $06D0, $06F8, $0720, $0748, $0770, $0798
    .dw $07C0

; 16 colours in a smooth order for the moving row
rainbow:
    .db 2, 8, 7, 13, 5, 3, 14, 4, 10, 15, 1, 15, 12, 11, 12, 15

row_colours:
    .db 7, 13, 3, 14, 10, 15, 1, 12

strings:
    .db 1, 4, 1
    .dw title
    .db 3, 4, 15
    .dw subtitle
    .db RAINBOW_ROW, 0, 1
    .dw rainbow_text
    .db 8, 1, 12
    .dw charset_text
    .db 20, 2, 3
    .dw screen_text
    .db 22, 2, 3
    .dw colour_text
    .db $FF

title:          .db "COMMODORE 64 TEXT MODE: 40 X 25", 0
subtitle:       .db "A SCREEN CODE AND A COLOUR EACH", 0
rainbow_text:   .db "** EVERY CHARACTER HAS ITS OWN COLOUR **", 0
charset_text:   .db "THE 256 SCREEN CODES, 128-255 REVERSED", 0
screen_text:    .db "SCREEN RAM $0400-$07E7, 1 BYTE EACH", 0
colour_text:    .db "COLOUR RAM $D800-$DBE7, 4 BITS EACH", 0
