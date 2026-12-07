; Mode 7: a tiled floor turning, zooming in and out and drifting, under a title made of sprites.
; In mode 7 background 1 is a 1024x1024-pixel plane of 8x8 tiles with 256 colours, and the PPU
; draws every pixel through a 2x2 matrix (M7A-M7D) about a centre (M7X, M7Y): set to
; cos/sin times a zoom, it rotates and scales the whole plane. In every vertical blank the
; program works out the matrix with the PPU's own signed multiplier and writes it, the centre
; and the scroll. Mode 7 has no other background, so the title is made of 8x8 sprites.
;
;   necro -t snes -o mode7.sfc examples/snes/mode7.s

        .cartridge
        .cartridge_title "MODE 7"
        .cartridge_reset reset
        .cartridge_nmi nmi
        .smart

OBJ_TILES = $6000               ; VRAM word address of the sprite tiles (the font)

.macro rgb r, g, b
        .dw ((b) << 10) | ((g) << 5) | (r)
.endmacro

frame   = $00                   ; direct page, words
ma      = $02                   ; cos * zoom
mb      = $04                   ; sin * zoom
zoom    = $06                   ; 64 = 1:1
tmp     = $08
tx      = $0A                   ; where put_text puts the next letter
ty      = $0B
centre  = $0C

reset:  sei
        clc
        xce                     ; native mode
        rep #$38
        ldx #$1FFF
        txs
        lda #$0000
        tcd
        stz frame
        sep #$20
        lda #$80                ; forced blank
        sta INIDISP
        stz NMITIMEN
        phk
        plb
        jsr clear_ppu

        lda #$07                ; mode 7
        sta BGMODE
        stz M7SEL               ; the plane repeats outside its 1024x1024 pixels, no flips
        lda #OBJ_TILES >> 13
        sta OBSEL
        lda #%00010001          ; sprites and background 1
        sta TM

        stz CGADD
        ldx #bg_colors
        ldy #bg_colors_end - bg_colors
        jsr copy_cgram
        lda #129                ; sprite palette 0, colour 1: the letters
        sta CGADD
        lda #$FF
        sta CGDATA
        lda #$7F
        sta CGDATA

        ; Mode 7 keeps both of its tables in the first 32K words of VRAM: the 128x128
        ; tilemap in the low bytes and the tiles (64 bytes each, one byte a pixel) in the high
        ; bytes. VMAIN = $80 advances the address after VMDATAH: the tiles' pixels.
        lda #$80
        sta VMAIN
        ldx #0
        stx VMADDL
.pix:   lda tiles,x
        sta VMDATAH
        inx
        cpx #tiles_end - tiles
        bne .pix

        ; VMAIN = 0 advances it after VMDATAL: the tilemap, a byte per cell. Squares of 4x4
        ; tiles in two colours, and a diamond in the middle of every fourth square.
        stz VMAIN
        ldx #0
        stx VMADDL
.map:   rep #$20
        txa                     ; X: the row in bits 13-7, the column in bits 6-0
        and #$078F
        cmp #$0408              ; column & 15 = 8 and row & 15 = 8
        beq .diamond
        txa                     ; (column / 4 xor row / 4) & 1
        lsr
        lsr
        sta tmp
        lsr
        lsr
        lsr
        lsr
        lsr
        lsr
        lsr
        eor tmp
        and #1
        bra .put
.diamond:
        lda #2
.put:   sep #$20
        sta VMDATAL
        inx
        cpx #128*128
        bne .map

        ; the title: the font as sprite tiles 0-58, then a sprite per letter
        lda #$80
        sta VMAIN
        rep #$20
        lda #OBJ_TILES
        sta VMADDL
        sep #$20
        ldx #0
.glyph: ldy #8                  ; 8 rows: bitplane 0 = the glyph, plane 1 = 0
.row:   lda font,x
        sta VMDATAL
        stz VMDATAH
        inx
        dey
        bne .row
        ldy #8                  ; planes 2 and 3: 0
.zero:  stz VMDATAL
        stz VMDATAH
        dey
        bne .zero
        cpx #font_end - font
        bne .glyph
        stz OAMADDL
        stz OAMADDH
        lda #128 - 3*8
        sta tx
        lda #12
        sta ty
        ldx #title
        jsr put_text
        lda #128 - 10*8
        sta tx
        lda #204
        sta ty
        ldx #subtitle
        jsr put_text

        jsr update
        sep #$20
        lda #$80                ; the NMI in every vertical blank
        sta NMITIMEN
        lda #$0F
        sta INIDISP

main:   wai
        jsr update
        bra main

nmi:    bit RDNMI               ; acknowledge; the work is done in the main loop
        rti

