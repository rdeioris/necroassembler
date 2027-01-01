; Bomberpunk's sound program for the Super Nintendo, for the SPC700: the two songs of the Neo Geo's version, on six
; of the chip's eight voices with its echo, and the effects on the other two.
;
; A command comes in port 1, and its number, which is another each time, in port 0, where the answer goes:
; $10 the title's song, $11 the match's, $12 silence, $13 faster from here, $20-$27 a drum or an effect.

seq     = $00                   ; the number of the last command
playing = $01
ticks   = $02                   ; to the next step
length  = $03                   ; ticks in a step
new     = $04                   ; the voices with a new note
track   = $05
held    = $06                   ; ticks for which the hat leaves its voice to an effect
song    = $08                   ; the tracks being played
from    = $0A                   ; a track's place in its data
freq    = $0C
low     = $10                   ; eight tracks: the place, low and high, and the steps its note has left
high    = $18
left    = $20

DSP     = $F2                   ; a register's number, and then its value
DATA    = $F3
ECHO    = $D000                 ; 12 KB of delay: 96 ms
TRACKS  = 8

        .spc700
        .logical $0200
code:   mov x, #$EF
        mov sp, x
        mov $F1, #0             ; the timers off
        mov y, #0               ; the echo's memory starts with anything in it
        mov a, #0
        mov from, a
        mov from+1, #ECHO >> 8
.clear: mov [from]+y, a
        inc y
        bne .clear
        inc from+1
        bne .clear
        mov x, #0
.dsp:   mov a, !setup+x
        mov DSP, a
        mov a, !setup+1+x
        mov DATA, a
        inc x
        inc x
        cmp x, #setup_end - setup
        bne .dsp
        mov a, #0
        mov seq, a
        mov playing, a
        mov held, a
        mov $F4, a              ; ready
        mov $FA, #120           ; timer 0: 8000 Hz / 120, a tick each 15 ms
        mov $F1, #$01

loop:   mov a, $F4
        cmp a, seq
        beq .time
        mov seq, a
        mov a, $F5
        call obey
        mov $F4, seq
.time:  mov a, $FD              ; the ticks since it was last read
        beq loop
        mov a, held
        beq .free
        dec held
.free:  mov a, playing
        beq loop
        call tick
        jmp !loop

obey:   cmp a, #$20
        bcs .effect
        cmp a, #$10
        beq .title
        cmp a, #$11
        beq .battle
        cmp a, #$13
        beq .faster
        mov playing, #0
        mov DSP, #$5C           ; KOFF: the song's voices fade
        mov DATA, #$3F
        ret
.faster: mov length, #5
        ret
.title: mov song, #<title_tracks
        mov song+1, #>title_tracks
        mov length, #9
        bra .start
.battle: mov song, #<battle_tracks
        mov song+1, #>battle_tracks
        mov length, #7
.start: mov x, #0
.track: call rewind
        mov a, #1               ; its first note comes with the first step
        mov left+x, a
        inc x
        cmp x, #TRACKS
        bne .track
        mov ticks, #1
        mov playing, #1
        ret
; An effect, in the last voice, or for the short ones in the hat's
.effect: and a, #7
        mov x, #7
        cmp a, #3               ; the blast
        beq .play
        cmp a, #6               ; and a death
        beq .play
        mov x, #6
        mov held, #20
.play:  mov new, #0
        call sample
        jmp !key_on

; Track X from its beginning
rewind: mov a, x
        asl a
        mov y, a
        mov a, [song]+y
        mov low+x, a
        inc y
        mov a, [song]+y
        mov high+x, a
        ret

tick:   dec ticks
        beq .step
        ret
.step:  mov ticks, length
        mov new, #0
        mov x, #TRACKS - 1
.track: dec left+x
        bne .same
        mov a, low+x
        mov from, a
        mov a, high+x
        mov from+1, a
        mov y, #0
        mov a, [from]+y
        cmp a, #$FF
        bne .read
        call rewind             ; the end: over again
        mov a, low+x
        mov from, a
        mov a, high+x
        mov from+1, a
        mov y, #0
