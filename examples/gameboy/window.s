; Window: a fixed status bar with a score over a background scrolling diagonally.
; The window is a second background layer that SCX/SCY do not move: it is drawn from its own
; tile map from the screen position WX/WY to the bottom-right corner. Here the background
; uses the map at $9800 and scrolls, while the window shows the map at $9C00 at line 128.
;
;   necro -t gameboy -o window.gb examples/gameboy/window.s

.org $0000 $7FFF

.goto $100
.cartridge
.cartridge_title "WINDOW"

frame   = $C000
score   = $C001             ; 4 BCD digits, low byte first
seconds = $C003             ; 2 BCD digits
tick    = $C004             ; frames left in this second

T_LIGHT = 1
T_DARK  = 2
T_BLOCK = 3

WINDOW_Y = 128              ; the last 16 lines of the screen

start:
    DI
    LD SP,$E000
    CALL lcd_off

    LD HL,tiles
    LD DE,VRAM + 1*16
    LD BC,tiles_end - tiles
    CALL copy

    ; the font in reverse, for the bar: both bitplanes = the glyph inverted, so white letters
    ; on colour 3
    LD HL,font
    LD DE,VRAM + 32*16
    LD BC,font_end - font
.font:
    LD A,(HL+)
    CPL
    LD (DE),A
    INC DE
    LD (DE),A
    INC DE
    DEC BC
    LD A,B
    OR C
    JR NZ,.font

    ; background map ($9800): a checkerboard of 4x4-tile squares with a few blocks
    LD HL,TMAP0
    LD C,0
.row:
    LD B,0
.col:
    LD A,B
    XOR C
    AND 4
    LD A,T_LIGHT
    JR Z,.put
    LD A,T_DARK
.put:
    LD (HL+),A
    INC B
    LD A,B
    CP 32
    JR NZ,.col
    INC C
    LD A,C
    CP 32
    JR NZ,.row
    LD HL,blocks
    CALL draw_strings

    ; window map ($9C00): its top-left cell is drawn at the window's top-left corner
    LD HL,TMAP1
    LD BC,32*2
    LD D,' '
    CALL fill
    LD HL,bar
    CALL draw_strings

    LD HL,frame
    XOR A
    LD (HL+),A              ; frame
    LD (HL+),A              ; score
    LD (HL+),A
    LD (HL+),A              ; seconds
    LD (HL),60              ; tick

    ; Window position: WY is the first line, WX the left column + 7 (7 = the left edge).
    LD A,WINDOW_Y
    LDH (WY),A
    LD A,7
    LDH (WX),A

    LD A,%11100100
    LDH (BGP),A             ; the window uses the background palette too
    ; LCDC: bit 7 LCD on, 6 window map at $9C00, 5 window on, 4 tiles at $8000,
    ; 3 = 0 background map at $9800, 0 background and window on
    LD A,%11110001
    LDH (LCDC),A

main_loop:
    CALL wait_vblank

    ; scroll the background: right one pixel a frame, down one every other frame
    LD HL,frame
    INC (HL)
    LD A,(HL)
    LDH (SCX),A
    SRL A
    LDH (SCY),A

    ; score + 1 and, every 60 frames, seconds + 1, in BCD (DAA after each addition)
    LD HL,score
    LD A,(HL)
    ADD A,1
    DAA
    LD (HL+),A
    LD A,(HL)
    ADC A,0
    DAA
    LD (HL),A
    LD HL,tick
    DEC (HL)
    JR NZ,.same_second
    LD (HL),60
    LD A,(seconds)
    ADD A,1
    DAA
    LD (seconds),A
.same_second:

    ; draw them in the window map (still in the vertical blank)
    LD DE,TMAP1 + 1*32 + 7
    LD A,(score+1)
    CALL print_bcd
    LD A,(score)
    CALL print_bcd
    LD DE,TMAP1 + 1*32 + 18
    LD A,(seconds)
    CALL print_bcd
    JR main_loop