; the matrix, the centre and the scroll for this frame
update: rep #$30
        lda frame               ; the zoom, from a table: 32 (twice as close) to 127
        lsr
        and #63
        tax
        sep #$20
        lda zooms,x
        sta zoom
        rep #$20
        lda frame               ; the angle: frame (256 a turn)
        clc
        adc #64
        jsr sin_zoom            ; cos(angle) * zoom
        sta ma
        lda frame
        jsr sin_zoom            ; sin(angle) * zoom
        sta mb
        ; M7A = cos, M7B = sin, M7C = -sin, M7D = cos: each written low byte, then high
        sep #$20
        lda ma
        sta M7A
        lda ma+1
        sta M7A
        lda mb
        sta M7B
        lda mb+1
        sta M7B
        rep #$20
        lda #0
        sec
        sbc mb
        sep #$20
        sta M7C
        xba
        sta M7C
        lda ma
        sta M7D
        lda ma+1
        sta M7D
        ; the centre of the turn drifts across the plane, and the scroll puts it in the middle
        ; of the screen: HOFS = M7X - 128, VOFS = M7Y - 112 (13-bit values)
        rep #$20
        lda frame
        and #1023
        sta centre
        sep #$20
        sta M7X
        xba
        sta M7X
        lda centre
        sta M7Y
        lda centre+1
        sta M7Y
        rep #$20
        lda centre
        sec
        sbc #128
        and #$1FFF
        sep #$20
        sta BG1HOFS
        xba
        sta BG1HOFS
        rep #$20
        lda centre
        sec
        sbc #112
        and #$1FFF
        sep #$20
        sta BG1VOFS
        xba
        sta BG1VOFS
        rep #$20
        inc frame
        rts

; A = an angle (0-255): sin(angle) * zoom / 64 in 8.8 fixed point (256 = 1.0). The PPU's
; multiplier: M7A takes a signed 16-bit value (two writes), and each write to M7B multiplies
; it by that signed byte, the 24-bit product in MPYL-MPYH a moment later.
sin_zoom:
        rep #$30
        and #$00FF
        tax
        lda sine,x              ; signed 8-bit, 127 = 1.0
        and #$00FF
        eor #$0080              ; sign-extend it to 16 bits
        sec
        sbc #$0080
        asl                     ; * 8: about 1024 = 1.0
        asl
        asl
        sep #$20
        sta M7A
        xba
        sta M7A
        lda zoom
        sta M7B
        rep #$20
        lda MPYM                ; product / 256: MPYM and MPYH
        rts

; X = a zero-terminated string: a sprite per letter, at tx, ty, from the next OAM entry
put_text:
        sep #$20
        rep #$10
.ch:    lda a:0,x
        beq .done
        sec
        sbc #32                 ; sprite tile n is character n + 32
        sta tmp
        lda tx
        sta OAMDATA             ; X
        lda ty
        sta OAMDATA             ; Y
        lda tmp
        sta OAMDATA             ; tile
        lda #$30
        sta OAMDATA             ; priority 3, palette 0
        lda tx
        clc
        adc #8
        sta tx
        inx
        bra .ch
.done:  rts

; Every PPU register to 0, the VRAM and the colours cleared, every sprite below the screen
clear_ppu:
        sep #$20
        rep #$10
        ldx #$0000
.regs:  stz OBSEL,x             ; $2101-$2133, twice for the registers that take two writes
        stz OBSEL,x
        inx
        cpx #SETINI - OBSEL + 1
        bne .regs
        lda #$80                ; the VRAM address advances after each write to VMDATAH
        sta VMAIN
        ldx #$0000
        stx VMADDL
        lda #$09                ; DMA from a fixed address, to VMDATAL and VMDATAH in turn
        sta DMAP0
        lda #<VMDATAL
        sta BBAD0
        ldx #zero
        stx A1T0L
        stz A1B0
        ldx #$0000              ; 0 bytes means 65536
        stx DAS0L
        lda #$01
        sta MDMAEN
        stz CGADD               ; the 512 bytes of colour RAM
        lda #$08
        sta DMAP0
        lda #<CGDATA
        sta BBAD0
        ldx #512
        stx DAS0L
        lda #$01
        sta MDMAEN
        stz OAMADDL             ; 128 sprites: X 0, Y 240 (below the 224 lines shown)
        stz OAMADDH
        ldx #128
.oam:   stz OAMDATA
        lda #240
        sta OAMDATA
        stz OAMDATA
        stz OAMDATA
        dex
        bne .oam
        ldx #32                 ; the high table: all small, X bit 8 clear
.hi:    stz OAMDATA
        dex
        bne .hi
        rts

; X = source, Y = byte count: to the colour RAM from the colour in CGADD
copy_cgram:
        sep #$20
        rep #$10
.b:     lda a:0,x
        sta CGDATA
        inx
        dey
        bne .b
        rts

zero:   .dw 0
title:    .db "MODE 7", 0
subtitle: .db "ROTATION AND SCALING", 0

bg_colors:
        rgb 0, 0, 0
        rgb 3, 6, 9             ; 1: the grid of the first squares
        rgb 6, 13, 16           ; 2: their face
        rgb 6, 3, 10            ; 3: the grid of the others
        rgb 12, 7, 18           ; 4: their face
        rgb 31, 24, 6           ; 5: a diamond
        rgb 20, 8, 2            ; 6: its edge
bg_colors_end:

; the three tiles, a byte per pixel (a colour number)
tiles:  .db 1, 1, 1, 1, 1, 1, 1, 1      ; 0: a square of the first colour
        .db 1, 2, 2, 2, 2, 2, 2, 2
        .db 1, 2, 2, 2, 2, 2, 2, 2
        .db 1, 2, 2, 2, 2, 2, 2, 2
        .db 1, 2, 2, 2, 2, 2, 2, 2
        .db 1, 2, 2, 2, 2, 2, 2, 2
        .db 1, 2, 2, 2, 2, 2, 2, 2
        .db 1, 2, 2, 2, 2, 2, 2, 2
        .db 3, 3, 3, 3, 3, 3, 3, 3      ; 1: the second colour
        .db 3, 4, 4, 4, 4, 4, 4, 4
        .db 3, 4, 4, 4, 4, 4, 4, 4
        .db 3, 4, 4, 4, 4, 4, 4, 4
        .db 3, 4, 4, 4, 4, 4, 4, 4
        .db 3, 4, 4, 4, 4, 4, 4, 4
        .db 3, 4, 4, 4, 4, 4, 4, 4
        .db 3, 4, 4, 4, 4, 4, 4, 4
        .db 1, 1, 1, 1, 1, 1, 1, 1      ; 2: a diamond on the first colour
        .db 1, 2, 2, 2, 6, 2, 2, 2
        .db 1, 2, 2, 6, 5, 6, 2, 2
        .db 1, 2, 6, 5, 5, 5, 6, 2
        .db 1, 6, 5, 5, 5, 5, 5, 6
        .db 1, 2, 6, 5, 5, 5, 6, 2
        .db 1, 2, 2, 6, 5, 6, 2, 2
        .db 1, 2, 2, 2, 6, 2, 2, 2
tiles_end:

; the zoom by frame / 2: 64 * 2^sin, 32-127 (64 = one texel a pixel)
zooms:  .db 64, 68, 73, 78, 83, 89, 94, 99, 104, 109, 114, 118, 121, 124, 126, 127
        .db 127, 127, 126, 124, 121, 118, 114, 109, 104, 99, 94, 89, 83, 78, 73, 68
        .db 64, 60, 56, 52, 49, 46, 44, 41, 39, 37, 36, 35, 34, 33, 32, 32
        .db 32, 32, 32, 33, 34, 35, 36, 37, 39, 41, 44, 46, 49, 52, 56, 60

; sine, 256 to a turn, 127 = 1.0
sine:   .db $00, $03, $06, $09, $0C, $10, $13, $16, $19, $1C, $1F, $22, $25, $28, $2B, $2E
        .db $31, $33, $36, $39, $3C, $3F, $41, $44, $47, $49, $4C, $4E, $51, $53, $55, $58
        .db $5A, $5C, $5E, $60, $62, $64, $66, $68, $6A, $6B, $6D, $6F, $70, $71, $73, $74
        .db $75, $76, $78, $79, $7A, $7A, $7B, $7C, $7D, $7D, $7E, $7E, $7E, $7F, $7F, $7F
        .db $7F, $7F, $7F, $7F, $7E, $7E, $7E, $7D, $7D, $7C, $7B, $7A, $7A, $79, $78, $76
        .db $75, $74, $73, $71, $70, $6F, $6D, $6B, $6A, $68, $66, $64, $62, $60, $5E, $5C
        .db $5A, $58, $55, $53, $51, $4E, $4C, $49, $47, $44, $41, $3F, $3C, $39, $36, $33
        .db $31, $2E, $2B, $28, $25, $22, $1F, $1C, $19, $16, $13, $10, $0C, $09, $06, $03
        .db $00, $FD, $FA, $F7, $F4, $F0, $ED, $EA, $E7, $E4, $E1, $DE, $DB, $D8, $D5, $D2
        .db $CF, $CD, $CA, $C7, $C4, $C1, $BF, $BC, $B9, $B7, $B4, $B2, $AF, $AD, $AB, $A8
        .db $A6, $A4, $A2, $A0, $9E, $9C, $9A, $98, $96, $95, $93, $91, $90, $8F, $8D, $8C
        .db $8B, $8A, $88, $87, $86, $86, $85, $84, $83, $83, $82, $82, $82, $81, $81, $81
        .db $81, $81, $81, $81, $82, $82, $82, $83, $83, $84, $85, $86, $86, $87, $88, $8A
        .db $8B, $8C, $8D, $8F, $90, $91, $93, $95, $96, $98, $9A, $9C, $9E, $A0, $A2, $A4
        .db $A6, $A8, $AB, $AD, $AF, $B2, $B4, $B7, $B9, $BC, $BF, $C1, $C4, $C7, $CA, $CD
        .db $CF, $D2, $D5, $D8, $DB, $DE, $E1, $E4, $E7, $EA, $ED, $F0, $F4, $F7, $FA, $FD

; a 5x7 font in 8x8 cells, ASCII 32 to 90, one byte per row (bit 7 is the left pixel)
font:
        .db $00, $00, $00, $00, $00, $00, $00, $00, $10, $10, $10, $10, $10, $00, $10, $00  ;  !
        .db $28, $28, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00  ; "#
        .db $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00  ; $%
        .db $00, $00, $00, $00, $00, $00, $00, $00, $10, $10, $20, $00, $00, $00, $00, $00  ; &'
        .db $08, $10, $20, $20, $20, $10, $08, $00, $20, $10, $08, $08, $08, $10, $20, $00  ; ()
        .db $00, $00, $00, $00, $00, $00, $00, $00, $00, $10, $10, $7C, $10, $10, $00, $00  ; *+
        .db $00, $00, $00, $00, $30, $10, $20, $00, $00, $00, $00, $7C, $00, $00, $00, $00  ; ,-
        .db $00, $00, $00, $00, $00, $30, $30, $00, $00, $04, $08, $10, $20, $40, $00, $00  ; ./
        .db $38, $44, $4C, $54, $64, $44, $38, $00, $10, $30, $10, $10, $10, $10, $38, $00  ; 01
        .db $38, $44, $04, $08, $10, $20, $7C, $00, $7C, $08, $10, $08, $04, $44, $38, $00  ; 23
        .db $08, $18, $28, $48, $7C, $08, $08, $00, $7C, $40, $78, $04, $04, $44, $38, $00  ; 45
        .db $18, $20, $40, $78, $44, $44, $38, $00, $7C, $04, $08, $10, $20, $20, $20, $00  ; 67
        .db $38, $44, $44, $38, $44, $44, $38, $00, $38, $44, $44, $3C, $04, $08, $30, $00  ; 89
        .db $00, $30, $30, $00, $30, $30, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00  ; :;
        .db $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $7C, $00, $7C, $00, $00, $00  ; <=
        .db $00, $00, $00, $00, $00, $00, $00, $00, $38, $44, $04, $08, $10, $00, $10, $00  ; >?
        .db $00, $00, $00, $00, $00, $00, $00, $00, $38, $44, $44, $7C, $44, $44, $44, $00  ; @A
        .db $78, $44, $44, $78, $44, $44, $78, $00, $38, $44, $40, $40, $40, $44, $38, $00  ; BC
        .db $78, $44, $44, $44, $44, $44, $78, $00, $7C, $40, $40, $78, $40, $40, $7C, $00  ; DE
        .db $7C, $40, $40, $78, $40, $40, $40, $00, $38, $44, $40, $5C, $44, $44, $3C, $00  ; FG
        .db $44, $44, $44, $7C, $44, $44, $44, $00, $38, $10, $10, $10, $10, $10, $38, $00  ; HI
        .db $1C, $08, $08, $08, $08, $48, $30, $00, $44, $48, $50, $60, $50, $48, $44, $00  ; JK
        .db $40, $40, $40, $40, $40, $40, $7C, $00, $44, $6C, $54, $54, $44, $44, $44, $00  ; LM
        .db $44, $44, $64, $54, $4C, $44, $44, $00, $38, $44, $44, $44, $44, $44, $38, $00  ; NO
        .db $78, $44, $44, $78, $40, $40, $40, $00, $38, $44, $44, $44, $54, $48, $34, $00  ; PQ
        .db $78, $44, $44, $78, $50, $48, $44, $00, $3C, $40, $40, $38, $04, $04, $78, $00  ; RS
        .db $7C, $10, $10, $10, $10, $10, $10, $00, $44, $44, $44, $44, $44, $44, $38, $00  ; TU
        .db $44, $44, $44, $44, $44, $28, $10, $00, $44, $44, $44, $54, $54, $54, $28, $00  ; VW
        .db $44, $44, $28, $10, $28, $44, $44, $00, $44, $44, $28, $10, $10, $10, $10, $00  ; XY
        .db $7C, $04, $08, $10, $20, $40, $7C, $00                                          ; Z
font_end:
