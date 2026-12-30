; The Z80's program for z80.s, which puts it in the ROM with .z80 "z80_sound.s" and copies it to the
; Z80's RAM. The code is assembled for address $0000, where the Z80 starts; Z80_STATUS, the step
; being played, is defined in z80.s.

SOUND_PSG       = $7F11                 ; the PSG in the Z80's address space
TICK            = Z80_STATUS+1          ; frames left in this step
STEP            = Z80_STATUS+2          ; the next step
FRAMES          = Z80_STATUS+3          ; frame counter for the fades
VOL0            = Z80_STATUS+4          ; channel volumes, 15 loudest .. 0 off
VOL1            = Z80_STATUS+5
STEP_FRAMES     = 7

        DI
        IM 1                            ; INT calls $0038
        LD SP,Z80_STATUS                ; the stack is below the variables
        JP z_init

        .fill $38-$,0
        EI                              ; $0038: the interrupt only wakes the HALT below
        RET

z_init:
        LD HL,SOUND_PSG
        LD (HL),$9F                     ; channels 0-3 silent
        LD (HL),$BF
        LD (HL),$DF
        LD (HL),$FF
        LD A,1
        LD (TICK),A                     ; the first step at once
        EI
z_loop:
        HALT                            ; wait for the vertical blank
        CALL z_frame
        JR z_loop

z_frame:
        LD HL,TICK
        DEC (HL)
        JR NZ,z_envelope
        LD (HL),STEP_FRAMES
        LD A,(STEP)
        LD (Z80_STATUS),A               ; for the 68000
        LD E,A
        LD D,0
        LD HL,melody
        ADD HL,DE
        LD A,(HL)
        OR A
        JR Z,.no_melody
        LD C,$80                        ; latch: channel 0 tone
        CALL z_tone
        LD A,15
        LD (VOL0),A
.no_melody:
        LD HL,bass
        ADD HL,DE
        LD A,(HL)
        OR A
        JR Z,.no_bass
        LD C,$A0                        ; latch: channel 1 tone
        CALL z_tone
        LD A,13
        LD (VOL1),A
.no_bass:
        LD A,(STEP)
        INC A
        AND 63
        LD (STEP),A

; Fades: channel 0 loses a level every 2nd frame, channel 1 every 4th. A volume byte is
; $90 / $B0 + attenuation, and attenuation = 15 - level = level xor 15.
z_envelope:
        LD HL,FRAMES
        INC (HL)
        LD B,(HL)
        BIT 0,B
        JR NZ,.keep0
        LD HL,VOL0
        LD A,(HL)
        OR A
        JR Z,.keep0
        DEC (HL)
.keep0:
        LD A,B
        AND 3
        JR NZ,.keep1
        LD HL,VOL1
        LD A,(HL)
        OR A
        JR Z,.keep1
        DEC (HL)
.keep1:
        LD A,(VOL0)
        XOR $9F                         ; %1 00 1 vvvv
        LD (SOUND_PSG),A
        LD A,(VOL1)
        XOR $BF                         ; %1 01 1 vvvv
        LD (SOUND_PSG),A
        RET

; A = note number, C = latch bits. Writes %1cc0pppp, then the period's high 6 bits.
z_tone:
        PUSH DE
        ADD A,A
        LD E,A
        LD D,0
        LD HL,periods-2
        ADD HL,DE
        LD E,(HL)
        INC HL
        LD D,(HL)                       ; DE = period
        LD A,E
        AND $0F
        OR C
        LD (SOUND_PSG),A
        LD A,E
        .repeat 4                       ; DE >> 4
        SRL D
        RRA
        .endrepeat
        LD (SOUND_PSG),A
        POP DE
        RET

; Tone periods, A2 to C6 (3579545 / (32 x frequency)).
periods:
        .dw 1017, 960, 906, 855             ; A2 A#2 B2 C3
        .dw 807, 762, 719, 679              ; C#3 D3 D#3 E3
        .dw 641, 605, 571, 539              ; F3 F#3 G3 G#3
        .dw 508, 480, 453, 428              ; A3 A#3 B3 C4
        .dw 404, 381, 360, 339              ; C#4 D4 D#4 E4
        .dw 320, 302, 285, 269              ; F4 F#4 G4 G#4
        .dw 254, 240, 226, 214              ; A4 A#4 B4 C5
        .dw 202, 190, 180, 170              ; C#5 D5 D#5 E5
        .dw 160, 151, 143, 135              ; F5 F#5 G5 G#5
        .dw 127, 120, 113, 107              ; A5 A#5 B5 C6

; Note numbers: the index in periods + 1.
A_2 = 1
B_2 = 3
C_3 = 4
D_3 = 6
E_3 = 8
F_3 = 9
G_3 = 11
A_3 = 13
C_4 = 16
D_4 = 18
E_4 = 20
F_4 = 21
G_4 = 23
A_4 = 25
B_4 = 27
C_5 = 28
D_5 = 30
E_5 = 32
F_5 = 33
G_5 = 35
A_5 = 37
C_6 = 40

; The song: 64 steps (A minor, F, C, G), melody on channel 0 and bass on channel 1.
melody:
        .db A_4,0,C_5,0,E_5,0,A_5,0,G_5,0,E_5,0,C_5,0,D_5,0
        .db C_5,0,A_4,0,F_4,0,A_4,0,C_5,0,F_5,0,E_5,0,C_5,0
        .db E_5,0,G_5,0,C_6,0,G_5,0,E_5,0,C_5,0,D_5,0,E_5,0
        .db D_5,0,B_4,0,G_4,0,B_4,0,D_5,0,0,0,E_5,0,0,0
bass:
        .db A_2,0,0,0,A_2,0,A_3,0,E_3,0,0,0,A_2,0,0,0
        .db F_3,0,0,0,F_3,0,F_3,0,C_4,0,0,0,F_3,0,0,0
        .db C_3,0,0,0,C_3,0,C_4,0,G_3,0,0,0,C_3,0,0,0
        .db G_3,0,0,0,G_3,0,G_3,0,D_3,0,0,0,B_2,0,0,0
