; H-scroll: every line of the screen scrolls by its own amount, so both planes wave.
; Register $0B set to per-line mode makes the VDP read a pair of words (plane A, plane B) for
; each of the 224 lines from the H-scroll table in video RAM. The program computes two sine
; waves into work RAM during the frame and copies the 896 bytes in the vertical blank.
;
;   necro -t genesis -o hscroll.bin examples/genesis/hscroll.s

PLANE_A         equ     $C000
PLANE_B         equ     $E000
SPRITES         equ     $F000
HSCROLL         equ     $F400           ; 224 lines x (plane A word, plane B word)

FONT_TILE       equ     1               ; tiles 1-59: the 8x8 font
TILE_DARK       equ     60              ; checkerboard squares
TILE_LIGHT      equ     61
BIG_TILE        equ     64              ; 64-299: the font at double size, 4 tiles a character

PAL0            equ     $0000
PAL1            equ     $2000

                rsset   RAM
frame_count     rs.w    1
scroll_table    rs.l    224             ; the next frame's H-scroll table

                dc.l    $00FFFE00, start
                dcb.l   28, fault
                dc.l    vblank          ; $78: level 6, vertical blank
                dc.l    fault
                dcb.l   32, fault

                .cartridge
                .cartridge_title "NECROASSEMBLER H-SCROLL EXAMPLE"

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

; Tiles: the font, the two squares, the font again at double size.
                move.w  #FONT_TILE*32,d0
                bsr     vram_write
                lea     font(pc),a0
                moveq   #FONT_CHARS-1,d7
                bsr     load_font
                lea     squares(pc),a0          ; TILE_DARK, TILE_LIGHT
                moveq   #16-1,d1
.sq:            move.l  (a0)+,(a5)
                dbra    d1,.sq
                move.w  #BIG_TILE*32,d0
                bsr     vram_write
                lea     font(pc),a0
                moveq   #FONT_CHARS-1,d7
                bsr     load_big_font

; Plane B: a checkerboard of 2x2-cell squares; vertical edges show the waves best.
                move.w  #PLANE_B,d0
                bsr     vram_write
                moveq   #0,d3
.b_row:         moveq   #0,d2
.b_cell:        move.w  d2,d0
                eor.w   d3,d0
                move.w  #PAL1+TILE_DARK,d1
                btst    #1,d0
                beq.s   .dark
                move.w  #PAL1+TILE_LIGHT,d1
.dark:          move.w  d1,(a5)
                addq.w  #1,d2
                cmp.w   #64,d2
                bne.s   .b_cell
                addq.w  #1,d3
                cmp.w   #32,d3
                bne.s   .b_row

; Plane A: two words in big letters and a line of small text.
                move.w  #PLANE_A+(8*64+15)*2,d0
                lea     word1(pc),a1
                bsr     print_big
                move.w  #PLANE_A+(12*64+11)*2,d0
                lea     word2(pc),a1
                bsr     print_big
                move.w  #PLANE_A+(19*64+7)*2,d0
                lea     caption(pc),a1
                bsr     print

                clr.w   frame_count
                bsr     make_waves
                move.w  #$8174,(a6)             ; display on, vblank interrupt on
                move.w  #$2000,sr

; ---------------------------------------------------------------------------------------------
; Each frame: copy the table prepared in RAM into VRAM while the VDP is in its vertical
; blank, then compute the next one during the display.
; ---------------------------------------------------------------------------------------------
main:           move.w  frame_count,d0
.wait:          cmp.w   frame_count,d0
                beq.s   .wait

                move.w  #HSCROLL,d0
                bsr     vram_write
                lea     scroll_table,a0
                move.w  #224-1,d1
.copy:          move.l  (a0)+,(a5)              ; plane A word, plane B word
                dbra    d1,.copy

                bsr     make_waves
                bra.s   main

