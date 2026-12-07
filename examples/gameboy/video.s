; Video: a title screen built from background tiles, a tile map and the BGP palette.
; Tiles (8x8 pixels, 2 bits per pixel) are copied into video RAM at $8000, the 32x32 tile map
; at $9800 says which tile goes in each cell, and BGP turns the four colour numbers into the
; four shades of grey (green on a DMG screen). Text is a 1-bit font expanded to tiles.
;
;   necro -t gameboy -o video.gb examples/gameboy/video.s

.org $0000 $7FFF            ; a 32 KiB cartridge without a bank controller

.goto $100
.cartridge                  ; entry point, Nintendo logo, header and checksums
.cartridge_title "VIDEO"
                            ; the program starts right after the header, at $0150
start:
    DI                      ; no interrupts in this program
    LD SP,$E000             ; the stack at the top of work RAM

    ; Video RAM can only be written freely with the LCD off (or in the blanking periods), so
    ; switch it off first. It must only be turned off in the vertical blank (lines 144-153).
    CALL lcd_off

    ; --- tiles: graphics at tile 1-9, the font at tile 32-90 ---------------------------------
    ; Tile n is at $8000 + n*16. Each row is 2 bytes: the first holds bit 0 of the eight
    ; pixels' colour numbers, the second bit 1 (leftmost pixel in bit 7).
    LD HL,graphics
    LD DE,VRAM + 1*16
    LD BC,graphics_end - graphics
    CALL copy

    ; The font has 1 bit per pixel; writing each byte to both bitplanes gives colour 3.
    LD HL,font
    LD DE,VRAM + 32*16
    LD BC,font_end - font
.font:
    LD A,(HL+)
    LD (DE),A               ; bitplane 0
    INC DE
    LD (DE),A               ; bitplane 1
    INC DE
    DEC BC
    LD A,B
    OR C
    JR NZ,.font

    ; --- tile map ---------------------------------------------------------------------------
    ; The map is 32x32 cells, but only 20x18 are on screen (160x144 pixels) with SCX = SCY = 0.
    LD HL,TMAP0
    LD BC,32*32
    LD A,' '                ; tile 32 is the space of the font: blank
    CALL fill

    ; the frame: the top and bottom rows, then the left and right columns
    LD HL,TMAP0
    LD B,20
    CALL border_row
    LD HL,TMAP0 + 17*32
    LD B,20
    CALL border_row
    LD HL,TMAP0
    LD DE,32 - 19           ; from column 19 to column 0 of the next row
    LD B,18
.sides:
    LD A,T_BORDER
    LD (HL),A               ; column 0
    PUSH DE
    LD DE,19
    ADD HL,DE
    POP DE
    LD (HL),A               ; column 19
    ADD HL,DE
    DEC B
    JR NZ,.sides

    ; the text, the picture and the shade swatches
    LD HL,screen
    CALL draw_strings

    ; --- palette and LCD on -----------------------------------------------------------------
    ; BGP: two bits per colour number, colour 3 in bits 7-6 ... colour 0 in bits 1-0;
    ; %11 10 01 00 = $E4 maps 0 white, 1 light grey, 2 dark grey, 3 black.
    LD A,%11100100
    LDH (BGP),A
    XOR A
    LDH (SCX),A             ; the top-left corner of the map at the top-left of the screen
    LDH (SCY),A
    ; LCDC: bit 7 LCD on, bit 4 tiles from $8000 (unsigned numbers), bit 3 = 0 map at $9800,
    ; bit 0 background on
    LD A,%10010001
    LDH (LCDC),A

forever:
    JR forever              ; the picture stays on screen with nothing more to do

; Waits for the vertical blank and turns the LCD off.
lcd_off:
    LDH A,(LY)
    CP 144
    JR C,lcd_off            ; LY < 144: still drawing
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

; Fills BC bytes at HL with A.
fill:
    LD D,A
.loop:
    LD A,D
    LD (HL+),A
    DEC BC
    LD A,B
    OR C
    JR NZ,.loop
    RET

; Writes B border tiles from HL.
border_row:
    LD A,T_BORDER
