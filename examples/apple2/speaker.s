; Speaker: a one-second A, then a melody, made by clicking the speaker in timed loops.
; The Apple II's speaker is a single bit: every access to $C030 (SPKR) flips the cone, and
; nothing else does. A tone is a click every half period, so the pitch is the length of a delay
; loop in CPU cycles: half a period of 9 * pitch + 14 cycles at 1.0205 MHz. A note's length is
; counted in half-waves, so each note has its own count for an eighth of a second.
; The tune is "Twinkle, Twinkle, Little Star", the traditional melody.
;
;   necro -t apple2 -o speaker.bin examples/apple2/speaker.s

.org $0803

pitch   = $06                   ; the delay loop's count
waves   = $07                   ; half-waves in an eighth of a second, for this note
count   = $08
eighths = $09
index   = $0A
ptr     = $0B
src     = $0D

; Notes: indexes into the pitch and wave tables. REST is a silence.
C4 = 0
D4 = 1
E4 = 2
F4 = 3
G4 = 4
A4 = 5
B4 = 6
C5 = 7
D5 = 8
E5 = 9
F5 = 10
G5 = 11
REST = $FE
END  = $FF

start:
    BIT TXTSET
    BIT LOWSCR
    LDX #10
    LDA #<title
    LDY #>title
    JSR print

    ; one second of A (440 Hz), then half a second of silence
    LDA #A4
    LDY #8
    JSR play
    LDA #REST
    LDY #4
    JSR play

.tune:
    LDX #0
.note:
    STX index
    LDA melody,X                ; the note
    CMP #END
    BEQ .again
    LDY melody+1,X              ; its length in eighths
    JSR play
    JSR gap                     ; a short gap, so repeated notes are heard as two
    LDX index
    INX
    INX
    BNE .note                   ; always
.again:
    LDA #REST
    LDY #16
    JSR play
    JMP .tune

; A = note (or REST), Y = length in eighths of a second.
play:
    CMP #REST
    BEQ rest
    TAX
    LDA pitches,X
    STA pitch
    LDA waves_per_eighth,X
    STA waves
.eighth:
    LDA waves
    STA count
.wave:
    LDX pitch                   ; 3
.delay:
    DEX                         ; 2
    NOP                         ; 2
    NOP                         ; 2
    BNE .delay                  ; 3: 9 cycles a loop
    BIT SPKR                    ; 4: the click
    DEC count                   ; 5
    BNE .wave                   ; 3
    DEY
    BNE .eighth
    RTS

; Y eighths of silence: the note's delay loop without the click.
rest:
    LDA #55                     ; 55 * 256 * 9 cycles: 1/8 s
    STA count
    JSR silence
    DEY
    BNE rest
    RTS

; 1/32 s of silence.
gap:
    LDA #14
    STA count
; count * 256 loops of 9 cycles.
silence:
    LDX #0
.loop:
    DEX
    NOP
    NOP
    BNE .loop
    DEC count
    BNE silence
    RTS

; X = text row, A/Y = the string: writes it from column 0 in normal letters.
print:
    STA src
    STY src+1
    TXA
    ASL
    TAX
    LDA text_rows,X
    STA ptr
    LDA text_rows+1,X
    STA ptr+1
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

; pitch = (1020484 / (2 * f) - 14) / 9; waves = f / 4 (half-waves in 1/8 s)
;                   C4   D4   E4   F4   G4   A4   B4   C5   D5   E5   F5   G5
pitches:          .db 215, 191, 170, 161, 143, 127, 113, 107,  95,  84,  80,  71
waves_per_eighth: .db  65,  73,  82,  87,  98, 110, 123, 131, 147, 165, 175, 196

; note, eighths
melody:
    .db C4, 2, C4, 2, G4, 2, G4, 2, A4, 2, A4, 2, G4, 4
    .db F4, 2, F4, 2, E4, 2, E4, 2, D4, 2, D4, 2, C4, 4
    .db G4, 2, G4, 2, F4, 2, F4, 2, E4, 2, E4, 2, D4, 4
    .db G4, 2, G4, 2, F4, 2, F4, 2, E4, 2, E4, 2, D4, 4
    .db C4, 2, C4, 2, G4, 2, G4, 2, A4, 2, A4, 2, G4, 4
    .db F4, 2, F4, 2, E4, 2, E4, 2, D4, 2, D4, 2, C4, 4
    .db END

title:  .db "      THE SPEAKER: CLICKS AT $C030", 0
