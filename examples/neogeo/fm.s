; FM: chords and a tune on the YM2610's four FM channels, played by the Z80.
; The 68000 can't reach the sound chip: the Z80 has a program of its own in the M ROM (fm_sound.s), and the
; two talk through a byte each way, REG_SOUND. Here the Z80 says which step it plays, and the boxes show it;
; button A changes the tune's instrument.
;
;   necro -t neogeo -o fm.neo examples/neogeo/fm.s

FIX             equ     FIXMAP
STEPS           equ     8

pad_before      equ     RAMSTART

                dc.l    $10F300, $C00402        ; the stack, and the system ROM's start
                dcb.l   23, fault
                dc.l    vblank
                dcb.l   38, fault
                .cartridge start
                .cartridge_name "FM"

start:          lea     palettes(pc),a0
                lea     PALETTES,a1
                moveq   #3*16-1,d0
.colour:        move.w  (a0)+,(a1)+
                dbra    d0,.colour
                move.w  #$0201,BACKDROP
                lea     title(pc),a0
                move.w  #FIX+11*32+10,d1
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

; A box for each step of eight: a character, bright for the one the Z80 plays.
                moveq   #0,d5
                move.b  REG_SOUND,d5            ; 1 to 8
                moveq   #1,d4
                move.w  #FIX+12*32+15,d3
.box:           lea     box(pc),a0
                move.w  d3,d1
                moveq   #1,d2
                cmp.w   d4,d5
                bne.s   .print
                moveq   #2,d2
.print:         bsr.s   print
                add.w   #2*32,d3
                addq.w  #1,d4
                cmp.w   #STEPS+1,d4
                bne.s   .box

                move.b  REG_P1CNT,d0            ; A, just pressed: any command will do
                move.b  pad_before,d1
                move.b  d0,pad_before
                not.b   d0
                and.b   d1,d0
                btst    #CNT_A,d0
                beq.s   .done
                move.b  #$10,REG_SOUND
.done:          rte

fault:          bra.s   fault                   ; the watchdog resets the machine

palettes:       dc.w    $8000, $7FFF
                dcb.w   14, $8000
                dc.w    $8000, $0757
                dcb.w   14, $8000
                dc.w    $8000, $0FC2
                dcb.w   14, $8000

title:          dc.b    "FOUR FM CHANNELS", 0
help:           dc.b    "A CHANGES THE INSTRUMENT", 0
box:            dc.b    "#", 0
                even

                .mrom
                .z80    "fm_sound.s"
