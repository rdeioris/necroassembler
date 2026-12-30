; Hello: text on the fix layer, the 40x32 map of 8x8 tiles that is always in front.
; A cartridge without an S ROM of its own gets necroassembler's, with a tile for each character, so writing
; text is writing its codes to the map in video RAM. The colours of the last line turn each frame.
;
;   necro -t neogeo -o hello.neo examples/neogeo/hello.s

FIX             equ     FIXMAP                  ; the word of column c, row r is FIX + c * 32 + r

                dc.l    $10F300, $C00402        ; the stack, and the system ROM's start
                dcb.l   23, fault
                dc.l    vblank
                dcb.l   38, fault
                .cartridge start
                .cartridge_name "HELLO"

start:          lea     palettes(pc),a0
                lea     PALETTES,a1
                moveq   #3*16-1,d0
.colour:        move.w  (a0)+,(a1)+
                dbra    d0,.colour
                move.w  #$0114,BACKDROP

                lea     hello(pc),a0
                move.w  #FIX+13*32+10,d1
                moveq   #1,d2
                bsr.s   print
                lea     what(pc),a0
                move.w  #FIX+8*32+14,d1
                moveq   #0,d2
                bsr.s   print
                lea     colours(pc),a0
                move.w  #FIX+10*32+20,d1
                moveq   #2,d2
                bsr.s   print
                move.w  #$2000,sr               ; interrupts on

.forever:       stop    #$2000                  ; until the vertical blank's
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

; Each frame: the watchdog must be fed, or the machine resets after some 8 frames; and palette 2's colour 1
; takes the next of a ring of 64.
vblank:         move.w  #4,REG_IRQACK
                move.b  d0,REG_DIPSW
                addq.w  #1,d7
                move.w  d7,d0
                lsr.w   #1,d0
                and.w   #63,d0
                moveq   #0,d3                   ; red falls and green rises, then blue, then red again
                move.w  d0,d4
                and.w   #15,d4
                move.w  #15,d5
                sub.w   d4,d5
                lsr.w   #4,d0
                beq.s   .red
                subq.w  #1,d0
                beq.s   .green
                subq.w  #1,d0
                beq.s   .blue
                move.w  #$0FFF,d3               ; and a turn of white
                bra.s   .set
.red:           lsl.w   #8,d5
                lsl.w   #4,d4
                bra.s   .mix
.green:         lsl.w   #4,d5
                bra.s   .mix
.blue:          lsl.w   #8,d4
.mix:           move.w  d4,d3
                or.w    d5,d3
.set:           move.w  d3,PALETTES+2*32+2
                rte

fault:          bra.s   fault                   ; the watchdog resets the machine

; A palette is 16 colours: a dark bit, the lowest bit of red, green and blue, then four bits of each. The
; first is transparent, and must be black in palette 0, the reference the screen's black is taken from.
palettes:       dc.w    $8000, $0AAA
                dcb.w   14, $8000
                dc.w    $8000, $7FFF
                dcb.w   14, $8000
                dc.w    $8000, $0F00
                dcb.w   14, $8000

hello:          dc.b    "HELLO, NEO GEO!", 0
what:           dc.b    "TEXT IS TILES ON A MAP", 0
colours:        dc.b    "WITH A TURNING COLOUR", 0
                even
