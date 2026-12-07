; Input: the 3-button pad in port 1 lights up a label per button and moves a ball.
; The pad is read in two halves through the I/O port at $A10003: with the TH line high it
; answers C B Right Left Down Up, with TH low Start and A. The D-pad moves a sprite, A, B and C
; change its palette, Start brings it back to the middle; the raw bits are shown too.
;
;   necro -t genesis -o input.bin examples/genesis/input.s

PLANE_A         equ     $C000
PLANE_B         equ     $E000
SPRITES         equ     $F000
HSCROLL         equ     $F400

FONT_TILE       equ     1               ; tiles 1-59: font
BALL_TILE       equ     64              ; 64-67: the ball, 2x2 tiles

PAL0            equ     $0000           ; lit text, blue ball
PAL1            equ     $2000           ; dim text, red ball
PAL2            equ     $4000           ; green ball
PAL3            equ     $6000           ; gold ball

; the pad bits, after read_pad (1 = pressed)
BTN_UP          equ     0
BTN_DOWN        equ     1
BTN_LEFT        equ     2
BTN_RIGHT       equ     3
BTN_B           equ     4
BTN_C           equ     5
BTN_A           equ     6
BTN_START       equ     7

                rsset   RAM             ; variables in work RAM
frame_count     rs.w    1
ball_x          rs.w    1               ; screen position of the ball's top left corner
ball_y          rs.w    1
ball_pal        rs.w    1               ; palette bits of the ball's sprite

                dc.l    $00FFFE00, start
                dcb.l   28, fault
                dc.l    vblank          ; $78: level 6, vertical blank
                dc.l    fault
                dcb.l   32, fault

                .cartridge
                .cartridge_title "NECROASSEMBLER INPUT EXAMPLE"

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
                move.w  #BALL_TILE*32,d0
                bsr     vram_write
                lea     ball(pc),a0
                bsr     load_sprite16

; The fixed texts.
                lea     static_texts(pc),a1
.text:          move.w  (a1)+,d0                ; cell address, 0 ends the list
                beq.s   .texts_done
                move.w  #PAL0,d1
                bsr     print
                bra.s   .text
.texts_done:

; Controller port 1: TH (bit 6) is an output, the other pins inputs.
                move.b  #$40,IO_CTRL1
                move.b  #$40,IO_DATA1

                bsr     centre_ball
                move.w  #PAL0,ball_pal
                clr.w   frame_count
                move.w  #$8174,(a6)             ; display on, vblank interrupt on
                move.w  #$2000,sr

; ---------------------------------------------------------------------------------------------
main:           move.w  frame_count,d0          ; wait for the vertical blank
.wait:          cmp.w   frame_count,d0
                beq.s   .wait

                bsr     read_pad
                move.b  d0,d7                   ; d7 = buttons held, 1 = pressed

; Each label is printed again in palette 0 (lit) or 1 (dim).
                lea     labels(pc),a1
.label:         move.w  (a1)+,d2                ; bit number, -1 ends the list
                bmi.s   .labels_done
                move.w  (a1)+,d0                ; cell address
                move.w  #PAL1,d1
                btst    d2,d7
                beq.s   .dim
                move.w  #PAL0,d1
.dim:           bsr     print
                bra.s   .label
.labels_done:

; The raw byte, bit 7 first, under the letters S A C B R L D U.
                move.w  #PLANE_A+(19*64+16)*2,d0
                bsr     vram_write
                moveq   #8-1,d2
.bit:           move.w  #PAL1+FONT_TILE+'0'-32,d0
                btst    d2,d7
                beq.s   .zero
                move.w  #PAL0+FONT_TILE+'1'-32,d0
.zero:          move.w  d0,(a5)
                dbra    d2,.bit

; Move the ball 2 pixels a frame, kept inside the 320x224 screen (it is 16x16).
                move.w  ball_x,d0
                move.w  ball_y,d1
                btst    #BTN_LEFT,d7
                beq.s   .no_left
                subq.w  #2,d0
.no_left:       btst    #BTN_RIGHT,d7
                beq.s   .no_right
                addq.w  #2,d0
.no_right:      btst    #BTN_UP,d7
                beq.s   .no_up
                subq.w  #2,d1
.no_up:         btst    #BTN_DOWN,d7
                beq.s   .no_down
                addq.w  #2,d1
.no_down:       tst.w   d0                      ; clamp X to 0..304
                bpl.s   .x_min
                moveq   #0,d0
.x_min:         cmp.w   #320-16,d0
                ble.s   .x_max
                move.w  #320-16,d0
.x_max:         tst.w   d1                      ; clamp Y to 0..208
                bpl.s   .y_min
                moveq   #0,d1
.y_min:         cmp.w   #224-16,d1
                ble.s   .y_max
                move.w  #224-16,d1
.y_max:         move.w  d0,ball_x
                move.w  d1,ball_y

                btst    #BTN_A,d7               ; A, B, C: red, green, gold
                beq.s   .no_a
                move.w  #PAL1,ball_pal
.no_a:          btst    #BTN_B,d7
                beq.s   .no_b
                move.w  #PAL2,ball_pal
.no_b:          btst    #BTN_C,d7
                beq.s   .no_c
                move.w  #PAL3,ball_pal
.no_c:          btst    #BTN_START,d7
                beq.s   .no_start
                bsr     centre_ball
                move.w  #PAL0,ball_pal
.no_start:

; Sprite 0: Y + 128, size 2x2 tiles and no link, pattern, X + 128.
                move.w  #SPRITES,d0
                bsr     vram_write
                move.w  ball_y,d0
                add.w   #128,d0
                move.w  d0,(a5)
                move.w  #$0500,(a5)
                move.w  ball_pal,d0
                add.w   #BALL_TILE,d0
                move.w  d0,(a5)
                move.w  ball_x,d0
                add.w   #128,d0
                move.w  d0,(a5)
                bra     main

