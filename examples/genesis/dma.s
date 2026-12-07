; DMA: the VDP copies tiles and colours from 68000 memory every frame, and fills video RAM.
; Each frame the CPU draws a 32x32-pixel ripple into work RAM as 16 tiles; a DMA moves those
; 512 bytes into video RAM during the vertical blank, and another moves a pulsing palette into
; colour RAM. At start-up a DMA brings in the font, and VRAM fills clear the memory and make
; the panel's border tile.
;
;   necro -t genesis -o dma.bin examples/genesis/dma.s

PLANE_A         equ     $C000
PLANE_B         equ     $E000
SPRITES         equ     $F000
HSCROLL         equ     $F400

FONT_TILE       equ     1               ; tiles 1-59: font (on a solid background)
BORDER_TILE     equ     60              ; made by a VRAM fill
RIPPLE_TILE     equ     64              ; 64-79: the 4x4 tiles of the ripple, row by row
FONT_CHARS      equ     59

PAL0            equ     $0000
PAL1            equ     $2000

                rsset   RAM
frame_count     rs.w    1
dma_command     rs.l    1               ; the DMA command, written from RAM (see dma)
text_palette    rs.w    16              ; palette 0, rebuilt each frame
rings           rs.b    1024            ; ring number of each pixel of the ripple
ripple_tiles    rs.b    512             ; the 16 ripple tiles, 4 bits a pixel
font_tiles      rs.b    FONT_CHARS*32

                dc.l    $00FFFE00, start
                dcb.l   28, fault
                dc.l    vblank          ; $78: level 6, vertical blank
                dc.l    fault
                dcb.l   32, fault

                .cartridge
                .cartridge_title "NECROASSEMBLER DMA EXAMPLE"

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

; ---------------------------------------------------------------------------------------------
; VRAM fill. Registers $13-$14: the length in bytes; $17 = $80: fill mode. The command is a
; VRAM write with CD5 (+$80) set; the fill starts when a word is written to the data port:
; that word goes to the first address, then its high byte to each following byte. With an
; auto-increment of 1, every byte is filled. The 68000 keeps running during a fill, so it
; polls the status register's DMA busy bit (1) before touching the VDP again.
; ---------------------------------------------------------------------------------------------
                move.w  #$8F01,(a6)             ; increment 1 for fills
                move.w  #$93FF,(a6)             ; length $FFFF: all of VRAM
                move.w  #$94FF,(a6)
                move.w  #$9780,(a6)             ; VRAM fill
                move.l  #$40000080,(a6)         ; VRAM write at 0, DMA
                move.w  #$0000,(a5)             ; the fill value
                bsr     dma_wait
                move.w  #$9320,(a6)             ; 32 bytes: one tile of colour 5
                move.w  #$9400,(a6)
                move.w  #$9780,(a6)
                move.w  #BORDER_TILE*32,d0
                bsr     vram_command
                ori.l   #$80,d0
                move.l  d0,(a6)
                move.w  #$5555,(a5)
                bsr     dma_wait
                move.w  #$8F02,(a6)             ; back to word steps

; CRAM and VSRAM are small: the CPU clears VSRAM, a DMA loads the palettes from ROM.
                move.l  #$40000010,(a6)
                moveq   #0,d0
                moveq   #80/4-1,d1
.vsram:         move.l  d0,(a5)
                dbra    d1,.vsram
                move.l  #palettes,d0
                moveq   #64,d1                  ; words
                move.l  #$C0000000,d2           ; CRAM write at 0
                bsr     dma

; The font: widened from 1 to 4 bits a pixel into work RAM by the CPU, then one DMA.
                lea     font(pc),a0
                lea     font_tiles,a1
                moveq   #FONT_CHARS-1,d7
                bsr     expand_font
                move.w  #FONT_CHARS*32/2,d1     ; words
                move.w  #FONT_TILE*32,d0
                bsr     vram_command
                move.l  d0,d2
                move.l  #font_tiles,d0
                bsr     dma

; The ring number of each pixel of the ripple, in tile order: ((2x-31)^2 + (2y-31)^2) / 64,
; the squared distance from the centre, so the rings get closer towards the edge.
                lea     rings,a0
                moveq   #0,d7                   ; tile 0-15
.tile:          moveq   #0,d6                   ; row 0-7
.row:           moveq   #0,d5                   ; column 0-7
.pixel:         move.w  d7,d0                   ; x = (tile & 3) * 8 + column
                andi.w  #3,d0
                lsl.w   #3,d0
                add.w   d5,d0
                add.w   d0,d0
                sub.w   #31,d0
                muls    d0,d0
                move.w  d7,d1                   ; y = (tile >> 2) * 8 + row
                lsr.w   #2,d1
                lsl.w   #3,d1
                add.w   d6,d1
                add.w   d1,d1
                sub.w   #31,d1
                muls    d1,d1
                add.l   d1,d0
                lsr.l   #6,d0
                move.b  d0,(a0)+
                addq.w  #1,d5
                cmp.w   #8,d5
                bne.s   .pixel
                addq.w  #1,d6
                cmp.w   #8,d6
                bne.s   .row
                addq.w  #1,d7
                cmp.w   #16,d7
                bne.s   .tile

; Plane B: the 4x4-tile ripple repeated over the plane, palette 1.
                move.w  #PLANE_B,d0
                bsr     vram_command
                move.l  d0,(a6)
                moveq   #0,d3                   ; y
.b_row:         moveq   #0,d2                   ; x
.b_cell:        move.w  d3,d0
                andi.w  #3,d0
                lsl.w   #2,d0
                move.w  d2,d1
                andi.w  #3,d1
                add.w   d1,d0
                add.w   #PAL1+RIPPLE_TILE,d0
                move.w  d0,(a5)
                addq.w  #1,d2
                cmp.w   #64,d2
                bne.s   .b_cell
                addq.w  #1,d3
                cmp.w   #32,d3
                bne.s   .b_row

; Plane A: a panel with a border of the filled tile, the text inside.
                moveq   #9,d3                   ; rows 9-19, columns 4-35
.p_row:         move.w  d3,d0
                lsl.w   #6,d0
                addq.w  #4,d0
                add.w   d0,d0
                add.w   #PLANE_A,d0
                bsr     vram_command
                move.l  d0,(a6)
                moveq   #4,d2
.p_cell:        move.w  #FONT_TILE,d0           ; a space: the font's solid background
                cmp.w   #9,d3
                beq.s   .border
                cmp.w   #19,d3
                beq.s   .border
                cmp.w   #4,d2
                beq.s   .border
                cmp.w   #35,d2
                bne.s   .inside
.border:        move.w  #BORDER_TILE,d0
.inside:        move.w  d0,(a5)
                addq.w  #1,d2
                cmp.w   #36,d2
                bne.s   .p_cell
                addq.w  #1,d3
                cmp.w   #20,d3
                bne.s   .p_row
                lea     texts(pc),a1
.text:          move.w  (a1)+,d0
                beq.s   .texts_done
                bsr     print
                bra.s   .text
.texts_done:
                clr.w   frame_count
                move.w  #$8174,(a6)             ; display on, vblank interrupt, DMA allowed
                move.w  #$2000,sr

; ---------------------------------------------------------------------------------------------
; Each frame: wait for the vertical blank, start the two DMAs (they need the blank: during
; the display only a few bytes a line get through), then prepare the next frame in RAM.
; ---------------------------------------------------------------------------------------------
main:           move.w  frame_count,d0
.wait:          cmp.w   frame_count,d0
                beq.s   .wait

                move.w  #RIPPLE_TILE*32,d0
                bsr     vram_command
                move.l  d0,d2
                move.l  #ripple_tiles,d0
                move.w  #512/2,d1
                bsr     dma
                move.l  #text_palette,d0
                moveq   #16,d1
                move.l  #$C0000000,d2           ; CRAM palette 0
                bsr     dma

; The ripple: colour = (ring - time) & 15, two pixels a byte. Rings move outwards.
                move.w  frame_count,d6
                lea     rings,a0
                lea     ripple_tiles,a1
                move.w  #512-1,d7
.pair:          move.b  (a0)+,d0
                sub.b   d6,d0
                lsl.b   #4,d0                   ; left pixel in the high nibble
                move.b  (a0)+,d1
                sub.b   d6,d1
                andi.b  #$0F,d1
                or.b    d1,d0
                move.b  d0,(a1)+
                dbra    d7,.pair

; The text palette: white, its brightness k following a sine wave (k = 3..7, x $222).
                move.w  frame_count,d0
                add.w   d0,d0
                add.w   d0,d0
                andi.w  #255,d0
                lea     sine(pc),a0
                move.b  (a0,d0.w),d0
                ext.w   d0
                asr.w   #6,d0                   ; -2..+1
                addq.w  #5,d0                   ; k
                mulu    #$0222,d0
                lea     text_palette,a0
                clr.w   (a0)+                   ; colour 0
                move.w  d0,(a0)+                ; colours 1-4: the text, two rows each
                move.w  d0,(a0)+
                sub.w   #$0222,d0
                move.w  d0,(a0)+
                move.w  d0,(a0)+
                move.w  #$0AE6,(a0)+            ; colour 5: the border, green
                moveq   #9-1,d1
