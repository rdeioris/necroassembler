; Input: both pads, each button's name lit while it is held, and a cursor that pad 1 moves.
; Each pad is a byte, a bit a button, 0 when it is held. Start and Select are elsewhere, in REG_STATUS_B. On
; the MVS, whose cabinet has no Select, that button chooses the slot.
;
;   necro -t neogeo -o input.neo examples/neogeo/input.s

FIX             equ     FIXMAP
OFF             equ     1                       ; palettes
ON              equ     2
CURSOR          equ     1                       ; the sprite

held            equ     RAMSTART                ; each pad's buttons: the byte, then Start and Select
cursor_x        equ     RAMSTART+4
cursor_y        equ     RAMSTART+6

                dc.l    $10F300, $C00402        ; the stack, and the system ROM's start
                dcb.l   23, fault
                dc.l    vblank
                dcb.l   38, fault
                .cartridge start
                .cartridge_name "INPUT"

start:          lea     palettes(pc),a0
                lea     PALETTES,a1
                moveq   #3*16-1,d0
.colour:        move.w  (a0)+,(a1)+
                dbra    d0,.colour
                move.w  #$0112,BACKDROP

                lea     title_1(pc),a0
                move.w  #FIX+7*32+6,d1
                moveq   #0,d2
                bsr.w   print
                lea     title_2(pc),a0
                move.w  #FIX+25*32+6,d1
                moveq   #0,d2
                bsr.w   print

                move.w  #1,REG_VRAMMOD          ; the cursor: one tile
                move.w  #SCB1+CURSOR*64,REG_VRAMADDR
                move.w  #cursor_tile>>7,REG_VRAMRW
                move.w  #ON<<8,REG_VRAMRW
                move.w  #SCB2+CURSOR,REG_VRAMADDR
                move.w  #$0FFF,REG_VRAMRW
                move.w  #152,cursor_x
                move.w  #176,cursor_y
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

; The pads: d6 is 1 for a button held, 0-7 Up, Down, Left, Right, A, B, C, D, then 8 Start and 9 Select.
                move.b  REG_STATUS_B,d5         ; Start 1, Select 1, Start 2, Select 2
                not.w   d5
                move.w  d5,d6
                and.w   #3,d6
                lsl.w   #8,d6
                move.b  REG_P1CNT,d6
                not.b   d6
                move.w  d6,held
                move.w  #FIX+7*32+9,d7
                bsr.w   names
                lsr.w   #2,d5
                and.w   #3,d5
                lsl.w   #8,d5
                move.b  REG_P2CNT,d5
                not.b   d5
                move.w  d5,d6
                move.w  d6,held+2
                move.w  #FIX+25*32+9,d7
                bsr.w   names

                move.w  held,d6
                btst    #CNT_UP,d6
                beq.s   .down
                subq.w  #2,cursor_y
.down:          btst    #CNT_DOWN,d6
                beq.s   .left
                addq.w  #2,cursor_y
.left:          btst    #CNT_LEFT,d6
                beq.s   .right
                subq.w  #2,cursor_x
.right:         btst    #CNT_RIGHT,d6
                beq.s   .place
                addq.w  #2,cursor_x
.place:         move.w  #$200,REG_VRAMMOD
                move.w  #SCB3+CURSOR,REG_VRAMADDR
                move.w  #496,d0
                sub.w   cursor_y,d0
                lsl.w   #7,d0
                addq.w  #1,d0                   ; a tile high
                move.w  d0,REG_VRAMRW
                move.w  cursor_x,d0
                lsl.w   #7,d0
                move.w  d0,REG_VRAMRW
                rte

; The names of the ten buttons under each other from the map's word d7 on, those of d6's bits lit.
names:          lea     buttons(pc),a0
                moveq   #0,d3
.next:          moveq   #OFF,d2
                btst    d3,d6
                beq.s   .print
                moveq   #ON,d2
.print:         move.w  d7,d1
                bsr.w   print                   ; which leaves a0 on the next one
                addq.w  #1,d7
                addq.w  #1,d3
                cmp.w   #10,d3
                bne.s   .next
                rts

fault:          bra.s   fault                   ; the watchdog resets the machine

palettes:       dc.w    $8000, $7FFF
                dcb.w   14, $8000
                dc.w    $8000, $0446
                dcb.w   14, $8000
                dc.w    $8000, $0FD2
                dcb.w   14, $8000

title_1:        dc.b    "PAD 1", 0
title_2:        dc.b    "PAD 2", 0
buttons:        dc.b    "UP", 0, "DOWN", 0, "LEFT", 0, "RIGHT", 0
                dc.b    "A", 0, "B", 0, "C", 0, "D", 0, "START", 0, "SELECT", 0
                even

; A tile by hand: four 8x8 blocks, top right, bottom right, top left and bottom left, a row four bytes:
; bitplanes 0, 2, 1 and 3, the leftmost pixel in bit 0. The cursor is a cross in colour 1, plane 0.
row             macro
                dc.b    \1, 0, 0, 0
                endm
                .crom
                .fill   128                     ; tile 0 stays empty
cursor_tile:
                .rept   6
                row     $01
                .endr
                row     $00
                row     $FC
                row     $FC
                row     $00
                .rept   6
                row     $01
                .endr
                .rept   6
                row     $80
                .endr
                row     $00
                row     $3F
                row     $3F
                row     $00
                .rept   6
                row     $80
                .endr