; Writes the two BCD digits of A at DE.
print_bcd:
    LD B,A
    SWAP A
    AND $0F
    ADD A,'0'
    LD (DE),A
    INC DE
    LD A,B
    AND $0F
    ADD A,'0'
    LD (DE),A
    INC DE
    RET

; Waits for the start of the vertical blank (line 144), once per frame.
wait_vblank:
    LDH A,(LY)
    CP 144
    JR NC,wait_vblank
.draw:
    LDH A,(LY)
    CP 144
    JR C,.draw
    RET

lcd_off:
    LDH A,(LY)
    CP 144
    JR C,lcd_off
    XOR A
    LDH (LCDC),A
    RET

; Copies BC bytes from HL to DE.
copy:
    LD A,(HL+)
    LD (DE),A
    INC DE
    DEC BC
    LD A,B
    OR C
    JR NZ,copy
    RET

; Fills BC bytes at HL with D.
fill:
    LD A,D
    LD (HL+),A
    DEC BC
    LD A,B
    OR C
    JR NZ,fill
    RET

; Draws a list of strings: a map address, then tile numbers ended by 0; address 0 ends it.
draw_strings:
    LD A,(HL+)
    LD E,A
    LD A,(HL+)
    LD D,A
    OR E
    RET Z
.char:
    LD A,(HL+)
    OR A
    JR Z,draw_strings
    LD (DE),A
    INC DE
    JR .char

.macro AT x, y
    .dw TMAP0 + (y)*32 + (x)
.endmacro
.macro WIN x, y
    .dw TMAP1 + (y)*32 + (x)
.endmacro

bar:
    WIN 0, 0
    .db " STATUS BAR: WINDOW ", 0
    WIN 0, 1
    .db " SCORE 0000  TIME 00", 0
    .dw 0

blocks:
    AT 2, 1
    .db T_BLOCK, T_BLOCK, 0
    AT 2, 2
    .db T_BLOCK, T_BLOCK, 0
    AT 13, 9
    .db T_BLOCK, T_BLOCK, 0
    AT 13, 10
    .db T_BLOCK, T_BLOCK, 0
    AT 25, 18
    .db T_BLOCK, T_BLOCK, 0
    AT 25, 19
    .db T_BLOCK, T_BLOCK, 0
    AT 6, 25
    .db T_BLOCK, T_BLOCK, 0
    AT 6, 26
    .db T_BLOCK, T_BLOCK, 0
    .dw 0

; Tiles, one row per line: %bitplane0, %bitplane1 and the colour numbers drawn.
tiles:
tile_light:
    .db %00000000,%00000000   ; ........
    .db %01000010,%00000000   ; .1....1.
    .db %00000000,%00000000   ; ........
    .db %00010000,%00000000   ; ...1....
    .db %00000000,%00000000   ; ........
    .db %01000010,%00000000   ; .1....1.
    .db %00000000,%00000000   ; ........
    .db %00001000,%00000000   ; ....1...
tile_dark:
    .db %00000000,%11111111   ; 22222222
    .db %01000010,%10111101   ; 21222212
    .db %00000000,%11111111   ; 22222222
    .db %00010000,%11101111   ; 22212222
    .db %00000000,%11111111   ; 22222222
    .db %01000010,%10111101   ; 21222212
    .db %00000000,%11111111   ; 22222222
    .db %00001000,%11110111   ; 22221222
tile_block:
    .db %11111111,%11111111   ; 33333333
    .db %11111110,%10000001   ; 31111112
    .db %11111110,%10000001   ; 31111112
    .db %11100110,%10011001   ; 31122112
    .db %11100110,%10011001   ; 31122112
    .db %11111110,%10000001   ; 31111112
    .db %11111110,%10000001   ; 31111112
    .db %10000000,%11111111   ; 32222222
tiles_end:

; 8x8 font, one bit per pixel, for the characters 32 (space) to 90 (Z): tile number = ASCII code
font:
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; space
    .db $10,$10,$10,$10,$10,$00,$10,$00   ; !
    .db $28,$28,$00,$00,$00,$00,$00,$00   ; "
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; #
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; $
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; %
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; &
    .db $10,$10,$20,$00,$00,$00,$00,$00   ; '
    .db $08,$10,$20,$20,$20,$10,$08,$00   ; (
    .db $20,$10,$08,$08,$08,$10,$20,$00   ; )
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; *
    .db $00,$10,$10,$7C,$10,$10,$00,$00   ; +
    .db $00,$00,$00,$00,$30,$10,$20,$00   ; ,
    .db $00,$00,$00,$7C,$00,$00,$00,$00   ; -
    .db $00,$00,$00,$00,$00,$30,$30,$00   ; .
    .db $00,$04,$08,$10,$20,$40,$00,$00   ; /
    .db $38,$44,$4C,$54,$64,$44,$38,$00   ; 0
    .db $10,$30,$10,$10,$10,$10,$38,$00   ; 1
    .db $38,$44,$04,$08,$10,$20,$7C,$00   ; 2
    .db $7C,$08,$10,$08,$04,$44,$38,$00   ; 3
    .db $08,$18,$28,$48,$7C,$08,$08,$00   ; 4
    .db $7C,$40,$78,$04,$04,$44,$38,$00   ; 5
    .db $18,$20,$40,$78,$44,$44,$38,$00   ; 6
    .db $7C,$04,$08,$10,$20,$20,$20,$00   ; 7
    .db $38,$44,$44,$38,$44,$44,$38,$00   ; 8
    .db $38,$44,$44,$3C,$04,$08,$30,$00   ; 9
    .db $00,$30,$30,$00,$30,$30,$00,$00   ; :
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; ;
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; <
    .db $00,$00,$7C,$00,$7C,$00,$00,$00   ; =
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; >
    .db $38,$44,$04,$08,$10,$00,$10,$00   ; ?
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; @
    .db $38,$44,$44,$7C,$44,$44,$44,$00   ; A
    .db $78,$44,$44,$78,$44,$44,$78,$00   ; B
    .db $38,$44,$40,$40,$40,$44,$38,$00   ; C
    .db $78,$44,$44,$44,$44,$44,$78,$00   ; D
    .db $7C,$40,$40,$78,$40,$40,$7C,$00   ; E
    .db $7C,$40,$40,$78,$40,$40,$40,$00   ; F
    .db $38,$44,$40,$5C,$44,$44,$3C,$00   ; G
    .db $44,$44,$44,$7C,$44,$44,$44,$00   ; H
    .db $38,$10,$10,$10,$10,$10,$38,$00   ; I
    .db $1C,$08,$08,$08,$08,$48,$30,$00   ; J
    .db $44,$48,$50,$60,$50,$48,$44,$00   ; K
    .db $40,$40,$40,$40,$40,$40,$7C,$00   ; L
    .db $44,$6C,$54,$54,$44,$44,$44,$00   ; M
    .db $44,$44,$64,$54,$4C,$44,$44,$00   ; N
    .db $38,$44,$44,$44,$44,$44,$38,$00   ; O
    .db $78,$44,$44,$78,$40,$40,$40,$00   ; P
    .db $38,$44,$44,$44,$54,$48,$34,$00   ; Q
    .db $78,$44,$44,$78,$50,$48,$44,$00   ; R
    .db $3C,$40,$40,$38,$04,$04,$78,$00   ; S
    .db $7C,$10,$10,$10,$10,$10,$10,$00   ; T
    .db $44,$44,$44,$44,$44,$44,$38,$00   ; U
    .db $44,$44,$44,$44,$44,$28,$10,$00   ; V
    .db $44,$44,$44,$54,$54,$54,$28,$00   ; W
    .db $44,$44,$28,$10,$28,$44,$44,$00   ; X
    .db $44,$44,$28,$10,$10,$10,$10,$00   ; Y
    .db $7C,$04,$08,$10,$20,$40,$7C,$00   ; Z
font_end:
