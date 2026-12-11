; The VDP's line renderer (crates/necro-vm/tests/genesis_programs.rs): draws a known scene and
; stops. Plane B is a scrolled field of tiles, plane A a band with a row of high-priority tiles,
; the window covers the top cell row and the right 16 pixels, and 10 sprites overlap the planes
; and each other: two that collide, four copies of one tile with each flip, a 4x4 one under plane
; A's high tiles, two that a sprite at X = 0 masks on some of their lines, and one that runs off
; the right edge. $FF0000 holds $600D once the display is on. The status is not read after that,
; so its sprite flags stay latched for the Rust test, which also hashes the frame buffer.

RESULT          equ     $FF0000
PATTERN         equ     $FF0100                 ; a row of name table words
VDP_DATA        equ     $C00000
VDP_CTRL        equ     $C00004

                dc.l    $00FFFE00, start
                dcb.l   62, fault               ; vectors 2-63
                .cartridge
                .cartridge_title "NECRO VM VDP RENDER"

start:          move.w  #$2700,sr
                move.l  #$53454741,$A14000      ; 'SEGA': unlock the VDP
                lea     VDP_DATA,a0
                lea     VDP_CTRL,a1
                move.w  #$8004,(a1)             ; reg 0: HINT off
                move.w  #$8114,(a1)             ; reg 1: display off, VINT off, DMA on, V28
                move.w  #$8230,(a1)             ; plane A at C000h
                move.w  #$832C,(a1)             ; window at B000h
                move.w  #$8407,(a1)             ; plane B at E000h
                move.w  #$8578,(a1)             ; sprites at F000h
                move.w  #$8700,(a1)             ; background: palette 0 colour 0
                move.w  #$8B00,(a1)             ; full scroll both ways
                move.w  #$8C81,(a1)             ; H40, no shadow/highlight, no interlace
                move.w  #$8D3D,(a1)             ; H scroll table at F400h
                move.w  #$9001,(a1)             ; 64x32-cell planes
                move.w  #$9193,(a1)             ; window: right of column 19 (pixels 304-319)
                move.w  #$9201,(a1)             ;   and above row 1 (lines 0-7)

                move.w  #$8F01,(a1)             ; fill B000h-CFFFh with 0: the window and plane A
                move.w  #$9300,(a1)             ; length 2000h bytes (plane B, the sprites'
                move.w  #$9420,(a1)             ; list and the scroll are all written below)
                move.w  #$9780,(a1)             ; fill
                move.l  #$70000082,(a1)         ; VRAM write at B000h, DMA
                move.w  #$0000,(a0)
.fill:          move.w  (a1),d0
                btst    #1,d0
                bne.s   .fill
                move.w  #$8F02,(a1)             ; auto-increment 2

                move.l  #$C0000000,(a1)         ; CRAM: the four palettes
                lea     palettes,a2
                moveq   #64-1,d1
.cram:          move.w  (a2)+,(a0)
                dbra    d1,.cram

; Tiles 0-47: tile 0 empty, tile n a square of colour n mod 16 (15 for 16, 32) with a
; transparent border on its left and right and a dotted top and bottom row.
                move.l  #$40000000,(a1)         ; VRAM write at 0000h
                moveq   #8-1,d1
.tile0:         move.l  #0,(a0)
                dbra    d1,.tile0
                moveq   #1,d2
.tile:          moveq   #0,d0
                move.w  d2,d0
                and.w   #15,d0
                bne.s   .colour
                moveq   #15,d0
.colour:        move.l  d0,d1                   ; the nibble in all 8 places
                lsl.l   #4,d1
                or.l    d1,d0
                move.l  d0,d1
                lsl.l   #8,d1
                or.l    d1,d0
                move.l  d0,d1
                swap    d1
                or.l    d1,d0
                move.l  d0,d3
                and.l   #$F0F0F0F0,d3           ; top and bottom: every other pixel
                and.l   #$0FFFFFF0,d0           ; between: the 6 in the middle
                move.l  d3,(a0)
                moveq   #6-1,d1
.rows:          move.l  d0,(a0)
                dbra    d1,.rows
                move.l  d3,(a0)
                addq.w  #1,d2
                cmp.w   #48,d2
                bne.s   .tile
; tiles 48 (an F, to see the flips) and 49 (a ball) follow at 0600h
                lea     tiles,a2
                moveq   #16-1,d1
.shapes:        move.l  (a2)+,(a0)
                dbra    d1,.shapes

; Plane B: every cell, tile 1 + (x + y) mod 8 of palette 1, low priority. Each row is 64 words
; of a 72-word pattern in RAM, from its word y mod 8.
                lea     PATTERN,a2
                moveq   #0,d3
.pattern:       move.w  d3,d0
                and.w   #7,d0
                add.w   #$2001,d0
                move.w  d0,(a2)+
                addq.w  #1,d3
                cmp.w   #72,d3
                bne.s   .pattern
                move.l  #$60000003,(a1)         ; VRAM write at E000h
                moveq   #0,d2                   ; y
.b_row:         move.w  d2,d0
                and.w   #7,d0
                add.w   d0,d0
                lea     PATTERN,a2
                add.w   d0,a2
                moveq   #32-1,d1
