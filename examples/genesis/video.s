; Video: tiles, palettes and two planes make a title screen with text on a bevelled background.
; Sets up the VDP (320x224, two 64x32-tile planes), loads four palettes into colour RAM, draws
; an 8x8 font and a background tile into video RAM and fills the planes' name tables: plane B
; holds the background and a dark panel, plane A the text in front of it.
;
;   necro -t genesis -o video.bin examples/genesis/video.s

; ---------------------------------------------------------------------------------------------
; Where things go in the 64 KiB of video RAM (the VDP registers below point at these)
; ---------------------------------------------------------------------------------------------
PLANE_A         equ     $C000           ; plane A name table: 64x32 words
PLANE_B         equ     $E000           ; plane B name table
SPRITES         equ     $F000           ; sprite attribute table (unused here)
HSCROLL         equ     $F400           ; horizontal scroll table

; tile numbers: tile n lives at VRAM address n*32
TILE_BG         equ     1               ; the bevelled background block
TILE_PANEL      equ     2               ; a solid tile for the panel
FONT_TILE       equ     3               ; ' ' (ASCII 32) is tile 3, '!' tile 4...

; a name table entry: priority (bit 15), palette (14-13), flips (12-11), tile (10-0)
PAL0            equ     $0000
PAL1            equ     $2000
PAL2            equ     $4000
PAL3            equ     $6000

; VRAM address of the cell (x,y) of a 64-cell-wide plane
cell            macro
                dc.w    \1+((\3)*64+(\2))*2
                endm

; ---------------------------------------------------------------------------------------------
; 68000 vector table: the stack pointer and entry point, then one handler per exception.
; The level 6 interrupt (vector $78) is the VDP's vertical blank.
; ---------------------------------------------------------------------------------------------
                dc.l    $00FFFE00, start
                dcb.l   28, fault       ; $08-$74: errors, traps, interrupt levels 1-5
                dc.l    vblank          ; $78: level 6, vertical blank
                dc.l    fault           ; $7C: level 7
                dcb.l   32, fault       ; $80-$FC: TRAP #0-15 and reserved

; The cartridge header at $100: "SEGA MEGA DRIVE", the names, and the checksum and ROM size
; that the assembler fills in at the end.
                .cartridge
                .cartridge_title "NECROASSEMBLER VIDEO EXAMPLE"

; ---------------------------------------------------------------------------------------------
start:          move.w  #$2700,sr       ; supervisor mode, all interrupts masked

; Consoles with TMSS (IO_VERSION bits 3-0 non-zero) lock the VDP until 'SEGA' is written.
                move.b  IO_VERSION,d0
                andi.b  #$0F,d0
                beq.s   .no_tmss
                move.l  #'SEGA',TMSS
.no_tmss:
                lea     VDP_DATA,a5     ; a5 = data port, a6 = control port
                lea     VDP_CTRL,a6
                move.w  (a6),d0         ; reading the status resets a half-written command

; The VDP registers: each word is $8000 + register*$100 + value.
                lea     vdp_registers(pc),a0
                moveq   #(vdp_registers_end-vdp_registers)/2-1,d1
.reg:           move.w  (a0)+,(a6)
                dbra    d1,.reg

; Clear all 64 KiB of VRAM, then the 128 bytes of CRAM and 80 of VSRAM. A command long on the
; control port picks the memory and the address; the address then advances by register $0F (2)
; after each word written to the data port.
                move.l  #$40000000,(a6) ; VRAM write at 0
                moveq   #0,d0
                move.w  #$10000/4-1,d1
.vram:          move.l  d0,(a5)
                dbra    d1,.vram
                move.l  #$C0000000,(a6) ; CRAM write at 0
                moveq   #128/4-1,d1
.cram:          move.l  d0,(a5)
                dbra    d1,.cram
                move.l  #$40000010,(a6) ; VSRAM write at 0
                moveq   #80/4-1,d1
.vsram:         move.l  d0,(a5)
                dbra    d1,.vsram

; Palettes: 64 colours, four palettes of 16, each word %0000BBB0GGG0RRR0.
                move.l  #$C0000000,(a6)
                lea     palettes(pc),a0
                moveq   #64/2-1,d1
