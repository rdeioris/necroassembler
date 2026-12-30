; Raster: the timer interrupts the 68000 every 8 lines, and each time the backdrop takes another colour.
; The video chip counts pixels, 384 a line, and can interrupt at any of them. Here it starts over with the
; vertical blank and again each time it gets to zero, so the interrupts always come at the same lines.
;
;   necro -t neogeo -o raster.neo examples/neogeo/raster.s

FIX             equ     FIXMAP
BAND            equ     8                       ; lines
BEFORE          equ     4                       ; interrupts from the blank's start to the picture's
BANDS           equ     28

LOAD_AT_ZERO    equ     $80                     ; REG_LSPCMODE's bits
LOAD_AT_BLANK   equ     $40
LOAD_AT_WRITE   equ     $20
TIMER_ON        equ     $10

frames          equ     RAMSTART

                dc.l    $10F300, $C00402        ; the stack, and the system ROM's start
                dcb.l   23, fault
                dc.l    vblank, timer
                dcb.l   37, fault
                .cartridge start
                .cartridge_name "RASTER"

start:          move.w  #$8000,PALETTES
                move.w  #$7FFF,PALETTES+2
                move.w  #$8000,PALETTES+4
                lea     text(pc),a0
                move.w  #FIX+10*32+15,d1
                moveq   #0,d2
                bsr.s   print
                move.w  #0,REG_TIMERHIGH
                move.w  #384*BAND-1,REG_TIMERLOW
                move.w  #LOAD_AT_ZERO|LOAD_AT_BLANK|TIMER_ON,REG_LSPCMODE
                move.w  #6,REG_IRQACK           ; forget the interrupts of before
                lea     bands(pc),a6
                move.w  #$2000,sr
.forever:       stop    #$2000                  ; stopped, the 68000 always takes them as fast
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

; The interrupt comes as a line starts. The picture's part of it ends some 190 clocks later: the colour is
; changed after it, in the horizontal blank.
timer:          move.w  (a6)+,d0
                moveq   #2,d1
.wait:          dbra    d1,.wait
                move.w  d0,BACKDROP
                move.w  #2,REG_IRQACK
                rte

; The bands go down a line of the table each two frames. The ones before the picture take the same colour.
vblank:         move.w  #4,REG_IRQACK
                move.b  d0,REG_DIPSW
                addq.w  #1,frames
                move.w  frames,d0
                lsr.w   #1,d0
                and.w   #31,d0
                eor.w   #31,d0
                add.w   d0,d0
                lea     bands(pc),a6
                add.w   d0,a6
                rte

fault:          bra.s   fault                   ; the watchdog resets the machine

; A ring of 32 colours, as often as the picture and the lines around it need: blue, violet, red, orange, back
bands:
                .rept   3
                dc.w    $000F, $010E, $020D, $030C, $040B, $050A, $0609, $0708
                dc.w    $0807, $0906, $0A05, $0B04, $0C03, $0D02, $0E01, $0F00
                dc.w    $0F20, $0F40, $0F60, $0E70, $0D80, $0C80, $0A70, $0861
                dc.w    $0652, $0543, $0434, $0325, $0226, $0118, $000A, $000C
                .endr
text:           dc.b    "THE TIMER CHANGES IT", 0
                even