.loop:
    LD (HL+),A
    DEC B
    JR NZ,.loop
    RET

; Draws a list of strings: each entry is a map address and the tile numbers, ended by 0;
; an address of 0 ends the list. With the font at tile 32-90, a character is its own tile.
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

; map address of column x, row y
.macro AT x, y
    .dw TMAP0 + (y)*32 + (x)
.endmacro

T_BORDER = 1
T_SHADE  = 2                ; tiles 2-5: solid colour 0, 1, 2, 3
T_SKULL  = 6                ; tiles 6-9: a 16x16 picture, top-left, top-right, bottom-left, bottom-right

screen:
    AT 3, 2
    .db "NECROASSEMBLER", 0
    AT 4, 4
    .db "GAME BOY VIDEO", 0
    AT 9, 7
    .db T_SKULL, T_SKULL+1, 0
    AT 9, 8
    .db T_SKULL+2, T_SKULL+3, 0
    AT 2, 11
    .db "TILES + MAP + BGP", 0
    AT 3, 14
    .db "SHADES", 0
    AT 10, 13
    .db T_SHADE, T_SHADE, T_SHADE+1, T_SHADE+1, T_SHADE+2, T_SHADE+2, T_SHADE+3, T_SHADE+3, 0
    AT 10, 14
    .db T_SHADE, T_SHADE, T_SHADE+1, T_SHADE+1, T_SHADE+2, T_SHADE+2, T_SHADE+3, T_SHADE+3, 0
    AT 10, 15
    .db "0 1 2 3", 0
    .dw 0

; The graphics, one row per line: %bitplane0, %bitplane1 and the colour numbers drawn.
graphics:
border_tile:
    .db %11111111,%00000001   ; 11111113
    .db %10000001,%01111111   ; 12222223
    .db %10111101,%01000011   ; 12111123
    .db %10111101,%01011011   ; 12133123
    .db %10111101,%01011011   ; 12133123
    .db %10111101,%01000011   ; 12111123
    .db %10000001,%01111111   ; 12222223
    .db %11111111,%01111111   ; 13333333
; four solid tiles, one per colour number: colour 1 has only bitplane 0 set, 2 only bitplane 1
shade_tiles:
    .repeat 8
    .db %00000000,%00000000
    .endrepeat
    .repeat 8
    .db %11111111,%00000000
    .endrepeat
    .repeat 8
    .db %00000000,%11111111
    .endrepeat
    .repeat 8
    .db %11111111,%11111111
    .endrepeat
skull_tl:
    .db %00000111,%00000111   ; .....333
    .db %00011111,%00011000   ; ...33111
    .db %00111111,%00100000   ; ..311111
    .db %01111111,%01000000   ; .3111111
    .db %01111111,%01000000   ; .3111111
    .db %11111111,%10000000   ; 31111111
    .db %11111111,%10111100   ; 31333311
    .db %11111111,%10111100   ; 31333311
skull_tr:
    .db %11100000,%11100000   ; 333.....
    .db %11111000,%00011000   ; 11133...
    .db %11110100,%00001100   ; 111123..
    .db %11111010,%00000110   ; 1111123.
    .db %11111010,%00000110   ; 1111123.
    .db %11111001,%00000111   ; 11111223
    .db %11111101,%01111011   ; 13333123
    .db %11111101,%01111011   ; 13333123
skull_bl:
    .db %11111111,%10111100   ; 31333311
    .db %01111111,%01000001   ; .3111113
    .db %00111111,%00100001   ; ..311113
    .db %00011111,%00010000   ; ...31111
    .db %00011111,%00010101   ; ...31313
    .db %00011111,%00010101   ; ...31313
    .db %00001111,%00001111   ; ....3333
    .db %00000000,%00000000   ; ........
skull_br:
    .db %11111101,%01111011   ; 13333123
    .db %11111010,%00000110   ; 1111123.
    .db %11110100,%11001100   ; 331123..
    .db %11101000,%00011000   ; 11123...
    .db %11101000,%01011000   ; 13123...
    .db %11101000,%01011000   ; 13123...
    .db %11110000,%11110000   ; 3333....
    .db %00000000,%00000000   ; ........
graphics_end:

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
