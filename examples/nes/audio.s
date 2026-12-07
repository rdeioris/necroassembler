; Audio: a four-bar tune on the APU's two pulse channels, the triangle and the noise channel.
; The sound hardware is inside the CPU (the 2A03's APU at $4000-$4017): each channel has a
; timer period that sets the pitch and a length counter / envelope that shapes the volume.
; A step sequencer in the main loop plays one row of the song every 8 frames; the lights show
; which channels were just triggered and the arrow follows the song.
;
;   necro -t nes -o audio.nes examples/nes/audio.s

.cartridge
.cartridge_prg_roms 1           ; 16 KiB of program at $C000
.cartridge_chr_roms 1           ; 8 KiB of tiles

.org $C000

ptr     = $00                   ; pointer for draw_text
frame   = $02                   ; incremented by the NMI
step    = $03                   ; row of the song, 0-31
timer   = $04                   ; frames until the next row
lights  = $05                   ; 4 bytes: frames each channel's light stays on
oam     = $0200                 ; sprite table copy, sent to the PPU by the NMI

FRAMES_PER_STEP = 8             ; 60 / 8 = 7.5 eighth notes a second: 112 beats a minute
STEPS           = 32            ; 4 bars of 8 eighth notes

; Notes of the period table (the C major scale; periods = 1789773 / (16 x Hz) - 1)
N_F2  = 1                       ;   87.31 Hz
N_G2  = 2                       ;   98.00 Hz
N_A2  = 3                       ;  110.00 Hz
N_B2  = 4                       ;  123.47 Hz
N_C3  = 5                       ;  130.81 Hz
N_D3  = 6                       ;  146.83 Hz
N_E3  = 7                       ;  164.81 Hz
N_F3  = 8                       ;  174.61 Hz
N_G3  = 9                       ;  196.00 Hz
N_A3  = 10                      ;  220.00 Hz
N_B3  = 11                      ;  246.94 Hz
N_C4  = 12                      ;  261.63 Hz
N_D4  = 13                      ;  293.66 Hz
N_E4  = 14                      ;  329.63 Hz
N_F4  = 15                      ;  349.23 Hz
N_G4  = 16                      ;  392.00 Hz
N_A4  = 17                      ;  440.00 Hz
N_B4  = 18                      ;  493.88 Hz
N_C5  = 19                      ;  523.25 Hz
N_D5  = 20                      ;  587.33 Hz
N_E5  = 21                      ;  659.26 Hz
N_F5  = 22                      ;  698.46 Hz
__    = 0                       ; nothing new on this channel
KICK  = 1                       ; noise channel drums
SNARE = 2
HAT   = 3

; A string for draw_text: the PPU address of its first character, high byte first (the order
; PPUADDR wants), then the characters (tile number = ASCII code), then 0. Columns 32-63 are in
; nametable 1 ($2400), to the right of nametable 0 ($2000).
.macro text row, col, str
    .db >($2000 + (col / 32) * $400 + row * 32 + col % 32), <($2000 + row * 32 + col % 32)
    .db str, 0
.endmacro

reset:
    SEI                         ; mask IRQs while we set up
    CLD                         ; the 2A03 has no decimal mode, but be tidy
    LDX #$40
    STX JOY2                    ; $4017 = $40: APU frame counter IRQ off
    LDX #$FF
    TXS                         ; stack at $01FF
    INX                         ; X = 0
    STX PPUCTRL                 ; no NMI yet
    STX PPUMASK                 ; rendering off: the PPU memory is ours to write
    STX DMC_FREQ                ; no DMC IRQ

    ; The PPU ignores PPUCTRL/PPUMASK/PPUSCROLL/PPUADDR writes for about 30000 cycles after
    ; power on: wait for two vertical blanks (bit 7 of PPUSTATUS), clearing RAM in between.
    BIT PPUSTATUS               ; reading PPUSTATUS clears a stale vblank flag
.vblank1:
    BIT PPUSTATUS               ; BIT copies bit 7 into N
    BPL .vblank1
    TXA                         ; A = 0
.clear_ram:
    STA $0000,X
    STA $0100,X
    STA $0300,X
    STA $0400,X
    STA $0500,X
    STA $0600,X
    STA $0700,X
    INX
    BNE .clear_ram
    LDA #$FF                    ; the OAM copy at $0200: Y = $FF puts a sprite below the screen
.clear_oam:
    STA oam,X
    INX
    BNE .clear_oam
.vblank2:
    BIT PPUSTATUS
    BPL .vblank2

    JSR load_palettes
    JSR clear_nametables
    LDA #<texts
    STA ptr
    LDA #>texts
    STA ptr+1
    JSR draw_text
    LDA #$22                    ; a row of 32 dots, one per step of the song, at row 20
    STA PPUADDR
    LDA #$80
    STA PPUADDR
    LDA #$82
    LDX #STEPS
.dots:
    STA PPUDATA
    DEX
    BNE .dots

    ; ---- the APU
    LDA #%00001111              ; SND_CHN: enable noise, triangle, pulse 2 and pulse 1
    STA SND_CHN
    LDA #%00001000              ; sweep units off. Negate on and shift 0 matters: even with the
    STA SQ1_SWEEP               ; sweep off, a pulse channel is silenced when its sweep target
    STA SQ2_SWEEP               ; (period + period >> shift) passes $7FF, i.e. low notes
    LDA #1
    STA timer                   ; play the first row right away

    BIT PPUSTATUS
    LDA #0
    STA PPUSCROLL
    STA PPUSCROLL
    LDA #%10000000              ; NMI on
    STA PPUCTRL
    LDA #%00011110              ; background and sprites on
    STA PPUMASK

main:
    LDA frame
.wait:
    CMP frame                   ; one pass per frame
    BEQ .wait

    LDX #3                      ; the lights fade: count each one down to 0
.fade:
    LDA lights,X
    BEQ .off
    DEC lights,X
.off:
    DEX
    BPL .fade

    DEC timer
    BNE .cursor
    LDA #FRAMES_PER_STEP
    STA timer
    JSR play_step
    INC step
    LDA step
    AND #STEPS - 1              ; loop the song
    STA step

.cursor:
    LDA #20 * 8 - 9             ; sprite 0: the arrow over the current step (row 19)
    STA oam+0
    LDA #$83
    STA oam+1
    LDA #0
    STA oam+2
    LDA step
    ASL
    ASL
    ASL                         ; x = step * 8
    STA oam+3
    JMP main

; Plays row step of the song: up to one new note on each channel.
play_step:
    LDA step
    ASL
    ASL                         ; 4 bytes a row
    TAY

    ; pulse 1, the melody: 50% duty, an envelope that decays in about a quarter of a second
    LDA song,Y
    BEQ .pulse2
    ASL
    TAX                         ; X = note * 2: index into periods
    LDA #%10000011              ; duty 10 (50%), length counter on, envelope (not constant
    STA SQ1_VOL                 ; volume), envelope period 3: 15 steps of 4/240 s
    LDA periods,X
    STA SQ1_LO                  ; timer period, low 8 bits
    LDA periods+1,X
    ORA #%00001000              ; length counter index 1 (254 frames), timer bits 10-8. Writing
    STA SQ1_HI                  ; SQ1_HI restarts the envelope: the note starts
    LDA #6
    STA lights+0