; ---------------------------------------------------------------------------------------------
; read_pad: returns in d0.b the buttons of pad 1, 1 = pressed:
;   bit 7 Start, 6 A, 5 C, 4 B, 3 Right, 2 Left, 1 Down, 0 Up.
; The pad has a multiplexer switched by TH. The pins read 0 while a button is held.
;   TH = 1:  bits 5-0 = C B Right Left Down Up
;   TH = 0:  bits 5-4 = Start A (bits 3-2 read 0, which tells a pad from no controller)
; The pad needs a moment after TH changes before its outputs are valid, hence the NOPs.
; ---------------------------------------------------------------------------------------------
read_pad:       move.b  #$40,IO_DATA1           ; TH high
                nop
                nop
                move.b  IO_DATA1,d0
                andi.b  #$3F,d0                 ; 00CBRLDU
                move.b  #$00,IO_DATA1           ; TH low
                nop
                nop
                move.b  IO_DATA1,d1
                andi.b  #$30,d1                 ; 00SA0000
                lsl.b   #2,d1                   ; SA000000
                or.b    d1,d0
                not.b   d0                      ; pressed = 1
                move.b  #$40,IO_DATA1           ; leave TH high
                rts

centre_ball:    move.w  #(320-16)/2,ball_x
                move.w  #168,ball_y
                rts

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

; load_sprite16: a0 = 16x16 picture, a hex digit per pixel ('.' = 0); writes 4 tiles,
; left column (top, bottom) then right column.
load_sprite16:  moveq   #0,d5
.column:        lea     (a0,d5.w),a2
                moveq   #16-1,d6
.row:           moveq   #0,d2
                moveq   #8-1,d4
.pixel:         lsl.l   #4,d2
                move.b  (a2)+,d1
                cmp.b   #'.',d1
                beq.s   .clear
                sub.b   #'0',d1
                cmp.b   #9,d1
                bls.s   .digit
                subq.b  #'A'-'0'-10,d1          ; 'A'-'F' = 10-15
.digit:         or.b    d1,d2
.clear:         dbra    d4,.pixel
                move.l  d2,(a5)
                lea     8(a2),a2
                dbra    d6,.row
                addq.w  #8,d5
                cmp.w   #16,d5
                bne.s   .column
                rts

; print: a1 = zero-terminated text, d0 = VRAM address of the first cell, d1 = palette bits.
; Leaves a1 after the text, at an even address.
print:          bsr     vram_write
                moveq   #0,d0
.char:          move.b  (a1)+,d0
                beq.s   .done
                add.w   #FONT_TILE-32,d0
                or.w    d1,d0
                move.w  d0,(a5)
                moveq   #0,d0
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

; Colours 1-4: text; 10-14: ball (outline, dark, mid, light, highlight); 15: backdrop.
palettes:       dc.w    $0000,$0EEE,$0AEE,$06CE,$02AE,0,0,0,0,0,$0200,$0A40,$0C62,$0E84,$0EEC,$0200
                dc.w    $0000,$0666,$0666,$0555,$0444,0,0,0,0,0,$0002,$004A,$026C,$048E,$0CEE,0
                dc.w    $0000,0,0,0,0,0,0,0,0,0,$0020,$02A2,$04C4,$06E6,$0EFE,0
                dc.w    $0000,0,0,0,0,0,0,0,0,0,$0022,$006A,$028C,$04AE,$0CEE,0

PLACE           macro                           ; PLACE x,y: a plane A cell address
                dc.w    PLANE_A+((\2)*64+(\1))*2
                endm

static_texts:   PLACE   14,3
                dc.b    "CONTROLLER 1",0
                even
                PLACE   16,18
                dc.b    "SACBRLDU",0
                even
                PLACE   6,25
                dc.b    "D-PAD MOVES, A B C RECOLOUR",0
                even
                dc.w    0

; Bit number, cell address, label.
labels:         dc.w    BTN_UP
                PLACE   9,8
                dc.b    "UP",0
                even
                dc.w    BTN_LEFT
                PLACE   4,10
                dc.b    "LEFT",0
                even
                dc.w    BTN_RIGHT
                PLACE   12,10
                dc.b    "RIGHT",0
                even
                dc.w    BTN_DOWN
                PLACE   8,12
                dc.b    "DOWN",0
                even
                dc.w    BTN_A
                PLACE   25,10
                dc.b    "A",0
                even
                dc.w    BTN_B
                PLACE   29,10
                dc.b    "B",0
                even
                dc.w    BTN_C
                PLACE   33,10
                dc.b    "C",0
                even
                dc.w    BTN_START
                PLACE   17,14
                dc.b    "START",0
                even
                dc.w    -1

ball:
                dc.b    "......AAAA......"
                dc.b    "....AACCCCAA...."
                dc.b    "...ADDDCCCCBA..."
                dc.b    "..ADDDDDCCCBBA.."
                dc.b    ".ADDEEEDDCCBBBA."
                dc.b    ".ADDEEEDDCCBBBA."
                dc.b    "ACDDEEEDDCCBBBBA"
                dc.b    "ACCDDDDDCCCBBBBA"
                dc.b    "ACCCDDDCCCCBBBBA"
                dc.b    "ACCCCCCCCCBBBBBA"
                dc.b    ".ACCCCCCCBBBBBA."
                dc.b    ".ABBBBBBBBBBBBA."
                dc.b    "..ABBBBBBBBBBA.."
                dc.b    "...ABBBBBBBBA..."
                dc.b    "....AABBBBAA...."
                dc.b    "......AAAA......"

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