; make_waves: line l gets
;   plane A: 12 x sin(2l + 3t)            the text sways, the wave travels up
;   plane B: 8 x sin(2l - 2t) - t / 2     the squares ripple and drift right
; (sines from a 256-entry table; t = frame_count). Positive values move the plane right.
make_waves:     lea     scroll_table,a0
                lea     sine(pc),a1
                move.w  frame_count,d6
                move.w  d6,d4                   ; d4 = 3t, the phase of plane A's wave
                add.w   d4,d4
                add.w   d6,d4
                move.w  d6,d5                   ; d5 = -2t, plane B's
                add.w   d5,d5
                neg.w   d5
                lsr.w   #1,d6                   ; d6 = t/2: plane B's drift
                moveq   #0,d7                   ; line
.line:          move.w  d7,d0
                add.w   d0,d0
                add.w   d4,d0
                andi.w  #255,d0
                move.b  (a1,d0.w),d0
                ext.w   d0
                muls    #3,d0
                asr.w   #5,d0                   ; -12..+11
                move.w  d0,(a0)+
                move.w  d7,d0
                add.w   d0,d0
                add.w   d5,d0
                andi.w  #255,d0
                move.b  (a1,d0.w),d0
                ext.w   d0
                asr.w   #4,d0                   ; -8..+7
                add.w   d6,d0
                move.w  d0,(a0)+
                addq.w  #1,d7
                cmp.w   #224,d7
                bne.s   .line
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

; load_big_font: the same font with every pixel doubled both ways: each character becomes
; 4 tiles, top left, top right, bottom left, bottom right. Tile (tx,ty) row r shows glyph row
; ty*4 + r/2, bits 7-4 (tx = 0) or 3-0 (tx = 1), each repeated. Colours 5-8 from top to bottom.
load_big_font:
.char:          moveq   #0,d5                   ; quarter: bit 1 = ty, bit 0 = tx
.quarter:       moveq   #0,d6                   ; row in the tile
.row:           move.w  d5,d0
                andi.w  #2,d0
                add.w   d0,d0                   ; ty * 4
                move.w  d6,d1
                lsr.w   #1,d1
                add.w   d1,d0                   ; glyph row
                move.b  (a0,d0.w),d1
                btst    #0,d5
                beq.s   .left
                lsl.b   #4,d1                   ; right half: bits 3-0 up into 7-4
.left:          move.w  d0,d3                   ; colour 5 + glyph row / 2
                lsr.w   #1,d3
                addq.w  #5,d3
                moveq   #0,d2
                moveq   #4-1,d4
.pixel:         lsl.l   #8,d2                   ; two pixels at a time
                add.b   d1,d1
                bcc.s   .clear
                or.b    d3,d2
                lsl.b   #4,d3
                or.b    d3,d2
                lsr.b   #4,d3
.clear:         dbra    d4,.pixel
                move.l  d2,(a5)
                addq.w  #1,d6
                cmp.w   #8,d6
                bne.s   .row
                addq.w  #1,d5
                cmp.w   #4,d5
                bne.s   .quarter
                addq.l  #8,a0                   ; next character
                dbra    d7,.char
                rts

; print: a1 = zero-terminated text, d0 = VRAM address of the first cell (palette 0).
print:          bsr     vram_write
                moveq   #0,d0
.char:          move.b  (a1)+,d0
                beq.s   .done
                add.w   #FONT_TILE-32,d0
                move.w  d0,(a5)
                bra.s   .char
.done:          rts

; print_big: a1 = text, d0 = VRAM address of the top left cell. Two rows of cells: the top
; halves of the letters, then 64 cells (one plane row) further on, the bottom halves.
print_big:      move.w  d0,d5
                move.l  a1,a2
                moveq   #0,d4                   ; 0: top row, 2: bottom row
.half:          move.w  d5,d0
                bsr     vram_write
                move.l  a2,a1
