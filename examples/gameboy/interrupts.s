; Interrupts: a vertical blank handler counts frames and moves a ball, a line interrupt splits the palette.
; The vertical blank interrupt ($0040) runs once a frame at line 144: it counts frames and
; seconds, draws the counters and bounces a ball. The LCD STAT interrupt ($0048), set to fire
; when LY reaches LYC = 72, switches BGP so the lower half of the screen is drawn inverted.
; The main program only sleeps in HALT.
;
;   necro -t gameboy -o interrupts.gb examples/gameboy/interrupts.s

.org $0000 $7FFF

; The interrupt vectors: the CPU calls $0040 + 8 x the interrupt's bit. Eight bytes each,
; enough for a jump to the real handler.
.goto $40
    JP vblank_handler       ; bit 0: vertical blank
.goto $48
    JP stat_handler         ; bit 1: LCD STAT

.goto $100
.cartridge
.cartridge_title "INTERRUPTS"

frames  = $C000             ; 16-bit frame counter
seconds = $C002             ; seconds, 4 BCD digits (2 bytes, low byte first)
tick    = $C004             ; frames left in this second
ball_x  = $C005             ; OAM X and Y of the ball and its speed
ball_y  = $C006
ball_dx = $C007
ball_dy = $C008

SPLIT_LINE  = 72
PAL_NORMAL  = %11100100     ; 0 white, 1 light, 2 dark, 3 black
PAL_INVERSE = %00011011     ; 0 black, 1 dark, 2 light, 3 white
T_BALL      = 1

start:
    DI                      ; no interrupts until everything is ready
    LD SP,$E000
    CALL lcd_off

    LD HL,ball_tile
    LD DE,VRAM + T_BALL*16
    LD BC,16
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

    ; variables
    LD HL,frames
    XOR A
    LD (HL+),A              ; frames
    LD (HL+),A
    LD (HL+),A              ; seconds
    LD (HL+),A
    LD A,60
    LD (HL+),A              ; tick
    LD A,8 + 20
    LD (HL+),A              ; ball_x
    LD A,16 + 30
    LD (HL+),A              ; ball_y
    LD A,1
    LD (HL+),A              ; ball_dx
    LD (HL),A               ; ball_dy

    LD A,PAL_NORMAL
    LDH (BGP),A
    LDH (OBP0),A

    ; --- interrupt sources ------------------------------------------------------------------
    ; STAT bit 6: request the STAT interrupt when LY = LYC.
    LD A,SPLIT_LINE
    LDH (LYC),A
    LD A,%01000000
    LDH (STAT),A
    ; IE: which interrupts may be taken: bit 0 vertical blank, bit 1 LCD STAT.
    LD A,%00000011
    LDH (IE),A
    ; IF holds the requests; bits may already be set (the vertical blank, a STAT event while
    ; setting it up), so clear them, or a handler runs at once for an old event.
    XOR A
    LDH (IF),A

    LD A,%10010011          ; LCD on, tiles at $8000, objects on, background on
    LDH (LCDC),A
    EI                      ; IME on: from now on the handlers run

main_loop:
    ; HALT sleeps until an interrupt is requested; its handler runs, then the program
    ; continues after HALT. Everything happens in the handlers.
    HALT
    NOP
    JR main_loop

; Line 72 reached: switch the palette for the rest of the frame. BGP is read as each pixel
; is drawn, so the change shows from the next line on.
stat_handler:
    PUSH AF
    LD A,PAL_INVERSE
    LDH (BGP),A
    POP AF
    RETI                    ; return and turn IME back on (taking the interrupt cleared it)

; Once a frame, at line 144. VRAM and OAM are free until line 0 (about 1100 machine cycles).
vblank_handler:
    PUSH AF                 ; a handler must leave every register as it found it
    PUSH BC
    PUSH DE
    PUSH HL

    LD A,PAL_NORMAL         ; the top half of the next frame uses the normal palette
    LDH (BGP),A

    ; frames++ (16 bits)
    LD HL,frames
    INC (HL)
    JR NZ,.no_carry
    INC HL
    INC (HL)
.no_carry:
    ; every 60 frames, seconds++ in BCD: DAA corrects A after adding to two decimal digits
    LD HL,tick
    DEC (HL)
    JR NZ,.same_second
    LD (HL),60
    LD HL,seconds
    LD A,(HL)
    ADD A,1
    DAA
    LD (HL+),A
    LD A,(HL)
    ADC A,0
    DAA
    LD (HL),A
.same_second:

    ; draw the counters
    LD DE,TMAP0 + 4*32 + 12
    LD A,(frames+1)
    CALL print_hex
    LD A,(frames)
    CALL print_hex
    LD DE,TMAP0 + 6*32 + 12
    LD A,(seconds+1)
    CALL print_hex          ; a BCD byte prints as its two decimal digits
    LD A,(seconds)
    CALL print_hex

    ; bounce the ball off the screen edges (OAM X 8-160, Y 16-152)
    LD HL,ball_x
    LD A,(ball_dx)
    ADD A,(HL)
    LD (HL),A
    CP 8 + 152
    JR Z,.flip_x
    CP 8
    JR NZ,.x_ok
.flip_x:
    LD A,(ball_dx)
    CPL
    INC A                   ; negate
    LD (ball_dx),A
.x_ok:
    LD HL,ball_y
    LD A,(ball_dy)
    ADD A,(HL)
    LD (HL),A
    CP 16 + 136
    JR Z,.flip_y
    CP 16
    JR NZ,.y_ok
.flip_y:
    LD A,(ball_dy)
    CPL
    INC A
    LD (ball_dy),A
.y_ok:
    LD HL,OAM
    LD A,(ball_y)
    LD (HL+),A
    LD A,(ball_x)
    LD (HL+),A
    LD A,T_BALL
    LD (HL+),A
    XOR A
    LD (HL),A

    POP HL
    POP DE
    POP BC
    POP AF
    RETI

; Writes A as two hex digits at DE.
print_hex:
    LD B,A
    SWAP A                  ; high digit first
    CALL .digit
    LD A,B
.digit:
    AND $0F
    ADD A,'0'
    CP '9' + 1
    JR C,.store
    ADD A,'A' - '9' - 1     ; 10-15 -> A-F
.store:
    LD (DE),A
    INC DE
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
    AT 5, 1
    .db "INTERRUPTS", 0
    AT 2, 4
    .db "VBLANK  $", 0
    AT 2, 6
    .db "SECONDS", 0
    AT 2, 10
    .db "MAIN LOOP: HALT", 0
    AT 2, 11
    .db "- - - - - - - - -", 0
    AT 2, 13
    .db "LYC = 72: STAT", 0
    AT 2, 14
    .db "INVERTS BGP", 0
    .dw 0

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
