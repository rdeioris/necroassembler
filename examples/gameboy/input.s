; Input: the eight buttons light up while held, and the D-pad moves a ball.
; The joypad is read through P1 ($FF00) as two groups of four: write a 0 to bit 4 to select
; the D-pad or to bit 5 to select A, B, Select and Start, then read bits 3-0 (0 = pressed).
; Each label is drawn with a normal or an inverted copy of the font, chosen every frame.
;
;   necro -t gameboy -o input.gb examples/gameboy/input.s

.org $0000 $7FFF

.goto $100
.cartridge
.cartridge_title "INPUT"

joy    = $C000              ; buttons held: bit 7 Down, 6 Up, 5 Left, 4 Right, 3 Start,
                            ; 2 Select, 1 B, 0 A (1 = pressed)
ball_x = $C001              ; OAM coordinates: X + 8, Y + 16
ball_y = $C002

LIT    = 128                ; the inverted font is 128 tiles after the normal one
T_BALL = 1

start:
    DI
    LD SP,$E000
    CALL lcd_off

    LD HL,ball_tile
    LD DE,VRAM + T_BALL*16
    LD BC,16
    CALL copy

    ; Two copies of the 1-bit font. Normal, at tile 32-90: bitplane 0 empty and bitplane 1 =
    ; the glyph, so the letters have colour 2 (dark grey) on colour 0. Lit, at tile 160-218:
    ; both bitplanes = the glyph inverted, so white letters on colour 3 (black).
    LD HL,font
    LD DE,VRAM + 32*16
    LD BC,font_end - font
.normal:
    XOR A
    LD (DE),A
    INC DE
    LD A,(HL+)
    LD (DE),A
    INC DE
    DEC BC
    LD A,B
    OR C
    JR NZ,.normal
    LD HL,font
    LD DE,VRAM + (32+LIT)*16
    LD BC,font_end - font
.lit:
    LD A,(HL+)
    CPL
    LD (DE),A
    INC DE
    LD (DE),A
    INC DE
    DEC BC
    LD A,B
    OR C
    JR NZ,.lit

    ; clear the map and OAM, draw the fixed text and the labels (unlit)
    LD HL,TMAP0
    LD BC,32*32
    LD D,' '
    CALL fill
    LD HL,OAM
    LD BC,160
    LD D,0
    CALL fill
    LD HL,texts
    CALL draw_strings
    XOR A
    LD (joy),A
    CALL draw_buttons

    ; the ball, centred low on the screen
    LD A,8 + 76
    LD (ball_x),A
    LD A,16 + 132
    LD (ball_y),A

    LD A,%11100100
    LDH (BGP),A
    LDH (OBP0),A
    LD A,%10010011          ; LCD on, tiles at $8000, objects on, background on
    LDH (LCDC),A

main_loop:
    CALL read_joypad

    ; D-pad: move the ball one pixel a frame, keeping it on screen
    LD A,(joy)
    LD B,A
    LD HL,ball_x
    BIT 4,B                 ; Right
    JR Z,.no_right
    LD A,(HL)
    CP 8 + 152
    JR NC,.no_right
    INC (HL)
.no_right:
    BIT 5,B                 ; Left
    JR Z,.no_left
    LD A,(HL)
    CP 8 + 1
    JR C,.no_left
    DEC (HL)
.no_left:
    INC HL                  ; ball_y
    BIT 6,B                 ; Up
    JR Z,.no_up
    LD A,(HL)
    CP 16 + 1
    JR C,.no_up
    DEC (HL)
.no_up:
    BIT 7,B                 ; Down
    JR Z,.no_down
    LD A,(HL)
    CP 16 + 136
    JR NC,.no_down
    INC (HL)
.no_down:

    ; Everything below touches OAM and the map: only in the vertical blank (about 1100
    ; machine cycles, enough for the 4 bytes of the ball and the 44 label tiles).
    CALL wait_vblank
    LD HL,OAM
    LD A,(ball_y)
    LD (HL+),A
    LD A,(ball_x)
    LD (HL+),A
    LD A,T_BALL
    LD (HL+),A
    XOR A                   ; attributes: OBP0, no flip
    LD (HL),A
    CALL draw_buttons
    JR main_loop

; Reads the eight buttons into joy (1 = pressed).
read_joypad:
    LD A,%00100000          ; bit 4 = 0: select the D-pad
    LDH (P1),A
    LDH A,(P1)              ; read twice: the lines take a few cycles to settle
    LDH A,(P1)
    CPL                     ; 0 = pressed, so invert
    AND $0F
    SWAP A                  ; D-pad to bits 7-4
    LD B,A
    LD A,%00010000          ; bit 5 = 0: select A, B, Select, Start
    LDH (P1),A
    LDH A,(P1)              ; this group needs a few more reads to settle
    LDH A,(P1)
    LDH A,(P1)
    LDH A,(P1)
    LDH A,(P1)
    LDH A,(P1)
    CPL
    AND $0F
    OR B
    LD (joy),A
    LD A,%00110000          ; deselect both groups
    LDH (P1),A
    RET

; Draws each label from the normal font, or the lit one when its button is held.
draw_buttons:
    LD HL,buttons
.next:
    LD A,(HL+)              ; the button's bit in joy
    OR A
    RET Z                   ; 0: end of the table
    LD C,A
    LD A,(HL+)              ; where on the map
    LD E,A
    LD A,(HL+)
    LD D,A
    LD A,(joy)
    AND C
    JR Z,.unlit
    LD A,LIT
.unlit:
    LD C,A                  ; C = 0 or LIT, added to every tile number
.char:
    LD A,(HL+)
    OR A
    JR Z,.next
    ADD A,C
    LD (DE),A
    INC DE
    JR .char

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

texts:
    AT 7, 1
    .db "INPUT", 0
    AT 2, 15
    .db "D-PAD MOVES BALL", 0
    .dw 0

; per button: its bit in joy, the map address, the label
buttons:
    .db %01000000
    AT 4, 4
    .db " UP ", 0
    .db %00100000
    AT 0, 6
    .db " LEFT ", 0
    .db %00010000
    AT 6, 6
    .db " RIGHT ", 0
    .db %10000000
    AT 3, 8
    .db " DOWN ", 0
    .db %00000010
    AT 13, 7
    .db " B ", 0
    .db %00000001
    AT 16, 5
    .db " A ", 0
    .db %00000100
    AT 1, 11
    .db " SELECT ", 0
    .db %00001000
    AT 11, 11
    .db " START ", 0
    .db 0

ball_tile:
    .db %00111100,%00111100   ; ..3333..
    .db %01101110,%01010010   ; .312113.
    .db %11011111,%10100001   ; 31211113
    .db %11111111,%10000001   ; 31111113
    .db %11111111,%10000001   ; 31111113
    .db %11111101,%10000011   ; 31111123
    .db %01110010,%01001110   ; .311223.
    .db %00111100,%00111100   ; ..3333..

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
