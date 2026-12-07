; Scroll: the 256x256 background scrolling smoothly sideways while it bobs up and down.
; The screen is a 160x144 window into a 32x32-tile (256x256 pixel) background map; SCX and SCY
; say which background pixel is at the top-left corner, and the map wraps around at the edges.
; Changing them once a frame, in the vertical blank, scrolls the whole picture.
;
;   necro -t gameboy -o scroll.gb examples/gameboy/scroll.s

.org $0000 $7FFF

.goto $100
.cartridge
.cartridge_title "SCROLL"

frame = $C000               ; frame counter (work RAM)

T_LIGHT = 1
T_DARK  = 2
T_BLOCK = 3

start:
    DI
    LD SP,$E000
    CALL lcd_off

    LD HL,tiles
    LD DE,VRAM + 1*16
    LD BC,tiles_end - tiles
    CALL copy

    ; font at tile 32-90, colour 3
    LD HL,font
    LD DE,VRAM + 32*16
    LD BC,font_end - font
.font:
    LD A,(HL+)
    LD (DE),A
    INC DE
    LD (DE),A
    INC DE
    DEC BC
    LD A,B
    OR C
    JR NZ,.font

    ; Fill the whole 32x32 map (not only the visible 20x18): as it scrolls, every cell
    ; comes into view. A checkerboard of 4x4-tile squares: light where bit 2 of x XOR y is 0.
    LD HL,TMAP0
    LD C,0                  ; C = row
.row:
    LD B,0                  ; B = column
.col:
    LD A,B
    XOR C
    AND 4
    LD A,T_LIGHT            ; (LD does not change the flags)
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

    ; text and blocks on top
    LD HL,labels
    CALL draw_strings

    XOR A
    LD (frame),A
    LD A,%11100100
    LDH (BGP),A
    LD A,%10010001          ; LCD on, tiles at $8000, map at $9800, background on
    LDH (LCDC),A

main_loop:
    CALL wait_vblank

    ; SCX/SCY are read by the LCD as it draws each line, so they are changed in the vertical
    ; blank to move the whole frame at once (changing them mid-frame bends the picture: see
    ; raster.s).
    LD HL,frame
    INC (HL)
    LD A,(HL)
    LDH (SCX),A             ; one pixel to the right a frame: 256 pixels in 4.3 seconds
    ; SCY = 64 + a sine wave between 0 and 63, one cycle every 128 frames
    SRL A
    AND 63
    LD E,A
    LD D,0
    LD HL,sine
    ADD HL,DE
    LD A,(HL)
    ADD A,64
    LDH (SCY),A
    JR main_loop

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

labels:
    AT 2, 2
    .db "NECROASSEMBLER", 0
    AT 9, 10
    .db " SCX SCROLLS X ", 0
    AT 1, 18
    .db " SCY SCROLLS Y ", 0
    AT 14, 26
    .db " THE MAP WRAPS ", 0
    AT 20, 5
    .db T_BLOCK, T_BLOCK, 0
    AT 20, 6
    .db T_BLOCK, T_BLOCK, 0
    AT 5, 13
    .db T_BLOCK, T_BLOCK, 0
    AT 5, 14
    .db T_BLOCK, T_BLOCK, 0
    AT 26, 21
    .db T_BLOCK, T_BLOCK, 0
    AT 26, 22
    .db T_BLOCK, T_BLOCK, 0
    AT 10, 29
    .db T_BLOCK, T_BLOCK, 0
    AT 10, 30
    .db T_BLOCK, T_BLOCK, 0
    .dw 0

; 64 steps of a sine wave, 0-63
sine:
    .db 32, 35, 38, 41, 44, 47, 50, 52, 55, 57, 59, 60, 62, 63, 63, 63
    .db 63, 63, 63, 63, 62, 60, 59, 57, 55, 52, 50, 47, 44, 41, 38, 35
    .db 32, 29, 26, 23, 20, 17, 14, 12, 9, 7, 5, 4, 2, 1, 1, 0
    .db 0, 0, 1, 1, 2, 4, 5, 7, 9, 12, 14, 17, 20, 23, 26, 29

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