.pulse2:
    ; pulse 2, the harmony: 25% duty (a thinner sound) and a slower decay, so it rings longer
    LDA song+1,Y
    BEQ .triangle
    ASL
    TAX
    LDA #%01000110              ; duty 01 (25%), envelope period 6
    STA SQ2_VOL
    LDA periods,X
    STA SQ2_LO
    LDA periods+1,X
    ORA #%00001000
    STA SQ2_HI
    LDA #6
    STA lights+1

.triangle:
    ; triangle, the bass: no volume control, only on or off. The linear counter stops the note
    ; after 40 quarter frames (1/6 s). With the same period the triangle sounds an octave lower
    ; than a pulse channel: its waveform has 32 steps instead of 16.
    LDA song+2,Y
    BEQ .noise
    ASL
    TAX
    LDA #40                     ; bit 7 = 0: the counters run; 6-0: linear counter reload
    STA TRI_LINEAR
    LDA periods,X
    STA TRI_LO
    LDA periods+1,X
    ORA #%00001000              ; writing TRI_HI reloads the linear counter
    STA TRI_HI
    LDA #6
    STA lights+2

.noise:
    ; noise, the drums: a period index (pitch of the hiss) and an envelope per drum
    LDX song+3,Y
    BEQ .done
    LDA drum_envelope,X
    STA NOISE_VOL
    LDA drum_period,X
    STA NOISE_LO
    LDA #%00001000              ; length counter index 1; restarts the envelope
    STA NOISE_HI
    LDA #6
    STA lights+3
.done:
    RTS

; The vertical blank interrupt: sprite DMA, the four lights, the scroll.
nmi:
    PHA
    TXA
    PHA
    LDA #0
    STA OAMADDR
    LDA #>oam
    STA OAMDMA
    LDX #0
.light:
    LDA light_hi,X              ; the lights are at column 6 of rows 10, 12, 14, 16
    STA PPUADDR
    LDA light_lo,X
    STA PPUADDR
    LDA #$80
    LDY lights,X
    BEQ .dark
    LDA #$81
