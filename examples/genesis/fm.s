; FM: the YM2612 plays a three-channel tune with two instruments set up register by register.
; The 68000 holds the Z80's bus so that it can reach the YM2612 at $A04000 itself. Each
; instrument sets the four operators of a channel (frequency multiple, level, envelope) and
; how they are connected (the algorithm); notes are a block (octave) and an 11-bit frequency
; number, then a key-on. The screen shows each channel's note as it is played.
;
;   necro -t genesis -o fm.bin examples/genesis/fm.s

PLANE_A         equ     $C000
PLANE_B         equ     $E000
SPRITES         equ     $F000
HSCROLL         equ     $F400

FONT_TILE       equ     1               ; tiles 1-59: font
PAL0            equ     $0000           ; lit text
PAL1            equ     $2000           ; dim text

STEP_FRAMES     equ     7               ; frames per sixteenth note
SONG_STEPS      equ     64

                rsset   RAM
frame_count     rs.w    1
tick            rs.w    1
step            rs.w    1
flash           rs.b    4               ; frames left to light each channel's name
notes           rs.b    4               ; the last note of each channel

                dc.l    $00FFFE00, start
                dcb.l   28, fault
                dc.l    vblank          ; $78: level 6, vertical blank
                dc.l    fault
                dcb.l   32, fault

                .cartridge
                .cartridge_title "NECROASSEMBLER FM EXAMPLE"

start:          move.w  #$2700,sr
                move.b  IO_VERSION,d0   ; TMSS: unlock the VDP on consoles that have it
                andi.b  #$0F,d0
                beq.s   .no_tmss
                move.l  #'SEGA',TMSS
.no_tmss:       lea     VDP_DATA,a5
                lea     VDP_CTRL,a6
                move.w  (a6),d0
                lea     vdp_registers(pc),a0
                moveq   #(vdp_registers_end-vdp_registers)/2-1,d1
.reg:           move.w  (a0)+,(a6)
                dbra    d1,.reg
                move.l  #$40000000,(a6)         ; clear VRAM, CRAM and VSRAM
                moveq   #0,d0
                move.w  #$10000/4-1,d1
.vram:          move.l  d0,(a5)
                dbra    d1,.vram
                move.l  #$40000010,(a6)
                moveq   #80/4-1,d1
.vsram:         move.l  d0,(a5)
                dbra    d1,.vsram
                move.l  #$C0000000,(a6)
                lea     palettes(pc),a0
                moveq   #64/2-1,d1
.pal:           move.l  (a0)+,(a5)
                dbra    d1,.pal
                move.w  #FONT_TILE*32,d0
                bsr     vram_write
                lea     font(pc),a0
                moveq   #FONT_CHARS-1,d7
                bsr     load_font
                lea     texts(pc),a1
.text:          move.w  (a1)+,d0
                beq.s   .texts_done
                bsr     print
                bra.s   .text
.texts_done:

; ---------------------------------------------------------------------------------------------
; The YM2612 sits on the Z80's bus. The 68000 asks for that bus (the Z80 stops) and keeps it,
; so the Z80 never runs here. The YM2612's reset line is the Z80's, so it is released too.
; ---------------------------------------------------------------------------------------------
                move.w  #$0100,Z80_BUSREQ       ; request the Z80 bus
                move.w  #$0100,Z80_RESET        ; out of reset: Z80 (stopped) and YM2612
.grant:         btst    #0,Z80_BUSREQ           ; bit 8 of the word: 0 once the bus is ours
                bne.s   .grant

                lea     ym_init(pc),a0          ; global registers
.init:          move.b  (a0)+,d0
                beq.s   .init_done
                move.b  (a0)+,d1
                bsr     ym_write
                bra.s   .init
