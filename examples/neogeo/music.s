; Music: a sound driver of its own on the Z80 plays a song of eight tracks, whatever the 68000 does.
; music_driver.s plays the FM, SSG and ADPCM-A parts from tables on the YM2610's timer interrupt, with a
; sound effect over them. The 68000 only sends it commands: A plays, B stops, C the effect.
;
;   necro -t neogeo -o music.neo examples/neogeo/music.s

FIX             equ     FIXMAP
PLAY            equ     $10                     ; the driver's commands
STOP            equ     $11
EFFECT          equ     $12

pad_before      equ     RAMSTART
started         equ     RAMSTART+2

                dc.l    $10F300, $C00402        ; the stack, and the system ROM's start
                dcb.l   23, fault
                dc.l    vblank
                dcb.l   38, fault
                .cartridge start
                .cartridge_name "MUSIC"

start:          lea     palettes(pc),a0
                lea     PALETTES,a1
                moveq   #3*16-1,d0
.colour:        move.w  (a0)+,(a1)+
                dbra    d0,.colour
                move.w  #$0013,BACKDROP
                lea     title(pc),a0
                move.w  #FIX+10*32+9,d1
                moveq   #0,d2
                bsr.s   print
                lea     help(pc),a0
                move.w  #FIX+8*32+20,d1
                moveq   #1,d2
                bsr.s   print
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

; Sixteen marks, one for each step of a bar: the driver says which it plays, 0 for none.
                moveq   #0,d5
                move.b  REG_SOUND,d5
                moveq   #1,d4
                move.w  #FIX+12*32+14,d3
.mark:          lea     mark(pc),a0
                move.w  d3,d1
                moveq   #1,d2
                cmp.w   d4,d5
                bne.s   .print
                moveq   #2,d2
.print:         bsr.s   print
                add.w   #32,d3
                addq.w  #1,d4
                cmp.w   #16+1,d4
                bne.s   .mark

                cmp.w   #8,started              ; the song starts by itself after 8 frames
                beq.s   .buttons
                addq.w  #1,started
                moveq   #PLAY,d2
                cmp.w   #8,started
                beq.s   .send
.buttons:       move.b  REG_P1CNT,d0            ; the buttons just pressed
                move.b  pad_before,d1
                move.b  d0,pad_before
                not.b   d0
                and.b   d1,d0
                btst    #CNT_A,d0
                bne.s   .send
                moveq   #STOP,d2
                btst    #CNT_B,d0
                bne.s   .send
                moveq   #EFFECT,d2
                btst    #CNT_C,d0
                beq.s   .done
.send:          move.b  d2,REG_SOUND
.done:          rte

fault:          bra.s   fault                   ; the watchdog resets the machine

palettes:       dc.w    $8000, $7FFF
                dcb.w   14, $8000
                dc.w    $8000, $0467
                dcb.w   14, $8000
                dc.w    $8000, $0FC2
                dcb.w   14, $8000

title:          dc.b    "A SONG FROM THE Z80", 0
help:           dc.b    "A PLAY  B STOP  C EFFECT", 0
mark:           dc.b    "*", 0
                even

                .vrom
kick:           .adpcm_a "kick.wav"
kick_end:
snare:          .adpcm_a "snare.wav"
snare_end:
hat:            .adpcm_a "hat.wav"
hat_end:
KICK            equ     kick>>8
KICK_END        equ     (kick_end-1)>>8
SNARE           equ     snare>>8
SNARE_END       equ     (snare_end-1)>>8
HAT             equ     hat>>8
HAT_END         equ     (hat_end-1)>>8

                .mrom
                .z80    "music_driver.s"