.dark:
    STA PPUDATA
    INX
    CPX #4
    BNE .light
    LDA #0
    STA PPUSCROLL
    STA PPUSCROLL
    INC frame
    PLA
    TAX
    PLA
irq:
    RTI

; Copies the 32 bytes at palettes to the PPU's palette RAM ($3F00-$3F1F).
load_palettes:
    LDA #$3F
    STA PPUADDR                 ; PPUADDR takes the high byte first...
    LDA #$00
    STA PPUADDR                 ; ...then the low byte
    LDX #0
.copy:
    LDA palettes,X
    STA PPUDATA                 ; each write advances the address by 1 (PPUCTRL bit 2 = 0)
    INX
    CPX #32
    BNE .copy
    RTS

; Fills nametables 0 and 1 ($2000-$27FF: tiles and attribute tables) with 0.
clear_nametables:
    LDA #$20
    STA PPUADDR
    LDA #$00
    STA PPUADDR
    LDX #0
    LDY #8                      ; 8 x 256 bytes
.fill:
    STA PPUDATA
    INX
    BNE .fill
    DEY
    BNE .fill
    RTS

; Writes a list of strings made with the text macro, ended by a 0 byte; ptr points at it.
draw_text:
    LDY #0
    LDA (ptr),Y                 ; high byte of the address, or 0 at the end of the list
    BEQ .done
    STA PPUADDR
    INY
    LDA (ptr),Y
    STA PPUADDR
.char:
    INY
    LDA (ptr),Y
    BEQ .next
    STA PPUDATA                 ; consecutive characters: the address advances by itself
    JMP .char
.next:
    INY                         ; step over the 0 and move the pointer past the string
    TYA
    CLC
    ADC ptr
    STA ptr
    BCC draw_text
    INC ptr+1
    JMP draw_text
.done:
    RTS

light_hi:
    .db >$2146, >$2186, >$21C6, >$2206
light_lo:
    .db <$2146, <$2186, <$21C6, <$2206

drum_envelope:                  ; NOISE_VOL: envelope period (decay speed)
    .db 0, %00000010, %00000011, %00000000
drum_period:                    ; NOISE_LO: period index (0 high hiss - 15 low rumble)
    .db 0, 12, 6, 1

; The song: 32 rows of melody, harmony, bass (triangle), drum; two rows a line.
song:
    .db N_E4, N_C4, N_C3, KICK,  N_G4, __,   __,   HAT      ; bar 1: C
    .db N_C5, __,   N_C4, SNARE, N_G4, __,   __,   HAT
    .db N_E4, N_E4, N_G3, KICK,  N_G4, __,   __,   HAT
    .db N_C5, __,   N_C4, SNARE, N_D5, __,   __,   HAT
    .db N_E5, N_C4, N_A2, KICK,  __,   __,   __,   HAT      ; bar 2: Am
    .db N_C5, __,   N_A3, SNARE, __,   __,   __,   HAT
    .db N_A4, N_E4, N_E3, KICK,  __,   __,   __,   HAT
    .db N_C5, __,   N_A3, SNARE, N_B4, __,   __,   HAT
    .db N_A4, N_A3, N_F2, KICK,  N_C5, __,   __,   HAT      ; bar 3: F
    .db N_F5, __,   N_F3, SNARE, N_C5, __,   __,   HAT
    .db N_A4, N_C4, N_C3, KICK,  N_C5, __,   __,   HAT
    .db N_F5, __,   N_F3, SNARE, N_E5, __,   __,   HAT
    .db N_D5, N_B3, N_G2, KICK,  __,   __,   __,   HAT      ; bar 4: G
    .db N_B4, __,   N_G3, SNARE, __,   __,   __,   HAT
    .db N_G4, N_D4, N_D3, KICK,  N_A4, __,   __,   HAT
    .db N_B4, __,   N_G3, SNARE, N_D5, __,   __,   SNARE

; Timer periods of the notes, 11 bits
periods:
    .dw 0                       ; 0: no note
    .dw 1280, 1140, 1016, 905, 854, 761, 678; F2 G2 A2 B2 C3 D3 E3
    .dw 640, 570, 507, 452, 427, 380, 338   ; F3 G3 A3 B3 C4 D4 E4
    .dw 319, 284, 253, 225, 213, 189, 169   ; F4 G4 A4 B4 C5 D5 E5
    .dw 159                                 ; F5

texts:
    text  4,  9, "AUDIO: THE APU"
    text  6,  8, "C - AM - F - G"
    text 10,  8, "PULSE 1  MELODY"
    text 12,  8, "PULSE 2  HARMONY"
    text 14,  8, "TRIANGLE BASS"
    text 16,  8, "NOISE    DRUMS"
    .db 0

