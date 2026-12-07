; Raster: SCX changed on every line makes the picture wave, and BGP changes at line 96 for a water band.
; The LCD reads the scroll registers and the palette while it draws each line, so changing them
; between lines bends the picture. The LCD STAT interrupt is enabled for the horizontal blank
; (mode 0), which comes at the end of every visible line: its handler sets SCX for the next
; line from a sine table and, from line 96 down, a darker palette with a wider, faster wave.
;
;   necro -t gameboy -o raster.gb examples/gameboy/raster.s

.org $0000 $7FFF

.goto $40
    JP vblank_handler       ; bit 0: vertical blank
.goto $48
    JP stat_handler         ; bit 1: LCD STAT (here: every horizontal blank)

.goto $100
.cartridge
.cartridge_title "RASTER"

phase = $FF80               ; the wave's phase, in high RAM so LDH reaches it fast

WATER_LINE = 96             ; first line of the water band (tile row 12)
PAL_SKY    = %11100100      ; 0 white, 1 light, 2 dark, 3 black
PAL_WATER  = %00011110      ; 0 dark, 1 black, 2 light, 3 white

T_LIGHT = 1
T_DARK  = 2
T_WATER = 4                 ; (tile 3 is the block of the checker tiles, unused here)

start:
    DI
    LD SP,$E000
    CALL lcd_off

    LD HL,tiles
    LD DE,VRAM + 1*16
    LD BC,tiles_end - tiles
    CALL copy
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

    ; map: a checkerboard of 2x2-tile squares above, water below (the whole 32 columns,
    ; since the wave shows up to 32 pixels of the map past the right edge)
    LD HL,TMAP0
    LD C,0                  ; row
.row:
    LD B,0                  ; column
.col:
    LD A,C
    CP WATER_LINE / 8
    LD A,T_WATER
    JR NC,.put
    LD A,B
    XOR C
    AND 2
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
    LD HL,texts
    CALL draw_strings

    XOR A
    LDH (phase),A
    LDH (SCY),A
    LD A,PAL_SKY
    LDH (BGP),A

    ; STAT bit 3: request the STAT interrupt when the LCD enters mode 0 (horizontal blank),
    ; once on each of lines 0-143.
    LD A,%00001000
    LDH (STAT),A
    LD A,%00000011          ; IE: vertical blank and LCD STAT
    LDH (IE),A
    XOR A
    LDH (IF),A
    LD A,%10010001          ; LCD on, tiles at $8000, map at $9800, background on
    LDH (LCDC),A
    EI

main_loop:
    HALT                    ; all the work is in the handlers
    NOP
    JR main_loop

; End of a visible line: set SCX (and BGP) for the line about to be drawn. This must be
; quick: the horizontal blank and the next line's OAM scan last about 70 machine cycles.
stat_handler:
    PUSH AF
    PUSH HL
    LDH A,(LY)              ; the line just drawn...
    INC A                   ; ...so the next one is LY + 1
    CP WATER_LINE
    JR NC,.water
    ; above the water: index = line / 2 + phase, a slow, gentle wave of 16 pixels
    SRL A
    LD L,A
    LDH A,(phase)
    ADD A,L
    AND 63
    LD L,A
    LD H,>wave              ; the table is page-aligned: H = page, L = index
    LD A,(HL)
    SRL A                   ; half the amplitude: 0-15
    LDH (SCX),A
    POP HL
    POP AF
    RETI
.water:
    ; water: index = 2 x line - 2 x phase (tighter, the other way), the full 32 pixels
    ADD A,A
    LD L,A
    LDH A,(phase)
    ADD A,A
    CPL
    INC A
    ADD A,L
    AND 63
    LD L,A
    LD H,>wave
    LD A,(HL)
    LDH (SCX),A
    LD A,PAL_WATER
    LDH (BGP),A
    POP HL
    POP AF
    RETI

; Vertical blank: advance the wave and prepare line 0, which has no horizontal blank before it.
vblank_handler:
    PUSH AF
    PUSH HL
    LDH A,(phase)
    INC A
    LDH (phase),A
    AND 63
    LD L,A
    LD H,>wave
    LD A,(HL)
    SRL A
    LDH (SCX),A
    LD A,PAL_SKY
    LDH (BGP),A
    POP HL
    POP AF
    RETI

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

texts:
    AT 2, 1
    .db " RASTER EFFECTS ", 0
    AT 2, 4
    .db " SCX SET IN EACH ", 0
    AT 2, 5
    .db " HORIZONTAL BLANK ", 0
    AT 2, 8
    .db " BGP SWAPPED AT ", 0
    AT 2, 9
    .db " LINE 96: WATER ", 0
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
water_tile:
    .db %00000000,%00000000   ; ........
    .db %00111000,%00000000   ; ..111...
    .db %01000100,%00000000   ; .1...1..
    .db %10000011,%00000000   ; 1.....11
    .db %00000000,%00000000   ; ........
    .db %00000100,%00000000   ; .....1..
    .db %00000000,%00000000   ; ........
    .db %01000000,%00000000   ; .1......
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

; 64 steps of a sine wave, 0-31, aligned to a page so that its high byte is the same for all
.align 256
wave:
    .db 16, 18, 19, 21, 22, 24, 25, 26, 27, 28, 29, 30, 31, 31, 31, 31
    .db 31, 31, 31, 31, 31, 30, 29, 28, 27, 26, 25, 24, 22, 21, 19, 18
    .db 16, 14, 13, 11, 10, 8, 7, 6, 5, 4, 3, 2, 1, 1, 0, 0
    .db 0, 0, 0, 1, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 13, 14