.char:          moveq   #0,d0
                move.b  (a1)+,d0
                beq.s   .end
                sub.w   #32,d0
                lsl.w   #2,d0                   ; 4 tiles a character
                add.w   #BIG_TILE,d0
                add.w   d4,d0                   ; + 2 for the bottom row
                move.w  d0,(a5)                 ; left tile
                addq.w  #1,d0
                move.w  d0,(a5)                 ; right tile
                bra.s   .char
.end:           add.w   #64*2,d5
                addq.w  #2,d4
                cmp.w   #4,d4
                bne.s   .half
                rts

vblank:         addq.w  #1,frame_count
                rte
fault:          bra.s   fault

; ---------------------------------------------------------------------------------------------
vdp_registers:  dc.w    $8004, $8134, $8230, $8334, $8407, $8578, $8600, $8700, $8AFF
                dc.w    $8B03                   ; 11: per-line horizontal scroll (HSCR = 11)
                dc.w    $8C81, $8D3D, $8E00, $8F02, $9001, $9100, $9200
vdp_registers_end:

palettes:       ; 0: small text 1-4 (white), big text 5-8 (gold to orange)
                dc.w    $0000,$0EEE,$0EEE,$0CCC,$0AAA,$06EE,$04CE,$02AE,$008E,0,0,0,0,0,0,0
                ; 1: the squares, two blues with lighter edges
                dc.w    $0000,$0620,$0840,$0A60,$0C82,0,0,0,0,0,0,0,0,0,0,0
                dcb.w   32,0

squares:        dc.l    $22222222               ; TILE_DARK
                dc.l    $21111111
                dc.l    $21111111
                dc.l    $21111111
                dc.l    $21111111
                dc.l    $21111111
                dc.l    $21111111
                dc.l    $21111111
                dc.l    $44444444               ; TILE_LIGHT
                dc.l    $43333333
                dc.l    $43333333
                dc.l    $43333333
                dc.l    $43333333
                dc.l    $43333333
                dc.l    $43333333
                dc.l    $43333333

word1:          dc.b    "NECRO",0
word2:          dc.b    "ASSEMBLER",0
caption:        dc.b    "ONE SCROLL VALUE PER LINE",0
                even

sine:
        dc.b    0,3,6,9,12,16,19,22,25,28,31,34,37,40,43,46
        dc.b    49,51,54,57,60,63,65,68,71,73,76,78,81,83,85,88
        dc.b    90,92,94,96,98,100,102,104,106,107,109,111,112,113,115,116
        dc.b    117,118,120,121,122,122,123,124,125,125,126,126,126,127,127,127
        dc.b    127,127,127,127,126,126,126,125,125,124,123,122,122,121,120,118
        dc.b    117,116,115,113,112,111,109,107,106,104,102,100,98,96,94,92
        dc.b    90,88,85,83,81,78,76,73,71,68,65,63,60,57,54,51
        dc.b    49,46,43,40,37,34,31,28,25,22,19,16,12,9,6,3
        dc.b    0,-3,-6,-9,-12,-16,-19,-22,-25,-28,-31,-34,-37,-40,-43,-46
        dc.b    -49,-51,-54,-57,-60,-63,-65,-68,-71,-73,-76,-78,-81,-83,-85,-88
        dc.b    -90,-92,-94,-96,-98,-100,-102,-104,-106,-107,-109,-111,-112,-113,-115,-116
        dc.b    -117,-118,-120,-121,-122,-122,-123,-124,-125,-125,-126,-126,-126,-127,-127,-127
        dc.b    -127,-127,-127,-127,-126,-126,-126,-125,-125,-124,-123,-122,-122,-121,-120,-118
        dc.b    -117,-116,-115,-113,-112,-111,-109,-107,-106,-104,-102,-100,-98,-96,-94,-92
        dc.b    -90,-88,-85,-83,-81,-78,-76,-73,-71,-68,-65,-63,-60,-57,-54,-51
        dc.b    -49,-46,-43,-40,-37,-34,-31,-28,-25,-22,-19,-16,-12,-9,-6,-3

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
