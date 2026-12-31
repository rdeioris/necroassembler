; ADPCM: drums on ADPCM-A and a plucked string on ADPCM-B, from samples in the V ROM.
; The YM2610 plays compressed samples by itself. ADPCM-A has six channels, at 18.5 kHz only; ADPCM-B has one,
; at any rate, so one sample can play a tune. .adpcm_a and .adpcm_b compress WAV files into the V ROM. The
; 68000 keeps the time here, and sends the Z80 (adpcm_sound.s) a command for each sound.
;
;   necro -t neogeo -o adpcm.neo examples/neogeo/adpcm.s

FIX             equ     FIXMAP
STEP_FRAMES     equ     7                       ; 118 ms: about 127 beats a minute
STEPS           equ     16

frames          equ     RAMSTART
step            equ     RAMSTART+2
queue           equ     RAMSTART+4              ; commands to send, one a frame, 0 none

                dc.l    $10F300, $C00402        ; the stack, and the system ROM's start
                dcb.l   23, fault
                dc.l    vblank
                dcb.l   38, fault
                .cartridge start
                .cartridge_name "ADPCM"

start:          lea     palettes(pc),a0
                lea     PALETTES,a1
                moveq   #3*16-1,d0
.colour:        move.w  (a0)+,(a1)+
                dbra    d0,.colour
                move.w  #$0021,BACKDROP
                lea     title(pc),a0
                move.w  #FIX+8*32+8,d1
                moveq   #0,d2
                bsr.w   print
                moveq   #0,d6                   ; a line of steps for each sound
.line:          move.w  d6,d0
                lsl.w   #4,d0
                lea     pattern(pc),a2
                add.w   d0,a2
                move.w  #FIX+12*32+13,d3
                add.w   d6,d3
                add.w   d6,d3
                moveq   #STEPS-1,d5
.step:          lea     dot(pc),a0
                tst.b   (a2)+
                beq.s   .show
                lea     hit(pc),a0
.show:          move.w  d3,d1
                moveq   #1,d2
                bsr.w   print
                add.w   #32,d3
                dbra    d5,.step
                addq.w  #1,d6
                cmp.w   #4,d6
                bne.s   .line
                lea     names(pc),a0
                move.w  #FIX+5*32+13,d3
                moveq   #4-1,d5
.name:          move.w  d3,d1
                moveq   #0,d2
                bsr.w   print
                addq.w  #2,d3
                dbra    d5,.name
                move.w  #1,frames
                move.w  #STEPS-1,step
                move.w  #$2000,sr
.forever:       stop    #$2000
                bra.s   .forever

; Prints the text at a0, ended by a 0, from the fix map's word d1 on, in palette d2: the built-in S ROM has
; a tile for each character, with its code. The map goes down the columns, so the next one is 32 words on.
print:          move.w  #32,REG_VRAMMOD
                move.w  d1,REG_VRAMADDR
                ror.w   #4,d2                   ; the palette is in bits 15-12
.next:          clr.w   d0
                move.b  (a0)+,d0
                beq.s   .done
                or.w    d2,d0
                move.w  d0,REG_VRAMRW
                bra.s   .next
.done:          rts

vblank:         move.w  #4,REG_IRQACK
                move.b  d0,REG_DIPSW
                subq.w  #1,frames
                bne.s   .send
                move.w  #STEP_FRAMES,frames

                move.w  step,d0                 ; the marker goes to the next step
                lea     space(pc),a0
                bsr.s   marker
                move.w  step,d0
                addq.w  #1,d0
                and.w   #STEPS-1,d0
                move.w  d0,step
                lea     arrow(pc),a0
                bsr.s   marker

                lea     pattern(pc),a0          ; what sounds on it
                add.w   step,a0
                lea     queue,a1
                move.b  (a0),(a1)+
                move.b  STEPS(a0),(a1)+
                move.b  2*STEPS(a0),(a1)+
                move.b  3*STEPS(a0),(a1)+

; A byte a frame gives the Z80 all the time it needs to take it; the first that isn't empty goes now.
.send:          lea     queue,a1
                moveq   #4-1,d1
.look:          move.b  (a1)+,d0
                bne.s   .found
                dbra    d1,.look
                rte
.found:         clr.b   -1(a1)
                move.b  d0,REG_SOUND
                rte

; Prints the text at a0 over step d0.
marker:         lsl.w   #5,d0
                add.w   #FIX+12*32+11,d0
                move.w  d0,d1
                moveq   #2,d2
                bra.w   print

fault:          bra.s   fault                   ; the watchdog resets the machine

; The commands of each step: the kick, the snare, the hat, and the pluck's notes, a semitone a number
pattern:        dc.b    $10,0,0,0, 0,0,$10,0, $10,0,0,$10, 0,0,0,0
                dc.b    0,0,0,0, $11,0,0,0, 0,0,0,0, $11,0,0,$11
                dc.b    $12,0,$12,0, $12,0,$12,0, $12,0,$12,0, $12,0,$12,$12
                dc.b    $20,0,0,$23, 0,0,$25,0, $27,0,$25,0, $23,0,$2A,0

names:          dc.b    "KICK", 0, "SNARE", 0, "HAT", 0, "PLUCK", 0
title:          dc.b    "SAMPLES FROM THE V ROM", 0
dot:            dc.b    ".", 0
hit:            dc.b    "O", 0
space:          dc.b    " ", 0
arrow:          dc.b    "V", 0
                even

palettes:       dc.w    $8000, $7FFF
                dcb.w   14, $8000
                dc.w    $8000, $04A7
                dcb.w   14, $8000
                dc.w    $8000, $0FC2
                dcb.w   14, $8000

; Each sample starts on 256 bytes: the chip takes the address over 256, of the first and the last.
                .vrom
kick:           .adpcm_a "kick.wav"
kick_end:
snare:          .adpcm_a "snare.wav"
snare_end:
hat:            .adpcm_a "hat.wav"
hat_end:
pluck_wave:     .adpcm_b "pluck.wav"
pluck_end:
KICK            equ     kick>>8
KICK_END        equ     (kick_end-1)>>8
SNARE           equ     snare>>8
SNARE_END       equ     (snare_end-1)>>8
HAT             equ     hat>>8
HAT_END         equ     (hat_end-1)>>8
PLUCK           equ     pluck_wave>>8
PLUCK_END       equ     (pluck_end-1)>>8

                .mrom
                .z80    "adpcm_sound.s"