.init_done:
                lea     piano(pc),a0            ; channel 1: lead, channel 3: chords
                moveq   #0,d4
                bsr     load_patch
                lea     piano(pc),a0
                moveq   #2,d4
                bsr     load_patch
                lea     bass(pc),a0             ; channel 2: bass
                moveq   #1,d4
                bsr     load_patch

                clr.w   step
                clr.w   tick
                clr.w   frame_count
                clr.l   flash
                clr.l   notes
                move.w  #$8174,(a6)             ; display on, vblank interrupt on
                move.w  #$2000,sr

; ---------------------------------------------------------------------------------------------
main:           move.w  frame_count,d0
.wait:          cmp.w   frame_count,d0
                beq.s   .wait

                subq.w  #1,tick
                bpl.s   .same_step
                move.w  #STEP_FRAMES-1,tick
                bsr     play_step
.same_step:     bsr     show_notes
                bra.s   main

; play_step: one byte per channel and step in the song, 0 = nothing new.
play_step:      move.w  step,d5
                lea     melody(pc),a0
                moveq   #0,d4                   ; channel 0-2 (YM2612 channels 1-3)
.channel:       move.b  (a0,d5.w),d2
                beq.s   .no_note
                lea     notes,a1
                move.b  d2,(a1,d4.w)
                lea     flash,a1
                move.b  #6,(a1,d4.w)
                bsr     fm_note
.no_note:       lea     SONG_STEPS(a0),a0
                addq.w  #1,d4
                cmp.w   #3,d4
                bne.s   .channel
                addq.w  #1,d5
                andi.w  #SONG_STEPS-1,d5
                move.w  d5,step
                rts

; ---------------------------------------------------------------------------------------------
; fm_note: d4 = channel (0-2), d2 = note (octave x 12 + semitone; A4 = 57).
;   $28: key on/off: bits 7-4 the operators to key on (4 bits, op4 op3 op2 op1), bits 2-0 the
;        channel (0-2; 4-6 for channels 4-6)
;   $A4+ch: block (octave, bits 5-3) and frequency number bits 10-8; written first, latched
;   $A0+ch: frequency number bits 7-0; writing it applies both
; The frequency number for a semitone is the same in every octave; the block doubles it.
; ---------------------------------------------------------------------------------------------
fm_note:        moveq   #$28,d0                 ; key off: the envelopes go to release
                move.b  d4,d1
                bsr     ym_write
                moveq   #0,d3
                move.b  d2,d3
                divu    #12,d3                  ; d3 = remainder (semitone) : quotient (octave)
                move.l  d3,d2
                swap    d2
                add.w   d2,d2
                lea     fnums(pc),a1
                move.w  (a1,d2.w),d2            ; frequency number
                lsl.w   #3,d3                   ; block in bits 5-3
                move.w  d2,d1
                lsr.w   #8,d1
                or.b    d3,d1
                move.b  #$A4,d0
                add.b   d4,d0
                bsr     ym_write
                move.b  #$A0,d0
                add.b   d4,d0
                move.b  d2,d1
                bsr     ym_write
                moveq   #$28,d0                 ; key on, all four operators
                move.b  d4,d1
                ori.b   #$F0,d1
                bra     ym_write

; ---------------------------------------------------------------------------------------------
; load_patch: a0 = instrument, d4 = channel (0-2). The operator registers are $30-$90 plus
; the channel, plus 0, 4, 8, 12 for operators 1, 3, 2, 4 (in that order). Then $B0+ch
; (feedback, algorithm) and $B4+ch (stereo, LFO sensitivity).
; ---------------------------------------------------------------------------------------------
load_patch:     move.b  #$30,d5
.register:      moveq   #0,d6
.operator:      move.b  d5,d0
                add.b   d6,d0
                add.b   d4,d0
                move.b  (a0)+,d1
                bsr     ym_write
                addq.b  #4,d6
                cmp.b   #16,d6
                bne.s   .operator
                add.b   #$10,d5
                cmp.b   #$A0,d5
                bne.s   .register
                move.b  #$B0,d0
                add.b   d4,d0
                move.b  (a0)+,d1
                bsr     ym_write
                move.b  #$B4,d0
                add.b   d4,d0
                move.b  (a0)+,d1
                ; falls through into ym_write

