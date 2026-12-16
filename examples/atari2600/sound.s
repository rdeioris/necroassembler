; Sound: a melody on channel 0 and a drum beat on channel 1, through AUDC, AUDF and AUDV.
; Each TIA channel divides a 31.4 kHz clock by AUDF + 1 and shapes it with AUDC: 12 is a pure
; tone (a further divide by 6), 8 white noise. AUDV is the volume, 0-15. The program changes
; them once a frame: the notes decay to a held level, the drum dies away. The two bars show the
; volumes; the background takes the note's colour. Hold the fire button for a rougher timbre.
; A 2 KiB cartridge.
;
;   necro -t atari2600 -o sound.bin examples/atari2600/sound.s

note_index  = $80               ; offset of the next note in the melody
note_timer  = $81               ; frames left in this note
vol0        = $82
beat_timer  = $83
vol1        = $84
beat        = $85               ; counts the beats: odd ones are the snare
frames      = $86

REST        = $FF
BEAT_FRAMES = 15                ; a beat every quarter of a second

; AUDF values for AUDC 12: 31440 / 6 / (AUDF + 1) Hz
C4 = 19
D4 = 17
E4 = 15
F4 = 14
G4 = 12

.org $F800

reset:
    SEI
    CLD
    LDX #0
    TXA
.clear:
    DEX
    TXS
    PHA
    BNE .clear

    LDA #1
    STA note_timer              ; the first note starts on the first frame
    STA beat_timer
    LDA #$0E
    STA COLUPF                  ; white bars
    LDA #8
    STA AUDC1                   ; channel 1: noise

frame:
    LDA #2
    STA VBLANK
    STA VSYNC
    STA WSYNC
    STA WSYNC
    STA WSYNC
    LDA #0
    STA VSYNC

    LDA #43
    STA TIM64T

    INC frames
    JSR play_melody
    JSR play_drum

.wait_vblank:
    LDA INTIM
    BNE .wait_vblank
    STA WSYNC
    STA VBLANK

    ; ---- 192 lines: 64 empty, channel 0's bar, 32 empty, channel 1's bar, 32 empty
    LDX #64
    JSR lines
    LDY vol0
    JSR bar
    LDX #32
    JSR lines
    JSR no_bar
    LDX #32
    JSR lines
    LDY vol1
    JSR bar
    LDX #32
    JSR lines
    JSR no_bar
    LDX #32
    JSR lines

    LDA #2
    STA VBLANK
    LDA #35
    STA TIM64T
.wait_overscan:
    LDA INTIM
    BNE .wait_overscan
    STA WSYNC
    JMP frame

; X lines of whatever the playfield holds.
lines:
    STA WSYNC
    DEX
    BNE lines
    RTS

; The playfield shows a bar Y (0-15) pixels long, from the left edge of PF1.
bar:
    LDA bar_pf1,Y
    STA PF1
    LDA bar_pf2,Y
    STA PF2
    RTS

no_bar:
    LDA #0
    STA PF1
    STA PF2
    RTS

; The melody: a new note when the last one's time is up; the volume falls by 1 every 4 frames
; to a held level of 4.
play_melody:
    DEC note_timer
    BNE .decay
    LDX note_index
    LDA melody+1,X              ; the length; 0 ends the tune
    BNE .start
    LDX #0
    LDA melody+1
.start:
    STA note_timer
    LDA melody,X
    CMP #REST
    BEQ .rest
    STA AUDF0
    ASL
    ASL
    ASL
    ORA #$04
    STA COLUBK                  ; a colour per pitch
    LDA #12
    STA vol0
    BNE .next                   ; always
.rest:
    LDA #0
    STA vol0
    STA COLUBK
.next:
    INX
    INX
    STX note_index
.decay:
    LDA frames
    AND #3
    BNE .store
    LDA vol0
    CMP #5
    BCC .store
    DEC vol0
.store:
    LDA vol0
    STA AUDV0
    ; the timbre: a pure tone, or with the fire button (INPT4 bit 7 = 0) the poly-5 one
    LDA #12
    BIT INPT4
    BMI .timbre
    LDA #15
.timbre:
    STA AUDC0
    RTS

; The drum: every BEAT_FRAMES frames, a burst of noise at full volume, low on even beats (the
; kick) and high on odd ones (the snare), fading by 2 a frame.
play_drum:
    DEC beat_timer
    BNE .fade
    LDA #BEAT_FRAMES
    STA beat_timer
    INC beat
    LDA beat
    AND #1
    TAX
    LDA drum_pitch,X
    STA AUDF1
    LDA #16
    STA vol1
.fade:
    LDA vol1
    BEQ .store
    DEC vol1
    BEQ .store
    DEC vol1
.store:
    LDA vol1
    STA AUDV1
    RTS

drum_pitch:
    .db 24, 3

; Bars 0-15 pixels long: PF1 draws its bit 7 first, PF2 its bit 0 first.
bar_pf1:
    .db $00, $80, $C0, $E0, $F0, $F8, $FC, $FE
    .db $FF, $FF, $FF, $FF, $FF, $FF, $FF, $FF, $FF
bar_pf2:
    .db $00, $00, $00, $00, $00, $00, $00, $00
    .db $00, $01, $03, $07, $0F, $1F, $3F, $7F, $FF

; A note and a short silence, so that repeated notes are heard as two.
.macro note pitch, length
    .db pitch, length - 2, REST, 2
.endmacro

; Beethoven's "Ode to Joy": the pitch and the length in frames, then 0, 0.
melody:
    note E4, 12
    note E4, 12
    note F4, 12
    note G4, 12
    note G4, 12
    note F4, 12
    note E4, 12
    note D4, 12
    note C4, 12
    note C4, 12
    note D4, 12
    note E4, 12
    note E4, 18
    note D4, 6
    note D4, 24
    note E4, 12
    note E4, 12
    note F4, 12
    note G4, 12
    note G4, 12
    note F4, 12
    note E4, 12
    note D4, 12
    note C4, 12
    note C4, 12
    note D4, 12
    note E4, 12
    note D4, 18
    note C4, 6
    note C4, 24
    .db REST, 24                ; a pause before it starts again
    .db 0, 0

.goto $FFFC
    .dw reset, reset