palettes:
    .db $0F, $30, $28, $10      ; background 0: white text, yellow lights, grey rings and dots
    .db $0F, $30, $10, $00
    .db $0F, $30, $10, $00
    .db $0F, $30, $10, $00
    .db $0F, $28, $10, $00      ; sprite 0: the yellow arrow
    .db $0F, $30, $10, $00
    .db $0F, $30, $10, $00
    .db $0F, $30, $10, $00

.goto $FFFA
    .dw nmi, reset, irq

; ----------------------------------------------------------------------------------------------
; CHR ROM: 8 KiB of tiles, 16 bytes each: 8 bytes of bit 0 of each row (left pixel = bit 7),
; then 8 bytes of bit 1. Tiles $20-$5A are the font, so a character's tile is its ASCII code.
; ----------------------------------------------------------------------------------------------
.org $0000 $1FFF

; A font glyph: one bit plane, drawn in colour 1.
.macro glyph r0, r1, r2, r3, r4, r5, r6, r7
    .db r0, r1, r2, r3, r4, r5, r6, r7
    .db 0, 0, 0, 0, 0, 0, 0, 0
.endmacro

.goto $02D0                   ; tile $2D = '-'
    glyph $00,$00,$00,$7C,$00,$00,$00,$00   ; -
.goto $0310                   ; tile $31 = '1'
    glyph $10,$30,$10,$10,$10,$10,$38,$00   ; 1
    glyph $38,$44,$04,$18,$20,$40,$7C,$00   ; 2
.goto $03A0                   ; tile $3A = ':'
    glyph $00,$30,$30,$00,$30,$30,$00,$00   ; :
.goto $0410                   ; tile $41 = 'A'
    glyph $38,$44,$44,$7C,$44,$44,$44,$00   ; A
    glyph $78,$44,$44,$78,$44,$44,$78,$00   ; B
    glyph $38,$44,$40,$40,$40,$44,$38,$00   ; C
    glyph $70,$48,$44,$44,$44,$48,$70,$00   ; D
    glyph $7C,$40,$40,$78,$40,$40,$7C,$00   ; E
    glyph $7C,$40,$40,$78,$40,$40,$40,$00   ; F
    glyph $38,$44,$40,$5C,$44,$44,$3C,$00   ; G
    glyph $44,$44,$44,$7C,$44,$44,$44,$00   ; H
    glyph $38,$10,$10,$10,$10,$10,$38,$00   ; I
.goto $04C0                   ; tile $4C = 'L'
    glyph $40,$40,$40,$40,$40,$40,$7C,$00   ; L
    glyph $44,$6C,$54,$54,$44,$44,$44,$00   ; M
    glyph $44,$44,$64,$54,$4C,$44,$44,$00   ; N
    glyph $38,$44,$44,$44,$44,$44,$38,$00   ; O
    glyph $78,$44,$44,$78,$40,$40,$40,$00   ; P
.goto $0520                   ; tile $52 = 'R'
    glyph $78,$44,$44,$78,$50,$48,$44,$00   ; R
    glyph $3C,$40,$40,$38,$04,$04,$78,$00   ; S
    glyph $7C,$10,$10,$10,$10,$10,$10,$00   ; T
    glyph $44,$44,$44,$44,$44,$44,$38,$00   ; U
.goto $0590                   ; tile $59 = 'Y'
    glyph $44,$44,$28,$10,$10,$10,$10,$00   ; Y

.goto $0800                   ; tile $80
; tile $80: a channel light, off
;   ..3333..
;   .3....3.
;   3......3
;   3......3
;   3......3
;   3......3
;   .3....3.
;   ..3333..
    .db $3C,$42,$81,$81,$81,$81,$42,$3C   ; plane 0
    .db $3C,$42,$81,$81,$81,$81,$42,$3C   ; plane 1
; tile $81: a channel light, on
;   ..3333..
;   .322223.
;   32222223
;   32222223
;   32222223
;   32222223
;   .322223.
;   ..3333..
    .db $3C,$42,$81,$81,$81,$81,$42,$3C   ; plane 0
    .db $3C,$7E,$FF,$FF,$FF,$FF,$7E,$3C   ; plane 1
; tile $82: a step of the song
;   ........
;   ........
;   ........
;   ...33...
;   ...33...
;   ........
;   ........
;   ........
    .db $00,$00,$00,$18,$18,$00,$00,$00   ; plane 0
    .db $00,$00,$00,$18,$18,$00,$00,$00   ; plane 1
; tile $83: the cursor, an arrow pointing down
;   ........
;   .111111.
;   .111111.
;   ..1111..
;   ..1111..
;   ...11...
;   ...11...
;   ........
    .db $00,$7E,$7E,$3C,$3C,$18,$18,$00   ; plane 0
    .db $00,$00,$00,$00,$00,$00,$00,$00   ; plane 1
