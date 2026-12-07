; Audio: a four-channel tune on the SN76489 PSG, with a level meter per channel.
; The PSG (three square waves and a noise channel, in the VDP) is written by the 68000 at
; $C00011: a tone is a 10-bit period, a volume a 4-bit attenuation. A step sequencer run once a
; frame starts notes; each channel's volume then fades out, and the bars show the levels.
;
;   necro -t genesis -o audio.bin examples/genesis/audio.s

PLANE_A         equ     $C000
PLANE_B         equ     $E000
SPRITES         equ     $F000
HSCROLL         equ     $F400

FONT_TILE       equ     1               ; tiles 1-59: font
BAR_TILE        equ     60              ; one segment of a level bar

STEP_FRAMES     equ     7               ; frames per sixteenth note: about 128 BPM
SONG_STEPS      equ     64              ; four bars

                rsset   RAM
frame_count     rs.w    1
tick            rs.w    1               ; frames left in this step
step            rs.w    1               ; 0..SONG_STEPS-1
levels          rs.b    4               ; volume of each channel, 15 loudest .. 0 off

                dc.l    $00FFFE00, start
                dcb.l   28, fault
                dc.l    vblank          ; $78: level 6, vertical blank
                dc.l    fault
                dcb.l   32, fault

                .cartridge
                .cartridge_title "NECROASSEMBLER AUDIO EXAMPLE"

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
                lea     bar_tile(pc),a0         ; BAR_TILE follows the font
                moveq   #8-1,d1
.bar:           move.l  (a0)+,(a5)
                dbra    d1,.bar

                lea     texts(pc),a1
.text:          move.w  (a1)+,d0
                beq.s   .texts_done
                bsr     print
                bra.s   .text
.texts_done:

; Silence the PSG: the volume of each channel is unknown at power on. A volume byte is
; %1 cc 1 vvvv: channel cc, attenuation vvvv in 2 dB steps (15 = off).
                move.b  #$9F,PSG                ; channel 0 off
                move.b  #$BF,PSG                ; channel 1
                move.b  #$DF,PSG                ; channel 2
                move.b  #$FF,PSG                ; channel 3 (noise)

                clr.l   levels
                clr.w   step
                clr.w   tick
                clr.w   frame_count
                move.w  #$8174,(a6)             ; display on, vblank interrupt on
                move.w  #$2000,sr

; ---------------------------------------------------------------------------------------------
main:           move.w  frame_count,d0          ; one pass a frame
.wait:          cmp.w   frame_count,d0
                beq.s   .wait

                subq.w  #1,tick
                bpl.s   .same_step
                move.w  #STEP_FRAMES-1,tick
                bsr     play_step
.same_step:     bsr     envelopes
                bsr     draw_bars
                bra.s   main

; ---------------------------------------------------------------------------------------------
; play_step: starts the notes of the current step. Each channel has its own list of 64 bytes:
; a note number (0 = nothing new), or for the drums 1 = hi-hat, 2 = snare.
; ---------------------------------------------------------------------------------------------
play_step:      move.w  step,d5
                lea     levels,a3
                moveq   #0,d1                   ; tone channels 0-2
                lea     melody(pc),a0
.channel:       move.b  (a0,d5.w),d2
                beq.s   .no_note
                bsr     tone
                move.b  start_levels(pc,d1.w),(a3,d1.w)
.no_note:       lea     SONG_STEPS(a0),a0       ; the next channel's list follows
                addq.w  #1,d1
                cmp.w   #3,d1
                bne.s   .channel

; The noise channel: %11100fnn, f = 1 white noise, nn = shift rate (0 high, 2 low).
; Writing it also restarts the noise generator, a clean start for each hit.
                move.b  (a0,d5.w),d2
                beq.s   .no_drum
                cmp.b   #1,d2
                bne.s   .snare
                move.b  #$E4,PSG                ; hi-hat: white noise, highest rate
                move.b  #9,3(a3)
                bra.s   .no_drum
.snare:         move.b  #$E5,PSG                ; snare: white noise, one octave lower
                move.b  #14,3(a3)
.no_drum:
                addq.w  #1,d5
                andi.w  #SONG_STEPS-1,d5
                move.w  d5,step
                rts

start_levels:   dc.b    15, 13, 10, 0           ; melody, bass, harmony

; tone: d1 = channel 0-2, d2 = note number. A period is written in two bytes:
;   %1 cc 0 pppp   latch channel cc's tone and its low 4 bits
;   %0 0 pppppp    the high 6 bits
; frequency = 3579545 / (32 x period)
tone:           lea     periods(pc),a1
                andi.w  #$FF,d2
                add.w   d2,d2
                move.w  -2(a1,d2.w),d3          ; notes count from 1
                move.b  d1,d4
                lsl.b   #5,d4                   ; channel into bits 6-5
                move.b  d3,d0
                andi.b  #$0F,d0
                or.b    d4,d0
                ori.b   #$80,d0
                move.b  d0,PSG
                lsr.w   #4,d3
                move.b  d3,PSG
                rts

; envelopes: lowers each channel's level at its own rate and writes all four volumes.
; A channel fades when (frame_count & its mask) is 0: every frame, every 2nd or every 4th.
envelopes:      lea     levels,a3
                lea     fade_masks(pc),a1
                moveq   #0,d1
.channel:       move.b  (a3,d1.w),d2
                beq.s   .write
                move.w  frame_count,d0
                and.b   (a1,d1.w),d0
                bne.s   .write
                subq.b  #1,d2
                move.b  d2,(a3,d1.w)
.write:         moveq   #15,d0                  ; attenuation = 15 - level
                sub.b   d2,d0
                move.b  d1,d4
                lsl.b   #5,d4
                or.b    d4,d0
                ori.b   #$90,d0                 ; %1 cc 1 vvvv
                move.b  d0,PSG
                addq.w  #1,d1
                cmp.w   #4,d1
                bne.s   .channel
                rts

fade_masks:     dc.b    1, 3, 3, 0              ; melody, bass, harmony, noise

; draw_bars: 15 cells a channel, a bar segment for each level of volume, in the channel's
; palette (0-3), on rows 9, 12, 15 and 18.
draw_bars:      lea     levels,a3
                moveq   #0,d1
                move.w  #PLANE_A+(9*64+16)*2,d5
.channel:       move.w  d5,d0
                bsr     vram_write
                moveq   #0,d2
                move.b  (a3,d1.w),d2            ; segments to light
                move.w  d1,d3
                ror.w   #3,d3                   ; channel number into bits 14-13: palette
                add.w   #BAR_TILE,d3
                moveq   #15-1,d4
.cell:          moveq   #0,d0
                tst.w   d2
                beq.s   .put
                subq.w  #1,d2
                move.w  d3,d0
.put:           move.w  d0,(a5)
                dbra    d4,.cell
                add.w   #3*64*2,d5              ; three rows down
                addq.w  #1,d1
                cmp.w   #4,d1
                bne.s   .channel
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
vdp_registers:  dc.w    $8004, $8134, $8230, $8334, $8407, $8578, $8600
                dc.w    $8700+$0F                       ; backdrop: palette 0, colour 15
                dc.w    $8AFF, $8B00, $8C81, $8D3D, $8E00, $8F02, $9001, $9100, $9200
vdp_registers_end:

; Colours 1-4: text; 5-6: the bar (light, dark) in each channel's palette; 15: backdrop.
palettes:       dc.w    $0000,$0EEE,$0AEE,$06CE,$02AE,$06EE,$02AA,0,0,0,0,0,0,0,0,$0200
                dc.w    $0000,0,0,0,0,$0E8A,$0A46,0,0,0,0,0,0,0,0,0
                dc.w    $0000,0,0,0,0,$06E6,$02A2,0,0,0,0,0,0,0,0,0
                dc.w    $0000,0,0,0,0,$0EEE,$0888,0,0,0,0,0,0,0,0,0