; ym_write: d0.b = register, d1.b = value, part I (channels 1-3 and the global registers).
; The chip is busy for a while after each write: wait for bit 7 of the status to clear.
ym_write:       btst    #7,YM2612
                bne.s   ym_write
                move.b  d0,YM2612               ; $A04000: register number
.busy:          btst    #7,YM2612
                bne.s   .busy
                move.b  d1,YM2612+1             ; $A04001: value
                rts

; ---------------------------------------------------------------------------------------------
; show_notes: each channel's name, lit for a few frames after a note, and the note's name.
show_notes:     moveq   #0,d4
                move.w  #PLANE_A+(10*64+14)*2,d5
.channel:       move.w  d5,d0
                bsr     vram_write
                lea     flash,a1
                move.w  #PAL1,d1
                tst.b   (a1,d4.w)
                beq.s   .dim
                subq.b  #1,(a1,d4.w)
                move.w  #PAL0,d1
.dim:           move.w  d4,d0                   ; the name: 8 characters from channel_names
                lsl.w   #3,d0
                lea     channel_names(pc),a1
                adda.w  d0,a1
                moveq   #8-1,d3
.name:          moveq   #0,d0
                move.b  (a1)+,d0
                add.w   #FONT_TILE-32,d0
                or.w    d1,d0
                move.w  d0,(a5)
                dbra    d3,.name
                lea     notes,a1                ; the note: two letters and the octave
                moveq   #0,d0
                move.b  (a1,d4.w),d0
                beq.s   .next
                divu    #12,d0
                move.l  d0,d2
                swap    d2                      ; semitone
                add.w   d2,d2
                lea     note_names(pc),a1
                moveq   #0,d3
                move.b  (a1,d2.w),d3
                add.w   #FONT_TILE-32,d3
                move.w  d3,(a5)
                move.b  1(a1,d2.w),d3
                add.w   #FONT_TILE-32,d3
                move.w  d3,(a5)
                add.w   #FONT_TILE+'0'-32,d0    ; octave digit
                move.w  d0,(a5)
.next:          add.w   #3*64*2,d5
                addq.w  #1,d4
                cmp.w   #3,d4
                bne     .channel
                rts

; ---------------------------------------------------------------------------------------------
vram_write:     andi.l  #$FFFF,d0               ; d0.w = VRAM address: set a VRAM write
                lsl.l   #2,d0
                lsr.w   #2,d0
                swap    d0
                ori.l   #$40000000,d0
                move.l  d0,(a6)
                rts

; load_font: a0 = 1-bit font, d7 = characters - 1; set bits become colours 1-4, two rows each.
load_font:
.char:          moveq   #0,d6
.row:           move.b  (a0)+,d1
                move.w  d6,d3
                lsr.w   #1,d3
                addq.w  #1,d3
                moveq   #0,d2
                moveq   #8-1,d4
.pixel:         lsl.l   #4,d2
                add.b   d1,d1
                bcc.s   .clear
                or.b    d3,d2
.clear:         dbra    d4,.pixel
                move.l  d2,(a5)
                addq.w  #1,d6
                cmp.w   #8,d6
                bne.s   .row
                dbra    d7,.char
                rts

; print: a1 = zero-terminated text, d0 = VRAM address of the first cell (palette 0).
; Leaves a1 after the text, at an even address.
print:          bsr     vram_write
                moveq   #0,d0
.char:          move.b  (a1)+,d0
                beq.s   .done
                add.w   #FONT_TILE-32,d0
                move.w  d0,(a5)
                bra.s   .char
.done:          move.l  a1,d0
                addq.l  #1,d0
                andi.w  #$FFFE,d0
                move.l  d0,a1
                rts

vblank:         addq.w  #1,frame_count
                rte
fault:          bra.s   fault

