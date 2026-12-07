; Scroll: two planes scroll at different speeds in both directions, under a fixed title bar.
; Plane B (a checkerboard) drifts slowly up and left, plane A (gems) moves faster and sways up
; and down: parallax. Horizontal scroll values go in the H-scroll table in video RAM, vertical
; ones in VSRAM; the title bar is the window plane, which never scrolls.
;
;   necro -t genesis -o scroll.bin examples/genesis/scroll.s

PLANE_A         equ     $C000
WINDOW          equ     $D000           ; window name table: 64 cells a row in H40
PLANE_B         equ     $E000
SPRITES         equ     $F000
HSCROLL         equ     $F400           ; H-scroll table: plane A word, plane B word

FONT_TILE       equ     1               ; tiles 1-59: font
TILE_DARK       equ     60              ; checkerboard squares
TILE_LIGHT      equ     61
GEM_TILE        equ     64              ; 64-67: a 16x16 gem (2x2 tiles)

PAL0            equ     $0000
PAL1            equ     $2000
PAL2            equ     $4000

frame_count     equ     RAM             ; word, counted by the vblank interrupt

                dc.l    $00FFFE00, start
                dcb.l   28, fault
                dc.l    vblank          ; $78: level 6, vertical blank
                dc.l    fault
                dcb.l   32, fault

                .cartridge
                .cartridge_title "NECROASSEMBLER SCROLL EXAMPLE"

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
                clr.w   frame_count

; Tiles: the font on a solid background (colour 15), the two squares, the gem.
                move.w  #FONT_TILE*32,d0
                bsr     vram_write
                lea     font(pc),a0
                moveq   #FONT_CHARS-1,d7
                bsr     load_font
                lea     squares(pc),a0          ; TILE_DARK and TILE_LIGHT follow the font
                moveq   #16-1,d1
.sq:            move.l  (a0)+,(a5)
                dbra    d1,.sq
                move.w  #GEM_TILE*32,d0
                bsr     vram_write
                lea     gem(pc),a0
                bsr     load_sprite16           ; column order: TL, BL, TR, BR

; Plane B, 64x32 cells: a checkerboard of 2x2-cell squares.
                move.w  #PLANE_B,d0
                bsr     vram_write
                moveq   #0,d3                   ; y
.b_row:         moveq   #0,d2                   ; x
.b_cell:        move.w  d2,d0
                eor.w   d3,d0
                btst    #1,d0                   ; bit 1 of x xor y: which colour of square
                beq.s   .dark
                move.w  #PAL1+TILE_LIGHT,(a5)
                bra.s   .b_next
.dark:          move.w  #PAL1+TILE_DARK,(a5)
.b_next:        addq.w  #1,d2
                cmp.w   #64,d2
                bne.s   .b_cell
                addq.w  #1,d3
                cmp.w   #32,d3
                bne.s   .b_row

; Plane A: a gem every 8 cells, every 4 rows, staggered by 4 on alternate gem rows. Cells
; without a gem are 0: tile 0 is empty, so plane B shows through.
                move.w  #PLANE_A,d0
                bsr     vram_write
                moveq   #0,d3                   ; y
.a_row:         moveq   #0,d2                   ; x
.a_cell:        move.w  d3,d0                   ; stagger: 4 on odd gem rows
                andi.w  #4,d0
                move.w  d2,d1
                sub.w   d0,d1
                andi.w  #7,d1                   ; d1 = x within the 8-cell repeat
                move.w  d3,d0
                andi.w  #3,d0                   ; d0 = y within the 4-row repeat
                moveq   #0,d4
                cmp.w   #2,d1
                bhs.s   .a_put
                cmp.w   #2,d0
                bhs.s   .a_put
                add.w   d1,d1                   ; tile = GEM + x*2 + y (column order)
                add.w   d0,d1
                move.w  #PAL2+GEM_TILE,d4
                add.w   d1,d4
.a_put:         move.w  d4,(a5)
                addq.w  #1,d2
                cmp.w   #64,d2
                bne.s   .a_cell
                addq.w  #1,d3
                cmp.w   #32,d3
                bne.s   .a_row

; The window: the top two rows (register $12 = 2: 2 x 8 lines from the top) show the window
; name table instead of plane A, unscrolled. A row of the window is 64 cells in H40.
                move.w  #WINDOW,d0
                bsr     vram_write
                move.w  #FONT_TILE,d0           ; a space: solid colour 15
                move.w  #64*2-1,d1
.w_clear:       move.w  d0,(a5)
                dbra    d1,.w_clear
                move.w  #WINDOW+(0*64+7)*2,d0
                lea     title(pc),a1
                bsr     print
                move.w  #WINDOW+(1*64+5)*2,d0
                lea     subtitle(pc),a1
                bsr     print

                move.w  #$8174,(a6)             ; display on, vblank interrupt on
                move.w  #$2000,sr

