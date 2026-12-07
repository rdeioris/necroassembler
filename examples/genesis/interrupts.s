; Interrupts: a horizontal interrupt on every line paints rolling raster bars, vblank counts.
; The VDP raises level 4 (vector $70) at the end of each line when register $00 bit 4 is set and
; register $0A is 0, and level 6 (vector $78) at the start of the vertical blank. The line
; handler writes the next line's backdrop colour into CRAM; the vblank handler rewinds the
; colour pointer, rolls the bars and prints a frame counter.
;
;   necro -t genesis -o interrupts.bin examples/genesis/interrupts.s

PLANE_A         equ     $C000
PLANE_B         equ     $E000
SPRITES         equ     $F000
HSCROLL         equ     $F400

FONT_TILE       equ     1               ; tiles 1-59: font

                rsset   RAM
frame_count     rs.w    1
colours         rs.w    512             ; the bar pattern (256 lines), twice in a row

; Registers kept for the interrupt handlers (the main program never touches them):
;   a4 = the next line's colour, a5 = VDP_DATA, a6 = VDP_CTRL

                dc.l    $00FFFE00, start
                dcb.l   26, fault       ; $08-$6C
                dc.l    hblank          ; $70: level 4, horizontal interrupt
                dc.l    fault           ; $74: level 5
                dc.l    vblank          ; $78: level 6, vertical interrupt
                dc.l    fault           ; $7C: level 7
                dcb.l   32, fault

                .cartridge
                .cartridge_title "NECROASSEMBLER INTERRUPTS EXAMPLE"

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
                lea     texts(pc),a1
.text:          move.w  (a1)+,d0
                beq.s   .texts_done
                bsr     print
                bra.s   .text
.texts_done:

; The bar pattern: 4 bars of 64 lines. In each, lines 0-30 rise and fall in brightness
; (k = 1..7..1) and the rest is dark blue. A colour is k times the bar's hue unit:
; $002 adds red, $020 green, $200 blue (each 3-bit component, stored in bits 3-1 of a nibble).
                lea     colours,a0
                moveq   #0,d6                   ; line 0-255
.line:          move.w  d6,d0
                andi.w  #63,d0                  ; line within its bar
                sub.w   #15,d0
                bpl.s   .abs
                neg.w   d0
.abs:           lsr.w   #1,d0                   ; distance from the middle / 2: 0..
                moveq   #7,d1
                sub.w   d0,d1                   ; k = 7 - distance
                bgt.s   .lit
                move.w  #$0200,d2               ; between the bars
                bra.s   .store
.lit:           move.w  d6,d0
                lsr.w   #6,d0                   ; bar number 0-3
                add.w   d0,d0
                lea     hues(pc),a1
                move.w  (a1,d0.w),d2
                mulu    d1,d2                   ; k x hue
.store:         move.w  d2,(a0)
                move.w  d2,512(a0)              ; the second copy
                addq.l  #2,a0
                addq.w  #1,d6
                cmp.w   #256,d6
                bne.s   .line

                clr.w   frame_count
                lea     colours,a4
                move.w  #$8174,(a6)             ; display on, vertical interrupt on
                move.w  #$8014,(a6)             ; register 0: horizontal interrupt on
                move.w  #$2000,sr               ; accept levels 1-7

; The main program has nothing to do: all the work is in the interrupts.
main:           stop    #$2000
                bra.s   main

; ---------------------------------------------------------------------------------------------
; Level 4, at the end of every visible line: the backdrop (colour 0 of palette 0, picked by
; register 7) gets the next line's colour. Kept as short as possible: the horizontal
; blank is only a few microseconds. (Real consoles show a dot of the colour being written if a CRAM write
; lands outside the blank; MAME does not draw those.)
; ---------------------------------------------------------------------------------------------
hblank:         move.l  #$C0000000,(a6)         ; CRAM write at colour 0
                move.w  (a4)+,(a5)
                rte

; ---------------------------------------------------------------------------------------------
; Level 6, once a frame, at the start of the vertical blank. It is above level 4, so no line
; interrupt can break into its VDP accesses. The VDP's line counter reloads from register $0A
; during the blank, so the first line interrupt comes at the end of line 0 again.
; ---------------------------------------------------------------------------------------------
vblank:         movem.l d0-d2/a0,-(sp)
                addq.w  #1,frame_count
                move.w  frame_count,d0          ; the bars roll down a line each frame
                neg.w   d0
                andi.w  #255,d0
                add.w   d0,d0
                lea     colours,a4
                adda.w  d0,a4
                move.l  #$C0000000,(a6)         ; line 0's colour now, the rest from hblank
                move.w  (a4)+,(a5)

; The frame counter in hexadecimal, at cell (22,16) of plane A.
                move.w  #PLANE_A+(16*64+22)*2,d0
                bsr     vram_write
                move.w  frame_count,d1
                moveq   #4-1,d2
.digit:         rol.w   #4,d1                   ; the top nibble first
                move.w  d1,d0
                andi.w  #$F,d0
                move.b  hex_digits(pc,d0.w),d0
                add.w   #FONT_TILE-32,d0
                move.w  d0,(a5)
                dbra    d2,.digit
                movem.l (sp)+,d0-d2/a0
                rte

hex_digits:     dc.b    "0123456789ABCDEF"
hues:           dc.w    $0002, $0022, $0020, $0220      ; red, yellow, green, cyan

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

; print: a1 = zero-terminated text, d0 = VRAM address of the first cell (palette 0).
; Leaves a1 after the text, at an even address.
print:          bsr     vram_write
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

fault:          bra.s   fault

; ---------------------------------------------------------------------------------------------
vdp_registers:  dc.w    $8004                   ; 0: horizontal interrupt off during set-up
                dc.w    $8134, $8230, $8334, $8407, $8578, $8600
                dc.w    $8700                   ; 7: backdrop = palette 0, colour 0
                dc.w    $8A00                   ; 10: a horizontal interrupt every line
                dc.w    $8B00, $8C81, $8D3D, $8E00, $8F02, $9001, $9100, $9200
vdp_registers_end:

palettes:       dc.w    $0000,$0EEE,$0EEE,$0CCC,$0AAA,0,0,0,0,0,0,0,0,0,0,0
                dcb.w   48,0

texts:          dc.w    PLANE_A+(10*64+9)*2
                dc.b    "INTERRUPT-DRIVEN RASTER",0
                even
                dc.w    PLANE_A+(12*64+7)*2
                dc.b    "LEVEL 4: A COLOUR EVERY LINE",0
                even
                dc.w    PLANE_A+(14*64+9)*2
                dc.b    "LEVEL 6: ONCE A FRAME",0
                even
                dc.w    PLANE_A+(16*64+14)*2
                dc.b    "FRAMES:",0
                even
                dc.w    0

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