.clear:         clr.w   (a0)+
                dbra    d1,.clear
                move.w  #$0400,(a0)+            ; colour 15: the panel, navy
                bra     main

; ---------------------------------------------------------------------------------------------
; dma: d0.l = source address in 68000 memory (even), d1.w = length in words, d2.l = the
; command for the destination (VRAM, CRAM or VSRAM write). Register $13-$14: length;
; $15-$17: source address / 2 ($17 bit 7 = 0: a 68000 transfer). Setting CD5 in the command
; starts it; the 68000 is halted until the last word has been moved.
; The source must not cross a 128 KiB boundary. The last command word is written from work
; RAM, as Sega advises: on some consoles a DMA started by an instruction fetched from ROM
; can go wrong.
; ---------------------------------------------------------------------------------------------
dma:            move.w  #$9300,d3               ; $13: length, low byte
                move.b  d1,d3
                move.w  d3,(a6)
                lsr.w   #8,d1
                move.w  #$9400,d3               ; $14: length, high byte
                move.b  d1,d3
                move.w  d3,(a6)
                lsr.l   #1,d0                   ; the source in words
                move.w  #$9500,d3               ; $15: source bits 8-1
                move.b  d0,d3
                move.w  d3,(a6)
                lsr.l   #8,d0
                move.w  #$9600,d3               ; $16: source bits 16-9
                move.b  d0,d3
                move.w  d3,(a6)
                lsr.l   #8,d0
                move.w  #$9700,d3               ; $17: source bits 23-17
                move.b  d0,d3
                andi.b  #$7F,d3
                move.w  d3,(a6)
                ori.l   #$80,d2                 ; CD5: DMA
                move.l  d2,dma_command
                move.w  dma_command,(a6)
                move.w  dma_command+2,(a6)      ; the transfer happens here
                rts

dma_wait:       move.w  (a6),d0                 ; status bit 1: DMA busy (fills and copies)
                btst    #1,d0
                bne.s   dma_wait
                rts

; vram_command: d0.w = VRAM address -> d0.l = the VRAM write command for it.
vram_command:   andi.l  #$FFFF,d0
                lsl.l   #2,d0
                lsr.w   #2,d0
                swap    d0
                ori.l   #$40000000,d0
                rts

; expand_font: a0 = 1-bit font, a1 = destination, d7 = characters - 1. Set bits become
; colours 1-4 (two rows each), clear ones colour 15: the text sits on a solid background.
expand_font:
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
                move.l  d2,(a1)+
                addq.w  #1,d6
                cmp.w   #8,d6
                bne.s   .row
                dbra    d7,.char
                rts

; print: a1 = zero-terminated text, d0 = VRAM address of the first cell (palette 0).
; Leaves a1 after the text, at an even address.
print:          bsr     vram_command
                move.l  d0,(a6)
                moveq   #0,d0
.char:          move.b  (a1)+,d0
                beq.s   .done
                add.w   #FONT_TILE-32,d0
                move.w  d0,(a5)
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
vdp_registers:  dc.w    $8004
                dc.w    $8134                   ; 1: display off, vblank int, DMA on (M1)
                dc.w    $8230, $8334, $8407, $8578, $8600
                dc.w    $8710                   ; 7: backdrop = palette 1, colour 0
                dc.w    $8AFF, $8B00, $8C81, $8D3D, $8E00, $8F02, $9001, $9100, $9200
vdp_registers_end:

palettes:       ; palette 0 is replaced every frame from text_palette
                dc.w    0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
                ; palette 1: the ripple, dark blue to gold to white and back to violet
                dc.w    $0200,$0400,$0620,$0840,$0A60,$0C80,$0EA2,$0EC6
                dc.w    $0EEA,$0CCE,$0AAC,$088A,$0668,$0446,$0424,$0202
                dcb.w   32,0

texts:          dc.w    PLANE_A+(11*64+8)*2
                dc.b    "DMA: 68000 MEMORY TO VDP",0
                even
                dc.w    PLANE_A+(13*64+8)*2
                dc.b    "16 TILES A FRAME TO VRAM",0
                even
                dc.w    PLANE_A+(15*64+7)*2
                dc.b    "A PALETTE A FRAME TO CRAM",0
                even
                dc.w    PLANE_A+(17*64+6)*2
                dc.b    "BORDER AND CLEAR: VRAM FILL",0
                even
                dc.w    0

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
