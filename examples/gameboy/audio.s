; Audio: a short looping tune on three of the four sound channels.
; Channel 1 (pulse) plays the melody, channel 2 (pulse) the bass and channel 4 (noise) the
; drums. A step sequencer advances every 8 frames, retriggers the channels with a new period
; and lets the volume envelopes fade the notes; a row of lights shows the current step.
;
;   necro -t gameboy -o audio.gb examples/gameboy/audio.s

.org $0000 $7FFF

.goto $100
.cartridge
.cartridge_title "AUDIO"

; The assembler predefines channel 1 (NR10-NR14) and NR50-NR52; the others are named here.
NR21 = $FF16                ; channel 2: duty and length (as NR11, channel 2 has no sweep)
NR22 = $FF17                ; channel 2: volume envelope
NR23 = $FF18                ; channel 2: period, low 8 bits
NR24 = $FF19                ; channel 2: trigger, period bits 10-8
NR41 = $FF20                ; channel 4: length
NR42 = $FF21                ; channel 4: volume envelope
NR43 = $FF22                ; channel 4: clock shift (bits 7-4), LFSR width (3), divider (2-0)
NR44 = $FF23                ; channel 4: trigger

STEPS           = 32        ; 4 bars of 8 steps
FRAMES_PER_STEP = 8         ; about 7.5 steps a second

step  = $C000               ; the step playing
timer = $C001               ; frames left until the next step

T_DOT  = 1
T_LIT  = 2
LIGHTS = TMAP0 + 12*32 + 2  ; 16 lights at row 12, columns 2-17

start:
    DI
    LD SP,$E000
    CALL lcd_off

    LD HL,step_tiles
    LD DE,VRAM + T_DOT*16
    LD BC,32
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
    LD HL,LIGHTS
    LD BC,16
    LD D,T_DOT
    CALL fill
    LD HL,texts
    CALL draw_strings

    LD A,%11100100
    LDH (BGP),A
    LD A,%10010001
    LDH (LCDC),A

    ; --- sound on ---------------------------------------------------------------------------
    ; NR52 bit 7 powers the APU; while it is off the other registers ignore writes.
    LD A,%10000000
    LDH (NR52),A
    LD A,%01110111          ; NR50: left and right master volume 7 (the loudest)
    LDH (NR50),A
    LD A,%11111111          ; NR51: every channel to both speakers
    LDH (NR51),A
    XOR A
    LDH (NR10),A            ; no frequency sweep on channel 1

    XOR A
    LD (step),A
    LD A,1
    LD (timer),A            ; play step 0 on the first frame

main_loop:
    CALL wait_vblank
    LD HL,timer
    DEC (HL)
    JR NZ,main_loop
    LD (HL),FRAMES_PER_STEP

    ; the lights (16 of them for 32 steps): the old one off, the new one on
    LD A,(step)
    DEC A
    CALL light_address
    LD (HL),T_DOT
    LD A,(step)
    CALL light_address
    LD (HL),T_LIT

    CALL play_step
    LD A,(step)
    INC A
    AND STEPS - 1
    LD (step),A
    JR main_loop

; HL = the map address of the light for step A.
light_address:
    AND 15
    LD HL,LIGHTS
    ADD A,L
    LD L,A
    RET NC
    INC H
    RET

; Starts the notes of the current step. A note is started by setting the channel's duty,
; envelope and period and writing bit 7 (trigger) of its control register; the envelope then
; fades it out by itself. A 0 in a table leaves the channel alone (the note keeps fading).
play_step:
    LD A,(step)
    LD E,A
    LD D,0

    ; channel 1: melody
    LD HL,melody
    ADD HL,DE
    LD A,(HL)
    OR A
    JR Z,.no_melody
    CALL period_of
    LD A,%10000000          ; NR11: duty 50%
    LDH (NR11),A
    LD A,$C3                ; NR12: volume 12, fading by 1 every 3/64 s
    LDH (NR12),A
    LD A,C
    LDH (NR13),A            ; period, low 8 bits
    LD A,B
    OR %10000000            ; trigger + period bits 10-8
    LDH (NR14),A
.no_melody:

    ; channel 2: bass
    LD HL,bass
    ADD HL,DE
    LD A,(HL)
    OR A
    JR Z,.no_bass
    CALL period_of
    LD A,%01000000          ; NR21: duty 25%, a thinner sound under the melody
    LDH (NR21),A
    LD A,$A5                ; NR22: volume 10, fading slowly
    LDH (NR22),A
    LD A,C
    LDH (NR23),A
    LD A,B
    OR %10000000
    LDH (NR24),A
.no_bass:

    ; channel 4: drums. The noise comes from a shift register clocked at a rate set by NR43:
    ; a high clock shift gives a low rumble (kick), a low one a hiss (hi-hat).
    LD HL,drums
    ADD HL,DE
    LD A,(HL)
    OR A
    RET Z
    DEC A                   ; 1, 2, 3 -> 0, 1, 2: three bytes per drum in drum_sounds
    LD E,A
    ADD A,A
    ADD A,E
    LD E,A
    LD HL,drum_sounds
    ADD HL,DE
    LD A,(HL+)
    LDH (NR42),A            ; envelope
    LD A,(HL+)
    LDH (NR43),A            ; noise "pitch"
    LD A,(HL)
    LDH (NR44),A            ; trigger
    RET

; BC = the period of note A (an index in periods).
period_of:
    PUSH DE
    LD L,A
    LD H,0
    ADD HL,HL
    LD DE,periods
    ADD HL,DE
    LD C,(HL)
    INC HL
    LD B,(HL)
    POP DE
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
    AT 7, 2
    .db "AUDIO", 0
    AT 3, 5
    .db "CH1  MELODY", 0
    AT 3, 7
    .db "CH2  BASS", 0
    AT 3, 9
    .db "CH4  DRUMS", 0
    .dw 0

; Notes: indices in periods. A pulse channel's tone is 131072 / (2048 - period) Hz.
N_C3 = 1
N_F3 = 2
N_G3 = 3
N_C4 = 4
N_D4 = 5
N_G4 = 6
N_C5 = 7
N_D5 = 8
N_E5 = 9
N_F5 = 10
N_G5 = 11
N_A5 = 12
N_C6 = 13

periods:
    .dw 0
    .dw 1046                ; C3   130.8 Hz
    .dw 1297                ; F3   174.6 Hz
    .dw 1379                ; G3   196.0 Hz
    .dw 1547                ; C4   261.6 Hz
    .dw 1602                ; D4   293.7 Hz
    .dw 1714                ; G4   392.0 Hz
    .dw 1798                ; C5   523.3 Hz
    .dw 1825                ; D5   587.3 Hz
    .dw 1849                ; E5   659.3 Hz
    .dw 1860                ; F5   698.5 Hz
    .dw 1881                ; G5   784.0 Hz
    .dw 1899                ; A5   880.0 Hz
    .dw 1923                ; C6  1046.5 Hz

; one byte per step, 0 = nothing new
melody:
    .db N_E5, 0, N_G5, 0, N_C6, 0, N_G5, N_E5
    .db N_F5, 0, N_A5, 0, N_G5, 0, N_E5, 0
    .db N_D5, 0, N_F5, 0, N_E5, N_C5, N_D5, 0
    .db N_C5, 0, 0, 0, N_G4, 0, 0, 0
bass:
    .db N_C3, 0, N_G3, 0, N_C3, 0, N_G3, 0
    .db N_F3, 0, N_C4, 0, N_F3, 0, N_C4, 0
    .db N_G3, 0, N_D4, 0, N_G3, 0, N_D4, 0
    .db N_C3, 0, N_G3, 0, N_C3, 0, N_C3, 0

KICK  = 1
SNARE = 2
HAT   = 3
drums:
    .repeat 4
    .db KICK, 0, HAT, 0, SNARE, 0, HAT, HAT
    .endrepeat

; per drum: NR42 envelope, NR43 noise clock, NR44 trigger
drum_sounds:
    .db $F1, $71, $80       ; kick: loud, short, low clock
    .db $C2, $52, $80       ; snare: middle clock, a little longer
    .db $81, $10, $80       ; hi-hat: quiet, very short, high clock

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