bar_tile:       dc.l    $00000000
                dc.l    $05555550
                dc.l    $05555560
                dc.l    $05555560
                dc.l    $05555560
                dc.l    $05555560
                dc.l    $05666660
                dc.l    $00000000

texts:          dc.w    PLANE_A+(4*64+8)*2
                dc.b    "PSG: SN76489, 4 CHANNELS",0
                even
                dc.w    PLANE_A+(9*64+5)*2
                dc.b    "MELODY",0
                even
                dc.w    PLANE_A+(12*64+5)*2
                dc.b    "BASS",0
                even
                dc.w    PLANE_A+(15*64+5)*2
                dc.b    "HARMONY",0
                even
                dc.w    PLANE_A+(18*64+5)*2
                dc.b    "NOISE",0
                even
                dc.w    0

; Tone periods for A2 (110 Hz, the lowest note the 10-bit period reaches) to C6.
periods:        dc.w    1017,960,906,855,807,762,719,679        ; A2 A#2 B2 C3 C#3 D3 D#3 E3
                dc.w    641,605,571,539,508,480,453,428         ; F3 F#3 G3 G#3 A3 A#3 B3 C4
                dc.w    404,381,360,339,320,302,285,269         ; C#4 D4 D#4 E4 F4 F#4 G4 G#4
                dc.w    254,240,226,214,202,190,180,170         ; A4 A#4 B4 C5 C#5 D5 D#5 E5
                dc.w    160,151,143,135,127,120,113,107         ; F5 F#5 G5 G#5 A5 A#5 B5 C6

; Note numbers (index in periods + 1). Sharps are not used by the tune.
A_2 equ 1
B_2 equ 3
C_3 equ 4
D_3 equ 6
E_3 equ 8
F_3 equ 9
G_3 equ 11
A_3 equ 13
B_3 equ 15
C_4 equ 16
D_4 equ 18
E_4 equ 20
F_4 equ 21
G_4 equ 23
A_4 equ 25
B_4 equ 27
C_5 equ 28
D_5 equ 30
E_5 equ 32
F_5 equ 33
G_5 equ 35
A_5 equ 37
C_6 equ 40

; The song: four bars of 16 steps (A minor, F, C, G), one line a bar.
melody:         dc.b    A_4,0,C_5,0,E_5,0,A_5,0,G_5,0,E_5,0,C_5,0,D_5,0
                dc.b    C_5,0,A_4,0,F_4,0,A_4,0,C_5,0,F_5,0,E_5,0,C_5,0
                dc.b    E_5,0,G_5,0,C_6,0,G_5,0,E_5,0,C_5,0,D_5,0,E_5,0
                dc.b    D_5,0,B_4,0,G_4,0,B_4,0,D_5,0,0,0,E_5,0,0,0
bass:           dc.b    A_2,0,0,0,A_2,0,A_3,0,E_3,0,0,0,A_2,0,0,0
                dc.b    F_3,0,0,0,F_3,0,F_3,0,C_4,0,0,0,F_3,0,0,0
                dc.b    C_3,0,0,0,C_3,0,C_4,0,G_3,0,0,0,C_3,0,0,0
                dc.b    G_3,0,0,0,G_3,0,G_3,0,D_3,0,0,0,B_2,0,0,0
harmony:        dc.b    C_4,0,0,0,0,0,0,0,E_4,0,0,0,0,0,0,0
                dc.b    A_3,0,0,0,0,0,0,0,C_4,0,0,0,0,0,0,0
                dc.b    E_4,0,0,0,0,0,0,0,G_4,0,0,0,0,0,0,0
                dc.b    B_3,0,0,0,0,0,0,0,D_4,0,0,0,0,0,0,0
drums:          dc.b    1,0,1,0,2,0,1,1,1,0,1,0,2,0,1,0
                dc.b    1,0,1,0,2,0,1,1,1,0,1,0,2,0,1,0
                dc.b    1,0,1,0,2,0,1,1,1,0,1,0,2,0,1,0
                dc.b    1,0,1,0,2,0,1,1,1,0,1,0,2,0,2,2
                even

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