.pal:           move.l  (a0)+,(a5)
                dbra    d1,.pal

; Tiles. A tile is 8 rows of 4 bytes: one hex digit (4 bits) per pixel, the colour index in
; the tile's palette. The background tile is written as is; the panel tile is solid colour 1.
                move.w  #TILE_BG*32,d0
                bsr     vram_write
                lea     bg_tile(pc),a0
                moveq   #8-1,d1
.bg:            move.l  (a0)+,(a5)
                dbra    d1,.bg
                move.l  #$11111111,d0   ; TILE_PANEL follows TILE_BG in VRAM
                moveq   #8-1,d1
.panel:         move.l  d0,(a5)
                dbra    d1,.panel

; The font is stored with one bit per pixel to keep it small; load_font widens it to 4 bits.
                move.w  #FONT_TILE*32,d0
                bsr     vram_write
                lea     font(pc),a0
                moveq   #FONT_CHARS-1,d7
                bsr     load_font

; Plane B: the background block everywhere (64x32 cells), palette 1...
                move.w  #PLANE_B,d0
                bsr     vram_write
                move.w  #PAL1+TILE_BG,d0
                move.w  #64*32-1,d1
.fill_b:        move.w  d0,(a5)
                dbra    d1,.fill_b

; ...and a 28x9-cell panel in the middle, palette 2. Each row of the panel is a new address.
                move.w  #PLANE_B+(9*64+6)*2,d2  ; top left cell (6,9)
                moveq   #9-1,d3                 ; rows
.panel_row:     move.w  d2,d0
                bsr     vram_write
                moveq   #28-1,d1
.panel_cell:    move.w  #PAL2+TILE_PANEL,(a5)
                dbra    d1,.panel_cell
                add.w   #64*2,d2                ; next row: 64 cells further
                dbra    d3,.panel_row

; Plane A: the text, centred in the 40 visible columns. Palette 0 is a white-to-gold gradient,
; palette 3 a light blue one: load_font gave each font row a different colour index.
                lea     texts(pc),a1
.next_text:     move.w  (a1)+,d0                ; VRAM address of the first cell, 0 ends
                beq.s   .texts_done
                move.w  (a1)+,d1                ; palette bits
                bsr     print                   ; a1 now points after the string
                bra.s   .next_text
.texts_done:

; Display on (register 1: DISP, vertical interrupt, Mega Drive mode), interrupts on.
                move.w  #$8174,(a6)
                move.w  #$2000,sr

; The picture is done: the VDP draws it from video RAM every frame without the CPU's help.
main:           stop    #$2000                  ; sleep until the next interrupt
                bra.s   main

; ---------------------------------------------------------------------------------------------
; vram_write: sets a VRAM write at the address in d0.w.
; The command long is CD1 CD0 A13..A0 in the high word and A15 A14 in bits 1-0 of the low one.
; ---------------------------------------------------------------------------------------------
vram_write:     andi.l  #$FFFF,d0
                lsl.l   #2,d0                   ; A15-A14 into bits 17-16
                lsr.w   #2,d0                   ; A13-A0 back down in the low word
                swap    d0                      ; A13-A0 high, A15-A14 low
                ori.l   #$40000000,d0           ; code 1: VRAM write
                move.l  d0,(a6)
                rts

; ---------------------------------------------------------------------------------------------
; load_font: a0 = 1-bit font, 8 bytes a character, d7 = characters - 1. Writes 4-bit tiles to
; the data port: a set bit becomes colour 1 + row/2 (1,1,2,2,3,3,4,4), a clear one colour 0
; (transparent, so the plane behind shows through).
; ---------------------------------------------------------------------------------------------
load_font:
.char:          moveq   #0,d6                   ; row 0-7
.row:           move.b  (a0)+,d1                ; 8 pixels, leftmost in bit 7
                move.w  d6,d3
                lsr.w   #1,d3
                addq.w  #1,d3                   ; this row's colour
                moveq   #0,d2
                moveq   #8-1,d4
.pixel:         lsl.l   #4,d2                   ; make room for the next pixel
                add.b   d1,d1                   ; next bit into the carry
                bcc.s   .clear
                or.b    d3,d2
.clear:         dbra    d4,.pixel
                move.l  d2,(a5)                 ; one row of the tile
                addq.w  #1,d6
                cmp.w   #8,d6
                bne.s   .row
                dbra    d7,.char
                rts

; ---------------------------------------------------------------------------------------------
; print: a1 = zero-terminated text, d0 = VRAM address of its first cell, d1 = palette bits.
; Writes one name table entry per character; leaves a1 after the text, at an even address.
; ---------------------------------------------------------------------------------------------
print:          bsr     vram_write
                moveq   #0,d0
.char:          move.b  (a1)+,d0
                beq.s   .done
                add.w   #FONT_TILE-32,d0        ; ASCII to tile number
                or.w    d1,d0
                move.w  d0,(a5)
                moveq   #0,d0
                bra.s   .char
.done:          move.l  a1,d0                   ; skip the padding byte, if any
                addq.l  #1,d0
                andi.w  #$FFFE,d0
                move.l  d0,a1
                rts

vblank:         rte
fault:          bra.s   fault

; ---------------------------------------------------------------------------------------------
; Data
; ---------------------------------------------------------------------------------------------
vdp_registers:  dc.w    $8004           ; 0: no horizontal interrupt
                dc.w    $8134           ; 1: display off for now, vblank int, DMA, Mega Drive mode
                dc.w    $8200+PLANE_A/$400      ; 2: plane A at $C000
                dc.w    $8334           ; 3: window at $D000 (unused)
                dc.w    $8400+PLANE_B/$2000     ; 4: plane B at $E000
                dc.w    $8500+SPRITES/$200      ; 5: sprites at $F000
                dc.w    $8600
                dc.w    $8700+$30       ; 7: backdrop = palette 3, colour 0
                dc.w    $8AFF           ; 10: horizontal interrupt counter (off)
                dc.w    $8B00           ; 11: whole-screen scrolling
                dc.w    $8C81           ; 12: H40 (320 pixels), no shadow/highlight, no interlace
                dc.w    $8D00+HSCROLL/$400      ; 13: H-scroll table at $F400
                dc.w    $8E00
                dc.w    $8F02           ; 15: auto-increment 2
                dc.w    $9001           ; 16: planes 64x32 cells
                dc.w    $9100           ; 17, 18: no window
                dc.w    $9200
vdp_registers_end:

palettes:       ; palette 0: text, white to gold
                dc.w    $0000,$0EEE,$0AEE,$06CE,$02AE,0,0,0,0,0,0,0,0,0,0,0
                ; palette 1: the background blocks, four blues (light, mid, dark, shadow)
                dc.w    $0000,$0200,$0420,$0640,$0A84,0,0,0,0,0,0,0,0,0,0,0
                ; palette 2: the panel, a dark navy
                dc.w    $0000,$0200,0,0,0,0,0,0,0,0,0,0,0,0,0,0
                ; palette 3: backdrop and light blue text
                dc.w    $0000,$0FEC,$0EC8,$0EA6,$0C84,0,0,0,0,0,0,0,0,0,0,0

; The background tile: one long per row, one hex digit per pixel (colours of palette 1).
bg_tile:        dc.l    $44444443
                dc.l    $43333332
                dc.l    $43222221
                dc.l    $43222221
                dc.l    $43222221
                dc.l    $43222221
                dc.l    $43111111
                dc.l    $32111111

; Texts: cell address, palette bits, the characters.
texts:          cell    PLANE_A,13,10
                dc.w    PAL0
                dc.b    "NECROASSEMBLER",0
                even
                cell    PLANE_A,12,12
                dc.w    PAL3
                dc.b    "SEGA MEGA DRIVE",0
                even
                cell    PLANE_A,10,14
                dc.w    PAL3
                dc.b    "TILES PALETTES PLANES",0
                even
                cell    PLANE_A,12,16
                dc.w    PAL0
                dc.b    "320 X 224 PIXELS",0
                even
                dc.w    0

; 8x8 font, ASCII 32 (space) to 90 (Z), one byte per row, leftmost pixel in bit 7.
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
