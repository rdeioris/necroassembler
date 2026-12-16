; Keyboard: echoes the keys typed, with a flashing cursor, RETURN, the left arrow and scrolling.
; The keyboard is two soft switches: KBD ($C000) holds the last key's ASCII code with bit 7 set
; once a key is pressed, and any access to KBDSTRB ($C010) clears bit 7 again, ready for the
; next key. The program polls KBD, so it sees each key once. The top line shows the last key's
; code in hex; the II+ keyboard sends upper case only.
;
;   necro -t apple2 -o keyboard.bin examples/apple2/keyboard.s

.org $0803

ptr     = $06                   ; the cursor's row
src     = $08                   ; scrolling: the row below
row     = $0A
col     = $0B
key     = $0C

FIRST_ROW = 2                   ; rows 0 and 1 are the title
CURSOR    = $60                 ; a flashing space
SPACE     = $A0
RETURN    = $8D
LEFT      = $88                 ; the left arrow (control-H)

start:
    BIT TXTSET
    BIT LOWSCR

    ; clear the screen
    LDX #23
.clear:
    JSR row_address
    JSR clear_row
    DEX
    BPL .clear

    LDX #0
    LDA #<title
    LDY #>title
    JSR print
    LDX #1
    LDA #<rule
    LDY #>rule
    JSR print

    LDA #FIRST_ROW
    STA row
    LDA #0
    STA col
    JSR show_cursor

.wait_key:
    LDA KBD
    BPL .wait_key               ; bit 7 = 0: no new key
    BIT KBDSTRB                 ; take it: bit 7 of KBD goes back to 0
    STA key
    JSR show_code

    LDA key
    CMP #RETURN
    BEQ .return
    CMP #LEFT
    BEQ .left
    CMP #SPACE
    BCC .wait_key               ; another control key: ignore it
    CMP #$E0
    BCC .printable
    AND #$DF                    ; lower case (not on a II+ keyboard): make it upper case
.printable:
    LDY col
    STA (ptr),Y
    INC col
    LDA col
    CMP #40
    BNE .shown
    JSR new_line
.shown:
    JSR show_cursor
    JMP .wait_key

.return:
    JSR hide_cursor
    JSR new_line
    JSR show_cursor
    JMP .wait_key

.left:
    LDA col
    BEQ .wait_key               ; already at the start of the line
    JSR hide_cursor
    DEC col
    JSR show_cursor
    JMP .wait_key

; Moves to the start of the next row, scrolling the rows below the title up at the bottom.
new_line:
    LDA #0
    STA col
    LDA row
    CMP #23
    BEQ .scroll
    INC row
    JMP set_row
.scroll:
    LDX #FIRST_ROW
.copy_row:
    INX
    JSR row_address             ; the row below...
    LDA ptr
    STA src
    LDA ptr+1
    STA src+1
    DEX
    JSR row_address             ; ...is copied into this one
    LDY #39
.copy:
    LDA (src),Y
    STA (ptr),Y
    DEY
    BPL .copy
    INX
    CPX #23
    BNE .copy_row
    JSR row_address
    JSR clear_row               ; the new bottom row
; ptr = the address of the cursor's row.
set_row:
    LDX row
    JMP row_address

show_cursor:
    JSR set_row
    LDY col
    LDA #CURSOR
    STA (ptr),Y
    RTS

hide_cursor:
    JSR set_row
    LDY col
    LDA #SPACE
    STA (ptr),Y
    RTS

; Writes the key's code in hex at the end of the title line.
show_code:
    LDX #0
    JSR row_address
    LDA key
    LSR
    LSR
    LSR
    LSR
    TAX
    LDA hex_digits,X
    ORA #$80
    LDY #38
    STA (ptr),Y
    LDA key
    AND #$0F
    TAX
    LDA hex_digits,X
    ORA #$80
    INY
    STA (ptr),Y
    JMP set_row

hex_digits:
    .db "0123456789ABCDEF"

; X = text row: ptr = its address (X is kept).
row_address:
    TXA
    ASL
    TAY
    LDA text_rows,Y
    STA ptr
    LDA text_rows+1,Y
    STA ptr+1
    RTS

; Fills the row at ptr with spaces.
clear_row:
    LDY #39
    LDA #SPACE
.loop:
    STA (ptr),Y
    DEY
    BPL .loop
    RTS

; X = text row, A/Y = the string: writes it from column 0 in normal letters.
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

title:  .db "TYPE AWAY (RETURN, LEFT ARROW)   KEY $", 0
rule:   .db "----------------------------------------", 0
