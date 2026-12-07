; Timer: a metronome at 120 beats a minute, clicked and swung by the timer interrupt.
; TIMA counts up at the rate chosen in TAC (4096 Hz here); when it overflows it reloads from
; TMA and requests the timer interrupt ($0050). With TMA = 0 that is every 256 counts: 16 times
; a second. The handler counts these ticks, plays a click on channel 1 every 8 (twice a second,
; louder on the first of four beats) and moves the pendulum one step.
;
;   necro -t gameboy -o timer.gb examples/gameboy/timer.s

.org $0000 $7FFF

.goto $50
    JP timer_handler        ; bit 2: timer

.goto $100
.cartridge
.cartridge_title "TIMER"

ticks = $C000               ; 16-bit count of timer interrupts
beat  = $C002               ; 0-3, the beat in the bar

T_DOT  = 1
T_LIT  = 2
T_BALL = 3
LIGHTS = TMAP0 + 10*32 + 6  ; four lights at row 10, columns 6, 8, 10 and 12

PERIOD_ACCENT = 1974        ; 1760 Hz: 2048 - 131072 / 1760
PERIOD_BEAT   = 1899        ;  880 Hz

start:
    DI
    LD SP,$E000
    CALL lcd_off

    LD HL,step_tiles
    LD DE,VRAM + T_DOT*16
    LD BC,48                ; dot, lit dot and ball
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

    XOR A
    LD (ticks),A
    LD (ticks+1),A
    LD (beat),A

    ; sound: APU on, full volume, channel 1 on both sides, no sweep
    LD A,%10000000
    LDH (NR52),A
    LD A,%01110111
    LDH (NR50),A
    LD A,%00010001
    LDH (NR51),A
    XOR A
    LDH (NR10),A

    LD A,%11100100
    LDH (BGP),A
    LDH (OBP0),A
    LD A,%10010011          ; LCD on, tiles at $8000, objects on, background on
    LDH (LCDC),A

    ; --- the timer --------------------------------------------------------------------------
    XOR A
    LDH (TMA),A             ; reload value: overflow every 256 counts
    LDH (TIMA),A
    LD A,%00000100          ; TAC: bit 2 timer on, bits 1-0 = 0: 4096 Hz -> 4096 / 256 = 16 Hz
    LDH (TAC),A
    LD A,%00000100          ; IE: only the timer interrupt
    LDH (IE),A
    XOR A
    LDH (IF),A
    EI

    ; The main loop only shows the state the handler leaves: in each vertical blank it draws
    ; the tick counter, the beat lights and the pendulum.
main_loop:
    CALL wait_vblank
    LD DE,TMAP0 + 7*32 + 12
    LD A,(ticks+1)
    CALL print_hex
    LD A,(ticks)
    CALL print_hex

    LD HL,LIGHTS
    LD A,(beat)
    LD C,A
    LD B,0                  ; B = light number
.light:
    LD A,B
    CP C
    LD A,T_DOT
    JR NZ,.off
    LD A,T_LIT
.off:
    LD (HL+),A
    INC HL                  ; every other column
    INC B
    LD A,B
    CP 4
    JR NZ,.light

    ; the pendulum: 16 positions, one per tick, a full swing every 2 beats
    LD A,(ticks)
    AND 15
    LD E,A
    LD D,0
    LD HL,swing_y
    ADD HL,DE
    LD A,(HL)
    LD HL,OAM
    LD (HL+),A              ; Y
    PUSH HL
    LD HL,swing_x
    ADD HL,DE
    LD A,(HL)
    POP HL
    LD (HL+),A              ; X
    LD A,T_BALL
    LD (HL+),A
    XOR A
    LD (HL),A
    JR main_loop

; 16 times a second.
timer_handler:
    PUSH AF
    PUSH HL
    LD HL,ticks
    INC (HL)
    JR NZ,.low
    INC HL
    INC (HL)
.low:
    LD A,(ticks)
    AND 7
    JR NZ,.done             ; a beat every 8 ticks
    LD A,(ticks)
    RRCA
    RRCA
    RRCA
    AND 3
    LD (beat),A
    ; the click: a 50% pulse, volume 15 fading fast (a step every 1/64 s)
    LD A,%10000000
    LDH (NR11),A
    LD A,$F1
    LDH (NR12),A
    LD A,(beat)
    OR A
    JR NZ,.normal
    LD A,<PERIOD_ACCENT     ; the first beat of the bar: an octave higher
    LDH (NR13),A
    LD A,(>PERIOD_ACCENT) | %10000000
    LDH (NR14),A
    JR .done
.normal:
    LD A,<PERIOD_BEAT
    LDH (NR13),A
    LD A,(>PERIOD_BEAT) | %10000000
    LDH (NR14),A
.done:
    POP HL
    POP AF
    RETI

; Writes A as two hex digits at DE.
print_hex:
    LD B,A
    SWAP A
    CALL .digit
    LD A,B
.digit:
    AND $0F
    ADD A,'0'
    CP '9' + 1
    JR C,.store
    ADD A,'A' - '9' - 1
.store:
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

texts:
    AT 7, 1
    .db "TIMER", 0
    AT 1, 3
    .db "TIMA COUNTS 4096HZ", 0
    AT 1, 4
    .db "OVERFLOWS AT 16HZ", 0
    AT 3, 7
    .db "TICKS  $", 0
    .dw 0

; the pendulum's OAM X and Y for each of 16 ticks: the ends at ticks 0 and 8 (the clicks)
swing_x:
    .db 36, 40, 50, 66, 84, 102, 118, 128, 132, 128, 118, 102, 84, 66, 50, 40
swing_y:
    .db 112, 117, 120, 123, 124, 123, 120, 117, 112, 117, 120, 123, 124, 123, 120, 117

; Tiles, one row per line: %bitplane0, %bitplane1 and the colour numbers drawn.
step_tiles:
; tile 1: a step not playing
    .db %00000000,%00000000   ; ........
    .db %00000000,%00000000   ; ........
    .db %00000000,%00000000   ; ........
    .db %00000000,%00011000   ; ...22...
    .db %00000000,%00011000   ; ...22...
    .db %00000000,%00000000   ; ........
    .db %00000000,%00000000   ; ........
    .db %00000000,%00000000   ; ........
; tile 2: the step playing
    .db %01111110,%01111110   ; .333333.
    .db %11111111,%11000011   ; 33111133
    .db %11111111,%10000001   ; 31111113
    .db %11100111,%10011001   ; 31122113
    .db %11100111,%10011001   ; 31122113
    .db %11111111,%10000001   ; 31111113
    .db %11111111,%11000011   ; 33111133
    .db %01111110,%01111110   ; .333333.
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