; ---------------------------------------------------------------------------------------------
; YM2612 data
; ---------------------------------------------------------------------------------------------
ym_init:        dc.b    $22,$00                 ; LFO off
                dc.b    $27,$00                 ; timers off, channel 3 in normal mode
                dc.b    $2B,$00                 ; DAC off: channel 6 is FM
                dc.b    $28,$00, $28,$01, $28,$02       ; key off all channels
                dc.b    $28,$04, $28,$05, $28,$06
                dc.b    0
                even

; An instrument: 7 registers x 4 operators (in the order op1, op3, op2, op4), then $B0, $B4.
;   $30 DT/MUL   detune (bits 6-4), frequency multiple (3-0: 0 = x0.5, n = xn)
;   $40 TL       total level, 0 loudest .. 127 silent (0.75 dB steps)
;   $50 RS/AR    rate scaling (7-6), attack rate (4-0, 31 = instant)
;   $60 AM/D1R   decay 1 rate: how fast the level falls to the sustain level
;   $70 D2R      decay 2 rate: how fast it keeps falling after that
;   $80 D1L/RR   sustain level (7-4, 15 = -93 dB) and release rate (3-0, after key off)
;   $90 SSG-EG   looping envelopes, off
;   $B0 FB/ALGO  feedback of op1 on itself (5-3), algorithm (2-0)
;   $B4          bits 7-6: left and right outputs on
; Algorithm 4 is two pairs: op1 modulates op2, op3 modulates op4; op2 and op4 are heard.
; The modulators' levels (TL) and envelopes set the brightness and how it changes.
;                       op1  op3  op2  op4
piano:          dc.b    $01, $01, $01, $04      ; DT/MUL: op4 two octaves up, a bell-like tine
                dc.b    $24, $30, $10, $1C      ; TL: modulators (op1, op3) and carriers
                dc.b    $1F, $1F, $1F, $1F      ; AR: instant attack
                dc.b    $08, $0C, $06, $0A      ; D1R
                dc.b    $02, $04, $02, $04      ; D2R
                dc.b    $25, $35, $16, $27      ; D1L/RR
                dc.b    $00, $00, $00, $00      ; SSG-EG
                dc.b    (3<<3)|4                ; feedback 3, algorithm 4
                dc.b    $C0                     ; both speakers

bass:           dc.b    $00, $01, $01, $01      ; op1 at half the frequency: a deep, round tone
                dc.b    $1A, $7F, $0C, $7F      ; only op1 -> op2 sounds: op3 and op4 silent
                dc.b    $1F, $1F, $1F, $1F
                dc.b    $0E, $00, $08, $00
                dc.b    $04, $00, $03, $00
                dc.b    $2A, $0F, $28, $0F
                dc.b    $00, $00, $00, $00
                dc.b    (6<<3)|4                ; feedback 6 (gritty), algorithm 4
                dc.b    $C0