.read:  inc y
        mov a, [from]+y
        mov left+x, a
        mov a, low+x
        clrc
        adc a, #2
        mov low+x, a
        mov a, high+x
        adc a, #0
        mov high+x, a
        dec y
        mov a, [from]+y
        beq .same
        mov track, x
        cmp x, #5
        bcs .drum
        call note
        bra .next
; The kick and the snare share a voice, and the hat's has the effects too
.drum:  mov a, x
        setc
        sbc a, #5
        mov x, #5
        cmp a, #2
        bne .hit
        mov y, held
        bne .next
        mov x, #6
.hit:   call sample
.next:  mov x, track
.same:  dec x
        bpl .track

; Starts the voices in `new`
key_on: mov a, new
        beq .none
        mov DSP, #$5C
        mov DATA, #0
        nop
        nop
        mov DSP, #$4C
        mov DATA, new
.none:  ret

; Voice X is about to start: its bit goes in `new`, and what it was playing stops
take:   mov a, !bits+x
        or a, new
        mov new, a
        mov DSP, #$5C
        mov DATA, new
        ret
bits:   .db 1, 2, 4, 8, 16, 32, 64, 128

; Drum or effect A in voice X
sample: push a
        call take
        mov a, x
        xcn a
        or a, #4                ; its sample: the four waves come first
        mov DSP, a
        pop a
        mov y, a
        clrc
        adc a, #4
        mov DATA, a
        mov a, x
        xcn a
        mov DSP, a              ; the sides' volumes
        mov a, !loudness+y
        mov DATA, a
        inc DSP
        mov DATA, a
        ret
loudness: .db $38, $30, $18, $54, $38, $34, $40, $48

; Note A, $10 * octave + 0 (C) to 11 (B), in voice X
note:   push a
        call take
        pop a
        push a
        and a, #15
        asl a
        mov y, a
        mov a, !pitches+y
        mov freq, a
        mov a, !pitches+1+y
        mov freq+1, a
        pop a
        xcn a
        and a, #7
        mov y, a                ; down from octave 7, a half for each
.octave: cmp y, #7
        beq .set
        lsr freq+1
        ror freq
        inc y
        bra .octave
.set:   mov a, x
        xcn a
        or a, #2
        mov DSP, a
        mov DATA, freq
        inc DSP
        mov DATA, freq+1
        ret

; Octave 7 on a wave of 32 samples: frequency * 32 * 4096 / 32000
pitches: .dw 8573,9082,9623,10195,10801,11443,12124,12845,13608,14418,15275,16183

; The chip's registers, each with its value
setup:  .db $6C, $20            ; out of reset, and the echo doesn't write yet
        .db $5C, $FF, $5C, 0, $4C, 0
        .db $0C, $62, $1C, $62  ; the volume
        .db $5D, directory >> 8
        .db $2D, 0, $3D, 0      ; no modulation, no noise
        .db $4D, $1E            ; the voices that echo: the chords, the lead and the arpeggio
        .db $6D, ECHO >> 8, $7D, 6, $0D, $48, $2C, $28, $3C, $28
        .db $0F, $7F, $1F, 0, $2F, 0, $3F, 0, $4F, 0, $5F, 0, $6F, 0, $7F, 0
        ; each voice: its sides, its sample, and its envelope
        .db $00, $38, $01, $38, $04, 0, $05, $CF, $06, $6E
        .db $10, $18, $11, $0E, $14, 1, $15, $C9, $16, $C8
        .db $20, $0E, $21, $18, $24, 1, $25, $C9, $26, $C8
        .db $30, $20, $31, $20, $34, 2, $35, $CD, $36, $8C
        .db $40, $0F, $41, $14, $44, 3, $45, $AF, $46, $32
        .db $50, 0, $51, 0, $52, 0, $53, 8, $55, 0, $57, $7F
        .db $60, 0, $61, 0, $62, 0, $63, 8, $65, 0, $67, $7F
        .db $70, 0, $71, 0, $72, 0, $73, 8, $75, 0, $77, $7F
        .db $6C, 0              ; the echo on
setup_end:

; The songs, both in E minor: the data of the bass, two chords, the lead, the arpeggio, the kick, the snare and the
; hat. A track is pairs of bytes, a note (0 a rest) and how many steps it lasts, and starts over at an $FF
battle_tracks: .dw battle_bass, battle_low, battle_high, battle_lead, battle_arp, battle_kick, battle_snare, battle_hat
title_tracks: .dw title_bass, battle_low, battle_high, title_lead, battle_arp, title_kick, title_snare, title_hat

; A bar of the bass from its root
        .macro bar root
        .db \root,2, \root,1, \root+$10,1, \root,2, \root,1, \root+$10,1, \root,2, \root+$10,2, \root,2, \root+$10,2
        .endm
battle_bass:
        bar $24
        bar $24
        bar $20
        bar $22
        bar $24
        bar $27
        bar $20
        .db $1B,2,$1B,1,$2B,1,$1B,2,$1B,1,$2B,1, $2B,2,$2B,2,$27,1,$26,1,$24,1,$22,1
        .db $FF
title_bass:
        .db $24,16, $24,16, $20,16, $22,16, $24,16, $27,16, $20,16, $1B,16, $FF

battle_low:
        .db $37,16, $37,16, $37,16, $39,16, $37,16, $37,16, $37,16, $36,16, $FF
battle_high:
        .db $3B,16, $3B,16, $40,16, $42,16, $3B,16, $42,16, $40,16, $3B,16, $FF

battle_lead:
        .db $54,3,$52,1,$4B,2,$54,2, $57,4,$56,2,$52,2
        .db $54,6,$4B,2, $49,2,$4B,2,$52,4
        .db $54,3,$52,1,$4B,2,$54,2, $57,4,$59,2,$57,2
        .db $56,6,$52,2, $4B,2,$52,2,$56,4
        .db $5B,3,$59,1,$57,2,$54,2, $57,4,$54,2,$52,2
        .db $57,3,$56,1,$52,2,$4B,2, $52,8
        .db $54,2,$57,2,$54,2,$50,2, $4B,2,$50,2,$54,4
        .db $53,4,$56,4, $5B,6,0,2
        .db $FF
title_lead:
        .db 0,16, $4B,4,$52,4,$54,8, $57,8,$54,8, $56,12,$52,4
        .db $54,16, $52,8,$4B,8, $50,8,$54,8, $53,8,0,8, $FF

; The chords' notes, one a step, four times each
        .macro chord first, second, third, fourth
        .rept 4
        .db \first,1,\second,1,\third,1,\fourth,1
        .endr
        .endm
battle_arp:
        chord $44,$47,$4B,$54
        chord $44,$47,$4B,$54
        chord $40,$44,$47,$50
        chord $42,$46,$49,$52
        chord $44,$47,$4B,$54
        chord $47,$4B,$52,$57
        chord $40,$44,$47,$50
        chord $3B,$43,$46,$4B
        .db $FF
battle_kick:
        .rept 3
        .db 1,4,1,4,1,4,1,2,1,2
        .endr
        .db 1,4,1,4,1,3,1,3,1,2, $FF
battle_snare:
        .rept 3
        .db 0,4,1,8,1,4
        .endr
        .db 0,4,1,6,1,2,1,2,1,1,1,1, $FF
battle_hat:
        .db 1,1,1,1,1,2,1,2,1,2, $FF
title_kick:
        .db 1,8,1,8, 1,8,1,6,1,2, $FF
title_snare:
        .db 0,8,1,8, $FF
title_hat:
        .db 0,2,1,2, $FF

        .align 256
directory:
        .include "samples.inc"
brr:    .incbin "samples.brr"
        .goto $7A00             ; 30 KB in all
        .endlogical
        .p816