.b_cells:       move.l  (a2)+,(a0)
                dbra    d1,.b_cells
                addq.w  #1,d2
                cmp.w   #32,d2
                bne.s   .b_row

; Plane A: rows 8-19, columns 4-35, the F in palette 2, low; row 12, columns 10-20, the ball
; in palette 0, high.
                moveq   #8,d2
.a_row:         move.l  d2,d0
                lsl.l   #7,d0                   ; 128 bytes a row
                add.l   #$C000+4*2,d0
                bsr.w   set_vram
                moveq   #32-1,d1
.a_cell:        move.w  #$4030,(a0)
                dbra    d1,.a_cell
                addq.w  #1,d2
                cmp.w   #20,d2
                bne.s   .a_row
                move.l  #$C000+(12*64+10)*2,d0
                bsr.w   set_vram
                moveq   #11-1,d1
.a_ball:        move.w  #$8031,(a0)
                dbra    d1,.a_ball

; The window (64 cells a row in H40): rows 0-27, columns 0-39, tile 41 + x mod 4 of palette 3.
                lea     PATTERN,a2
                moveq   #0,d3
.w_pattern:     move.w  d3,d0
                and.w   #3,d0
                add.w   #$6000+41,d0
                move.w  d0,(a2)+
                addq.w  #1,d3
                cmp.w   #40,d3
                bne.s   .w_pattern
                moveq   #0,d2
.w_row:         move.l  d2,d0
                lsl.l   #7,d0
                add.l   #$B000,d0
                bsr.w   set_vram
                lea     PATTERN,a2
                moveq   #20-1,d1
.w_cells:       move.l  (a2)+,(a0)
                dbra    d1,.w_cells
                addq.w  #1,d2
                cmp.w   #28,d2
                bne.s   .w_row

                move.l  #$70000003,(a1)         ; the sprite table at F000h
                lea     sprites,a2
                moveq   #11*4-1,d1
.sprites:       move.w  (a2)+,(a0)
                dbra    d1,.sprites

                move.l  #$74000003,(a1)         ; H scroll at F400h: A 0, B 4
                move.w  #0,(a0)
                move.w  #4,(a0)
                move.l  #$40000010,(a1)         ; V scroll: A 0, B 2
                move.w  #0,(a0)
                move.w  #2,(a0)

                move.w  #$8144,(a1)             ; display on
                move.w  #$600D,RESULT
.done:          bra.s   .done

; Sets a VRAM write at the address in d0.l.
set_vram:       move.l  d0,d1
                and.l   #$3FFF,d0
                swap    d0
                rol.w   #2,d1                   ; address bits 15-14 to bits 1-0
                and.w   #3,d1
                move.w  d1,d0
                or.l    #$40000000,d0
                move.l  d0,(a1)
                rts

fault:          move.w  #$FA17,RESULT
.fault:         bra.s   .fault

palettes:       dc.w    $0400,$000E,$00E0,$0E00,$00EE,$0E0E,$0EE0,$0EEE
                dc.w    $0888,$000A,$00A0,$0A00,$00AA,$0A0A,$0AA0,$0444
                dc.w    $0200,$0006,$0060,$0600,$0066,$0606,$0660,$0666
                dc.w    $0024,$0042,$0204,$0240,$0402,$0420,$0222,$0AAA
                dc.w    $0000,$0048,$0084,$0408,$0480,$0804,$0840,$08AC
                dc.w    $0CA8,$0A8C,$0C8A,$08CA,$0ACE,$0ECA,$0CEA,$0EAC
                dc.w    $0000,$0E44,$04E4,$044E,$0EE4,$0E4E,$04EE,$0E88
                dc.w    $08E8,$088E,$0EE8,$0E8E,$08EE,$0CCC,$0666,$02E2

tiles:          dc.l    $77777777,$70000000,$70000000,$77777000 ; 48: an F
                dc.l    $70000000,$70000000,$70000000,$00000000
                dc.l    $00555500,$05555550,$55566555,$55666655 ; 49: a ball
                dc.l    $55666655,$55566555,$05555550,$00555500

; Y, size and link, attribute, X; positions are screen + 128.
sprites:        dc.w    128+24,$0501,$8001,128+24       ;  0 2x2, high: over 1 where they meet
                dc.w    128+28,$0502,$2005,128+32       ;  1 2x2, palette 1: collides with 0
                dc.w    128+40,$0003,$4030,128+100      ;  2 the F
                dc.w    128+40,$0004,$4830,128+110      ;  3 H flip
                dc.w    128+40,$0005,$5030,128+120      ;  4 V flip
                dc.w    128+40,$0006,$5830,128+130      ;  5 both
                dc.w    128+96,$0F07,$0009,128+60       ;  6 4x4, low: under A's high balls
                dc.w    128+100,$0008,$0031,0           ;  7 X = 0 after 6: masks 8 and 9
                dc.w    128+92,$0609,$6019,128+200      ;  8 2x3: lines 100-107 masked
                dc.w    128+104,$090A,$201F,128+250     ;  9 3x2: lines 104-107 masked
                dc.w    128+180,$0500,$A025,128+300     ; 10 2x2, high: off the right edge