; Frequency numbers for C to B: f = fnum x 53267 Hz / 2^(21 - block), so A at block 4 is
; 440 Hz. (53267 Hz = the 68000 clock / 144, the chip's sample rate on NTSC.)
fnums:          dc.w    644, 682, 723, 766, 811, 859, 910, 965, 1022, 1083, 1147, 1215

note_names:     dc.b    "C C#D D#E F F#G G#A A#B "
channel_names:  dc.b    "LEAD    BASS    CHORDS  "

; Notes: octave x 12 + semitone.
A_2 equ 2*12+9
B_2 equ 2*12+11
C_3 equ 3*12+0
D_3 equ 3*12+2
E_3 equ 3*12+4
F_3 equ 3*12+5
G_3 equ 3*12+7
A_3 equ 3*12+9
B_3 equ 3*12+11
C_4 equ 4*12+0
D_4 equ 4*12+2
E_4 equ 4*12+4
F_4 equ 4*12+5
G_4 equ 4*12+7
A_4 equ 4*12+9
B_4 equ 4*12+11
C_5 equ 5*12+0
D_5 equ 5*12+2
E_5 equ 5*12+4
F_5 equ 5*12+5
G_5 equ 5*12+7
A_5 equ 5*12+9
C_6 equ 6*12+0

; Four bars of 16 steps (A minor, F, C, G): one list per channel, one line a bar.
melody:         dc.b    A_4,0,C_5,0,E_5,0,A_5,0,G_5,0,E_5,0,C_5,0,D_5,0
                dc.b    C_5,0,A_4,0,F_4,0,A_4,0,C_5,0,F_5,0,E_5,0,C_5,0
                dc.b    E_5,0,G_5,0,C_6,0,G_5,0,E_5,0,C_5,0,D_5,0,E_5,0
                dc.b    D_5,0,B_4,0,G_4,0,B_4,0,D_5,0,0,0,E_5,0,0,0
bass_line:      dc.b    A_2,0,0,0,A_2,0,A_3,0,E_3,0,0,0,A_2,0,0,0
                dc.b    F_3,0,0,0,F_3,0,F_3,0,C_4,0,0,0,F_3,0,0,0
                dc.b    C_3,0,0,0,C_3,0,C_4,0,G_3,0,0,0,C_3,0,0,0
                dc.b    G_3,0,0,0,G_3,0,G_3,0,D_3,0,0,0,B_2,0,0,0
chords:         dc.b    C_4,0,0,0,0,0,0,0,E_4,0,0,0,0,0,0,0
                dc.b    A_3,0,0,0,0,0,0,0,C_4,0,0,0,0,0,0,0
                dc.b    E_4,0,0,0,0,0,0,0,G_4,0,0,0,0,0,0,0
                dc.b    B_3,0,0,0,0,0,0,0,D_4,0,0,0,0,0,0,0

; ---------------------------------------------------------------------------------------------
vdp_registers:  dc.w    $8004, $8134, $8230, $8334, $8407, $8578, $8600
                dc.w    $8700+$0F                       ; backdrop: palette 0, colour 15
                dc.w    $8AFF, $8B00, $8C81, $8D3D, $8E00, $8F02, $9001, $9100, $9200
vdp_registers_end:

palettes:       dc.w    $0000,$0EEE,$0AEE,$06CE,$02AE,0,0,0,0,0,0,0,0,0,0,$0402
                dc.w    $0000,$0866,$0755,$0644,$0533,0,0,0,0,0,0,0,0,0,0,0
                dcb.w   32,0

texts:          dc.w    PLANE_A+(4*64+6)*2
                dc.b    "YM2612: 4-OPERATOR FM SYNTH",0
                even
                dc.w    PLANE_A+(20*64+7)*2
                dc.b    "ALGORITHM 4, 2 INSTRUMENTS",0
                even
                dc.w    0

FONT_CHARS      equ     59
font:   dc.b    $00,$00,$00,$00,$00,$00,$00,$00,$18,$3C,$3C,$18,$18,$00,$18,$00    ;   !
        dc.b    $66,$66,$24,$00,$00,$00,$00,$00,$6C,$6C,$FE,$6C,$FE,$6C,$6C,$00    ; " #
        dc.b    $18,$3E,$60,$3C,$06,$7C,$18,$00,$00,$C6,$CC,$18,$30,$66,$C6,$00    ; $ %
        dc.b    $38,$6C,$38,$76,$DC,$CC,$76,$00,$18,$18,$30,$00,$00,$00,$00,$00    ; & '
        dc.b    $0C,$18,$30,$30,$30,$18,$0C,$00,$30,$18,$0C,$0C,$0C,$18,$30,$00    ; ( )
        dc.b    $00,$66,$3C,$FF,$3C,$66,$00,$00,$00,$18,$18,$7E,$18,$18,$00,$00    ; * +
        dc.b    $00,$00,$00,$00,$00,$18,$18,$30,$00,$00,$00,$7E,$00,$00,$00,$00    ; , -
        dc.b    $00,$00,$00,$00,$00,$18,$18,$00,$06,$0C,$18,$30,$60,$C0,$80,$00    ; . /
        dc.b    $38,$6C,$C6,$D6,$C6,$6C,$38,$00,$18,$38,$18,$18,$18,$18,$7E,$00    ; 0 1
        dc.b    $7C,$C6,$06,$1C,$30,$66,$FE,$00,$7C,$C6,$06,$3C,$06,$C6,$7C,$00    ; 2 3
        dc.b    $1C,$3C,$6C,$CC,$FE,$0C,$1E,$00,$FE,$C0,$C0,$FC,$06,$C6,$7C,$00    ; 4 5
        dc.b    $38,$60,$C0,$FC,$C6,$C6,$7C,$00,$FE,$C6,$0C,$18,$30,$30,$30,$00    ; 6 7
        dc.b    $7C,$C6,$C6,$7C,$C6,$C6,$7C,$00,$7C,$C6,$C6,$7E,$06,$0C,$78,$00    ; 8 9
        dc.b    $00,$18,$18,$00,$00,$18,$18,$00,$00,$18,$18,$00,$00,$18,$18,$30    ; : ;
        dc.b    $06,$0C,$18,$30,$18,$0C,$06,$00,$00,$00,$7E,$00,$00,$7E,$00,$00    ; < =
        dc.b    $60,$30,$18,$0C,$18,$30,$60,$00,$7C,$C6,$0C,$18,$18,$00,$18,$00    ; > ?
        dc.b    $7C,$C6,$DE,$DE,$DE,$C0,$78,$00,$38,$6C,$C6,$FE,$C6,$C6,$C6,$00    ; @ A
        dc.b    $FC,$66,$66,$7C,$66,$66,$FC,$00,$3C,$66,$C0,$C0,$C0,$66,$3C,$00    ; B C
        dc.b    $F8,$6C,$66,$66,$66,$6C,$F8,$00,$FE,$62,$68,$78,$68,$62,$FE,$00    ; D E
        dc.b    $FE,$62,$68,$78,$68,$60,$F0,$00,$3C,$66,$C0,$C0,$CE,$66,$3A,$00    ; F G
        dc.b    $C6,$C6,$C6,$FE,$C6,$C6,$C6,$00,$3C,$18,$18,$18,$18,$18,$3C,$00    ; H I
        dc.b    $1E,$0C,$0C,$0C,$CC,$CC,$78,$00,$E6,$66,$6C,$78,$6C,$66,$E6,$00    ; J K
        dc.b    $F0,$60,$60,$60,$62,$66,$FE,$00,$C6,$EE,$FE,$FE,$D6,$C6,$C6,$00    ; L M
        dc.b    $C6,$E6,$F6,$DE,$CE,$C6,$C6,$00,$7C,$C6,$C6,$C6,$C6,$C6,$7C,$00    ; N O
        dc.b    $FC,$66,$66,$7C,$60,$60,$F0,$00,$7C,$C6,$C6,$C6,$C6,$CE,$7C,$0E    ; P Q
        dc.b    $FC,$66,$66,$7C,$6C,$66,$E6,$00,$3C,$66,$30,$18,$0C,$66,$3C,$00    ; R S
        dc.b    $7E,$7E,$5A,$18,$18,$18,$3C,$00,$C6,$C6,$C6,$C6,$C6,$C6,$7C,$00    ; T U
        dc.b    $C6,$C6,$C6,$C6,$C6,$6C,$38,$00,$C6,$C6,$C6,$D6,$D6,$FE,$6C,$00    ; V W
        dc.b    $C6,$C6,$6C,$38,$6C,$C6,$C6,$00,$66,$66,$66,$3C,$18,$18,$3C,$00    ; X Y
        dc.b    $FE,$C6,$8C,$18,$32,$66,$FE,$00                                    ; Z
                even