; ---------------------------------------------------------------------------------------------
; Every frame, during the vertical blank:
;   H-scroll table (VRAM): plane A X, plane B X. Larger values move the plane right.
;   VSRAM word 0: plane A Y, word 1: plane B Y. Larger values move the plane up.
; The planes are 512x256 pixels and wrap around, so the values can just keep counting.
; ---------------------------------------------------------------------------------------------
main:           move.w  frame_count,d0
.wait:          cmp.w   frame_count,d0
                beq.s   .wait
                move.w  frame_count,d6

                move.w  #HSCROLL,d0
                bsr     vram_write
                move.w  d6,d0                   ; plane A: 2 pixels a frame to the left
                add.w   d0,d0
                neg.w   d0
                move.w  d0,(a5)
                move.w  d6,d0                   ; plane B: half a pixel a frame to the left
                lsr.w   #1,d0
                neg.w   d0
                move.w  d0,(a5)

                move.l  #$40000010,(a6)         ; VSRAM write at 0
                move.w  d6,d0                   ; plane A: up and down, 32 pixels each way
                add.w   d0,d0
                andi.w  #255,d0
                lea     sine(pc),a0
                move.b  (a0,d0.w),d0
                ext.w   d0
                asr.w   #2,d0
                move.w  d0,(a5)
                move.w  d6,d0                   ; plane B: upwards, a quarter
                lsr.w   #2,d0                   ; of a pixel a frame
                move.w  d0,(a5)
                bra.s   main

; ---------------------------------------------------------------------------------------------
vram_write:     andi.l  #$FFFF,d0               ; d0.w = VRAM address: set a VRAM write
                lsl.l   #2,d0
                lsr.w   #2,d0
                swap    d0
                ori.l   #$40000000,d0
                move.l  d0,(a6)
                rts

; load_font: a0 = 1-bit font, d7 = characters - 1. Set bits become colours 1-4 (two rows
; each), clear ones colour 15, so the text has a solid background.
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
                bra.s   .next
.clear:         or.b    #15,d2
.next:          dbra    d4,.pixel
                move.l  d2,(a5)
                addq.w  #1,d6
                cmp.w   #8,d6
                bne.s   .row
                dbra    d7,.char
                rts

; load_sprite16: a0 = 16x16 picture, a character per pixel ('.' = 0); writes 4 tiles,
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
                or.b    d1,d2
.clear:         dbra    d4,.pixel
                move.l  d2,(a5)
                lea     8(a2),a2
                dbra    d6,.row
                addq.w  #8,d5
                cmp.w   #16,d5
                bne.s   .column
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

vblank:         addq.w  #1,frame_count
                rte
fault:          bra.s   fault

; ---------------------------------------------------------------------------------------------
vdp_registers:  dc.w    $8004, $8134
                dc.w    $8200+PLANE_A/$400
                dc.w    $8300+WINDOW/$400       ; 3: window at $D000
                dc.w    $8400+PLANE_B/$2000
                dc.w    $8500+SPRITES/$200
                dc.w    $8600, $8700, $8AFF
                dc.w    $8B00                   ; 11: one H and one V scroll for the whole screen
                dc.w    $8C81
                dc.w    $8D00+HSCROLL/$400
                dc.w    $8E00, $8F02
                dc.w    $9001                   ; 16: planes 64x32 cells (512x256 pixels)
                dc.w    $9100                   ; 17: no window columns
                dc.w    $9202                   ; 18: window = the top 2 rows of cells
vdp_registers_end:

palettes:       ; 0: title text, white to gold on navy (15)
                dc.w    $0000,$0EEE,$0AEE,$06CE,$02AE,0,0,0,0,0,0,0,0,0,0,$0400
                ; 1: checkerboard, dark and light purple with edges
                dc.w    $0000,$0402,$0624,$0846,$0A68,0,0,0,0,0,0,0,0,0,0,0
                ; 2: gem: light, mid, dark faces, outline, highlight
                dc.w    $0000,$02CE,$008C,$004A,$0024,$08EE,0,0,0,0,0,0,0,0,0,0
                dc.w    0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0

; Two 8x8 tiles, one long per row, a hex digit per pixel.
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

title:          dc.b    "SCROLLING: PLANES A AND B",0
subtitle:       dc.b    "THE WINDOW PLANE DOES NOT MOVE",0
                even

gem:
                dc.b    "................"
                dc.b    ".......44......."
                dc.b    "......4514......"
                dc.b    ".....455114....."
                dc.b    "....45551114...."
                dc.b    "...4555511114..."
                dc.b    "..455555111114.."
                dc.b    ".45555551111114."
                dc.b    ".42222223333334."
                dc.b    "..422222333334.."
                dc.b    "...4222233334..."
                dc.b    "....42223334...."
                dc.b    ".....422334....."
                dc.b    "......4234......"
                dc.b    ".......44......."
                dc.b    "................"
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
