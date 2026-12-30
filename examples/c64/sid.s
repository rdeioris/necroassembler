; SID: a three-voice tune, a pulse lead, a filtered sawtooth bass and a triangle arpeggio.
; Each SID voice has a 16-bit frequency (here f * 17.03 for PAL's 985248 Hz clock), a waveform,
; and an ADSR envelope that the gate bit starts (attack, decay to the sustain level) and ends
; (release). The bass goes through the low-pass filter, whose cutoff sweeps up and down while
; the resonance makes it sing. A small player reads each voice's notes once a frame, in the
; bottom border, and lifts the gate three frames before a note ends; the border shows voice 3's
; envelope, read back from ENV3.
;
;   necro -t c64 -o sid.prg examples/c64/sid.s

.org $0801
.basic_sys

src     = $FB                   ; the voice's note data
timer   = $02                   ; 3 bytes: frames left in each voice's note
pos     = $05                   ; 3 bytes: offset of each voice's next note
flo     = $08
fhi     = $09
cutoff  = $0A
sweep   = $0B                   ; +1 or -1

REST    = $FF
BEAT    = 24                    ; frames (50 a second)
EIGHTH  = BEAT / 2

; note numbers: semitones from C2
C2 = 0
F2 = 5
G2 = 7
A2 = 9
C3 = 12
F3 = 17
G3 = 19
A3 = 21
B3 = 23
C4 = 24
D4 = 26
E4 = 28
F4 = 29
G4 = 31
A4 = 33
B4 = 35
C5 = 36
D5 = 38
E5 = 40
G5 = 43

start:
    LDA #0
    STA EXTCOL
    STA BGCOL0

    ; clear the screen and write the title on row 12
    LDX #0
.clear:
    LDA #$20
    STA $0400,X
    STA $0500,X
    STA $0600,X
    STA $06E8,X
    LDA #1
    STA $D800,X
    STA $D900,X
    STA $DA00,X
    STA $DAE8,X
    INX
    BNE .clear
    LDY #0
.title:
    LDA title,Y
    BEQ .title_done
    CMP #$40
    BCC .code
    AND #$3F                    ; letters: screen codes 1-26
.code:
    STA $0400 + 12 * 40 + 1,Y
    INY
    BNE .title
.title_done:

    ; the SID: clear the 25 registers, then set the voices up
    LDA #0
    LDX #$18
.sid_clear:
    STA FRELO1,X
    DEX
    BPL .sid_clear

    LDA #$08
    STA PWHI1                   ; voice 1: pulse width $800 (a square wave)
    LDA #$09
    STA ATDCY1                  ; attack 0, decay 9
    LDA #$A6
    STA SUREL1                  ; sustain 10, release 6
    LDA #$08
    STA ATDCY2                  ; voice 2: attack 0, decay 8
    LDA #$C4
    STA SUREL2                  ; sustain 12, release 4
    LDA #$06
    STA ATDCY3                  ; voice 3: a pluck, attack 0, decay 6...
    LDA #$03
    STA SUREL3                  ; ...sustain 0, release 3

    LDA #$C2
    STA RESON                   ; resonance 12, filter voice 2
    LDA #$1F
    STA SIGVOL                  ; low-pass, volume 15
    LDA #$20
    STA cutoff
    LDA #1
    STA sweep

    LDX #2
.voices:
    LDA #1
    STA timer,X                 ; each voice reads its first note on the first frame
    LDA #0
    STA pos,X
    DEX
    BPL .voices

.frame:
    LDA #250
.wait:
    CMP RASTER
    BNE .wait
    JSR play
    JSR filter_sweep
    LDA ENV3                    ; voice 3's envelope, 0-255
    LSR
    LSR
    LSR
    LSR
    TAX
    LDA lumas,X
    STA EXTCOL
    JMP .frame

; One frame of the tune, for the three voices (X = 2, 1, 0).
play:
    LDX #2
.voice:
    DEC timer,X
    BEQ .new_note
    LDA timer,X
    CMP #3
    BNE .next
    LDY sid_offset,X            ; 3 frames left: gate off, the release starts
    LDA waveform,X
    STA VCREG1,Y
    JMP .next
.new_note:
    LDA voice_lo,X
    STA src
    LDA voice_hi,X
    STA src+1
    LDY pos,X
    INY
    LDA (src),Y                 ; the length; 0 ends the voice's part
    BNE .read
    LDY #1                      ; back to its start
    LDA (src),Y
.read:
    STA timer,X
    DEY
    LDA (src),Y                 ; the note
    INY
    INY
    STY pos,X
    CMP #REST
    BEQ .next                   ; the gate is already off
    TAY
    LDA freq_lo,Y
    STA flo
    LDA freq_hi,Y
    STA fhi
    LDY sid_offset,X
    LDA flo
    STA FRELO1,Y
    LDA fhi
    STA FREHI1,Y
    LDA waveform,X
    ORA #1                      ; gate on: the attack starts
    STA VCREG1,Y
.next:
    DEX
    BPL .voice
    RTS

; The cutoff's high byte goes from $10 to $70 and back, one step a frame.
filter_sweep:
    LDA cutoff
    CLC
    ADC sweep
    STA cutoff
    STA CUTHI
    CMP #$70
    BEQ .turn
    CMP #$10
    BNE .done
.turn:
    LDA #0
    SEC
    SBC sweep
    STA sweep                   ; +1 <-> -1
.done:
    RTS

sid_offset: .db 0, 7, 14        ; each voice's registers are 7 apart
waveform:   .db $40, $20, $10   ; pulse, sawtooth, triangle (gate off)
voice_lo:   .db <lead, <bass, <arpeggio
voice_hi:   .db >lead, >bass, >arpeggio

lumas:
    .db 0, 0, 6, 6, 11, 11, 4, 4, 12, 12, 14, 14, 15, 15, 1, 1

title:
    .db "SID: THREE VOICES, ADSR AND THE FILTER", 0

; The voices' parts: note, frames; a length of 0 starts the part again. Four bars of C, A
; minor, F and G.
lead:
    .db E5, BEAT + EIGHTH, D5, EIGHTH, C5, BEAT, G4, BEAT
    .db A4, BEAT + EIGHTH, C5, EIGHTH, E5, BEAT, D5, BEAT
    .db C5, BEAT + EIGHTH, A4, EIGHTH, F4, BEAT, A4, BEAT
    .db B4, BEAT + EIGHTH, D5, EIGHTH, G5, BEAT, REST, BEAT
    .db 0, 0

bass:
    .db C2, BEAT, C3, BEAT, C2, BEAT, C3, BEAT
    .db A2, BEAT, A2 + 12, BEAT, A2, BEAT, A2 + 12, BEAT
    .db F2, BEAT, F2 + 12, BEAT, F2, BEAT, F2 + 12, BEAT
    .db G2, BEAT, G2 + 12, BEAT, G2, BEAT, G2 + 12, BEAT
    .db 0, 0

arpeggio:
    .db C4, EIGHTH, E4, EIGHTH, G4, EIGHTH, C5, EIGHTH, G4, EIGHTH, E4, EIGHTH, C4, EIGHTH, E4, EIGHTH
    .db A3, EIGHTH, C4, EIGHTH, E4, EIGHTH, A4, EIGHTH, E4, EIGHTH, C4, EIGHTH, A3, EIGHTH, C4, EIGHTH
    .db F3, EIGHTH, A3, EIGHTH, C4, EIGHTH, F4, EIGHTH, C4, EIGHTH, A3, EIGHTH, F3, EIGHTH, A3, EIGHTH
    .db G3, EIGHTH, B3, EIGHTH, D4, EIGHTH, G4, EIGHTH, D4, EIGHTH, B3, EIGHTH, G3, EIGHTH, B3, EIGHTH
    .db 0, 0

; The SID's frequency for each note from C2: f * 16777216 / 985248
freq_lo:
    .db $5A, $9C, $E2, $2C, $7B, $CF, $27, $85, $E8, $51, $C0, $37
    .db $B4, $38, $C4, $59, $F7, $9D, $4E, $0A, $D0, $A2, $81, $6D
    .db $67, $70, $89, $B2, $ED, $3B, $9C, $13, $A0, $44, $02, $DA
    .db $CE, $E0, $11, $64, $DA, $76, $39, $26, $40, $89, $04, $B4
freq_hi:
    .db $04, $04, $04, $05, $05, $05, $06, $06, $06, $07, $07, $08
    .db $08, $09, $09, $0A, $0A, $0B, $0C, $0D, $0D, $0E, $0F, $10
    .db $11, $12, $13, $14, $15, $17, $18, $1A, $1B, $1D, $1F, $20
    .db $22, $24, $27, $29, $2B, $2E, $31, $34, $37, $3A, $3E, $41
