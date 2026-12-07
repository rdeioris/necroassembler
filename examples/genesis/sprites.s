; Sprites: four ghosts float across the screen, animated over four frames.
; Each ghost is one 16x16 hardware sprite (2x2 tiles) with its own palette; the program rewrites
; the sprite attribute table in video RAM every vertical blank: position, animation frame,
; horizontal flip for the two walking left, and the link field that chains the sprites.
;
;   necro -t genesis -o sprites.bin examples/genesis/sprites.s

PLANE_A         equ     $C000
PLANE_B         equ     $E000
SPRITES         equ     $F000           ; sprite attribute table: 80 entries of 8 bytes
HSCROLL         equ     $F400

FONT_TILE       equ     1               ; tiles 1-59: the font (ASCII 32-90)
GHOST_TILE      equ     64              ; tiles 64-79: four frames of 2x2 tiles
GHOSTS          equ     4

PAL0            equ     $0000
PAL1            equ     $2000
PAL2            equ     $4000
PAL3            equ     $6000
HFLIP           equ     $0800           ; name table / sprite pattern bit 11

frame_count     equ     RAM             ; word: incremented by the vblank interrupt

                dc.l    $00FFFE00, start
                dcb.l   28, fault
                dc.l    vblank          ; $78: level 6, vertical blank
                dc.l    fault
                dcb.l   32, fault

                .cartridge
                .cartridge_title "NECROASSEMBLER SPRITES EXAMPLE"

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
                move.l  #$C0000000,(a6)         ; the four palettes
                lea     palettes(pc),a0
                moveq   #64/2-1,d1
.pal:           move.l  (a0)+,(a5)
                dbra    d1,.pal
                clr.w   frame_count

; Font (colours 6-9 of palette 0) and a title on plane A.
                move.w  #FONT_TILE*32,d0
                bsr     vram_write
                lea     font(pc),a0
                moveq   #FONT_CHARS-1,d7
                moveq   #6,d5
                bsr     load_font
                move.w  #PLANE_A+(2*64+12)*2,d0
                lea     title(pc),a1
                bsr     print
                move.w  #PLANE_A+(25*64+6)*2,d0
                lea     caption(pc),a1
                bsr     print

; The ghost's four frames. A sprite bigger than one tile uses consecutive tiles numbered down
; each column first: for 2x2, top left, bottom left, top right, bottom right. Reading the
; 16x16 picture column by column (8 pixels wide, 16 rows) gives exactly that order.
                move.w  #GHOST_TILE*32,d0
                bsr     vram_write
                lea     ghost_frame0(pc),a0
                moveq   #4-1,d7
.frame:         bsr     load_sprite16
                lea     16*16(a0),a0
                dbra    d7,.frame

                move.w  #$8174,(a6)             ; display on, vblank interrupt on
                move.w  #$2000,sr

; ---------------------------------------------------------------------------------------------
; Every frame: wait for the vertical blank, then write the four sprite entries. During the
; blank the VDP is not drawing, so the table can change without tearing.
; A sprite entry (8 bytes):
;   word 0: Y + 128           word 1: size (bits 11-8) and link to the next sprite (6-0)
;   word 2: pattern (priority, palette, flips, first tile)     word 3: X + 128
; ---------------------------------------------------------------------------------------------
main:           move.w  frame_count,d0
.wait:          cmp.w   frame_count,d0
                beq.s   .wait

                move.w  #SPRITES,d0
                bsr     vram_write
                move.w  frame_count,d6          ; d6 = time in frames
                lea     ghosts(pc),a0
                lea     sine(pc),a1
                moveq   #0,d7                   ; d7 = ghost number
.ghost:         ; Y: a base line plus a sine wave, 8 pixels up and down
                move.w  d6,d0
                add.w   d0,d0
                add.w   d0,d0                   ; 4 sine steps a frame
                add.w   4(a0),d0                ; + this ghost's phase
                andi.w  #255,d0
                move.b  (a1,d0.w),d0
                ext.w   d0
                asr.w   #4,d0                   ; -8..+8
                add.w   2(a0),d0
                add.w   #128,d0
                move.w  d0,(a5)
                ; size 2x2 tiles (%0101) and the link: the next sprite, or 0 after the last
                move.w  d7,d0
                addq.w  #1,d0
                cmp.w   #GHOSTS,d0
                bne.s   .link
                moveq   #0,d0
.link:          ori.w   #$0500,d0
                move.w  d0,(a5)
                ; pattern: palette and flip from the table, the frame changes every 8 frames
                move.w  d6,d0
                lsr.w   #3,d0
                add.w   d7,d0                   ; each ghost one frame ahead of the previous
                andi.w  #3,d0
                lsl.w   #2,d0                   ; 4 tiles a frame
                add.w   #GHOST_TILE,d0
                move.w  6(a0),d1
                or.w    d1,d0
                move.w  d0,(a5)
                ; X: one pixel a frame, right, or left for the flipped ones. X is 9 bits, so
                ; the ghost leaves at one edge and comes back at the other by itself.
                move.w  (a0),d0
                btst    #11,d1                  ; HFLIP?
                bne.s   .left
                add.w   d6,d0
                bra.s   .x
.left:          sub.w   d6,d0
.x:             andi.w  #511,d0
                bne.s   .not_zero
                moveq   #1,d0                   ; X = 0 would mask the sprites after it
.not_zero:      move.w  d0,(a5)

                addq.l  #8,a0
                addq.w  #1,d7
                cmp.w   #GHOSTS,d7
                bne.s   .ghost
                bra     main

; ---------------------------------------------------------------------------------------------
; load_sprite16: a0 = a 16x16 picture, one character per pixel ('.' = 0, '1'-'9' = colour).
; Writes it to the data port as 4 tiles in sprite order: the left column, then the right.
; ---------------------------------------------------------------------------------------------
load_sprite16:  moveq   #0,d5                   ; column offset: 0, then 8
.column:        lea     (a0,d5.w),a2
                moveq   #16-1,d6                ; 16 rows = the top tile, then the bottom one
.row:           moveq   #0,d2
                moveq   #8-1,d4
.pixel:         lsl.l   #4,d2
                move.b  (a2)+,d1
                cmp.b   #'.',d1
                beq.s   .clear
                sub.b   #'0',d1
                or.b    d1,d2
.clear:         dbra    d4,.pixel
                move.l  d2,(a5)                 ; one row of a tile
                lea     8(a2),a2                ; same column, next row
                dbra    d6,.row
                addq.w  #8,d5
                cmp.w   #16,d5
                bne.s   .column
                rts

vram_write:     andi.l  #$FFFF,d0               ; d0.w = VRAM address: set a VRAM write
                lsl.l   #2,d0
                lsr.w   #2,d0
                swap    d0
                ori.l   #$40000000,d0
                move.l  d0,(a6)
                rts

; load_font: a0 = 1-bit font, d7 = characters - 1, d5 = first colour (rows get d5 + row/2).
load_font:
.char:          moveq   #0,d6
.row:           move.b  (a0)+,d1
                move.w  d6,d3
                lsr.w   #1,d3
                add.w   d5,d3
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
vdp_registers:  dc.w    $8004, $8134, $8230, $8334, $8407, $8578, $8600
                dc.w    $8700+$0E                       ; backdrop: palette 0, colour 14
                dc.w    $8AFF, $8B00, $8C81, $8D3D, $8E00, $8F02, $9001, $9100, $9200
vdp_registers_end:

; Ghost colours: 1 body, 2 shade, 3 eye white, 4 pupil, 5 outline. Palette 0 also has the
; text gradient (6-9) and the backdrop (14).
palettes:       dc.w    $0000,$002E,$0018,$0EEE,$0A22,$0202,$0EEE,$0CEE,$0ACE,$08AE,0,0,0,0,$0402,0
                dc.w    $0000,$0C8E,$086A,$0EEE,$0A22,$0202,0,0,0,0,0,0,0,0,0,0
                dc.w    $0000,$0EE2,$0AA0,$0EEE,$0A22,$0202,0,0,0,0,0,0,0,0,0,0
                dc.w    $0000,$028E,$004A,$0EEE,$0A22,$0202,0,0,0,0,0,0,0,0,0,0

; One line per ghost: start X (screen X + 128), base Y, bob phase, palette and flip.
ghosts:         dc.w    128+0,    72, 0,   PAL0
                dc.w    128+256,  72, 64,  PAL1
                dc.w    128+100, 144, 128, PAL2|HFLIP
                dc.w    128+356, 144, 192, PAL3|HFLIP

title:          dc.b    "HARDWARE SPRITES",0
caption:        dc.b    "4 GHOSTS, 4 FRAMES, 2X2 TILES",0
                even

; The four frames: only the hem (the last three rows) changes, rippling sideways.
ghost_frame0:
                dc.b    "......5555......"
                dc.b    "....55111155...."
                dc.b    "...5111111125..."
                dc.b    "..511111111125.."
                dc.b    "..511331113325.."
                dc.b    ".51133331333325."
                dc.b    ".51133441334425."
                dc.b    ".51133441334425."
                dc.b    ".51113311133125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51511151115125."
                dc.b    ".5..55..55..55.."
ghost_frame1:
                dc.b    "......5555......"
                dc.b    "....55111155...."
                dc.b    "...5111111125..."
                dc.b    "..511111111125.."
                dc.b    "..511331113325.."
                dc.b    ".51133331333325."
                dc.b    ".51133441334425."
                dc.b    ".51133441334425."
                dc.b    ".51113311133125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".5511151115112.."
                dc.b    "...55..55..55..."
ghost_frame2:
                dc.b    "......5555......"
                dc.b    "....55111155...."
                dc.b    "...5111111125..."
                dc.b    "..511111111125.."
                dc.b    "..511331113325.."
                dc.b    ".51133331333325."
                dc.b    ".51133441334425."
                dc.b    ".51133441334425."
                dc.b    ".51113311133125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    "..1115111511155."
                dc.b    "..55..55..55..5."
ghost_frame3:
                dc.b    "......5555......"
                dc.b    "....55111155...."
                dc.b    "...5111111125..."
                dc.b    "..511111111125.."
                dc.b    "..511331113325.."
                dc.b    ".51133331333325."
                dc.b    ".51133441334425."
                dc.b    ".51133441334425."
                dc.b    ".51113311133125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51111111111125."
                dc.b    ".51151115111525."
                dc.b    ".55..55..55..55."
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
