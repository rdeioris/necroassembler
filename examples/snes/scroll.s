; Scroll: two backgrounds sliding smoothly in both directions, at different speeds.
; Background 2 is a wall of bevelled blocks drifting down and to the left, background 1 a layer
; of sparkles in front of it rushing the other way; background 3 holds a title that stays put.
; Each background's tilemap is only 32x32 tiles, and the PPU wraps it round, so writing new
; values to the scroll registers (BGnHOFS, BGnVOFS) in every vertical blank is all it takes.
;
;   necro -t snes -o scroll.sfc examples/snes/scroll.s

        .cartridge
        .cartridge_title "SCROLL"
        .cartridge_reset reset
        .cartridge_nmi nmi
        .smart

BG_TILES  = $0000               ; VRAM word addresses: backgrounds 1 and 2 share their tiles
BG3_TILES = $2000
BG1_MAP   = $5000
BG2_MAP   = $5400
BG3_MAP   = $5C00

.macro rgb r, g, b
        .dw ((b) << 10) | ((g) << 5) | (r)
.endmacro

frame   = $00                   ; direct page, words
attr    = $02
col     = $04
row     = $06
tmp     = $08

reset:  sei
        clc
        xce                     ; native mode
        rep #$38
        ldx #$1FFF
        txs
        lda #$0000
        tcd
        sep #$20
        lda #$80                ; forced blank
        sta INIDISP
        stz NMITIMEN
        phk
        plb
        jsr clear_ppu

        lda #$09                ; mode 1, background 3 in front
        sta BGMODE
        lda #BG1_MAP >> 8
        sta BG1SC
        lda #BG2_MAP >> 8
        sta BG2SC
        lda #BG3_MAP >> 8
        sta BG3SC
        lda #(BG_TILES >> 12) << 4 | (BG_TILES >> 12)
        sta BG12NBA
        lda #BG3_TILES >> 12
        sta BG34NBA
        lda #%00000111          ; backgrounds 1, 2 and 3
        sta TM

        stz CGADD
        ldx #palette
        ldy #palette_end - palette
        jsr copy_cgram

        rep #$30                ; tiles 1 (a block) and 2 (a sparkle); tile 0 stays empty
        lda #BG_TILES + 16
        sta VMADDL
        ldx #block
        ldy #64
        jsr copy_vram

        ; background 2: a block in every cell, palettes 1 and 2 in a checkerboard of 2x2 cells
        rep #$30
        lda #BG2_MAP
        sta VMADDL
        ldy #0                  ; the cell, 0-1023: row in bits 9-5, column in bits 4-0
.wall:  tya
        lsr
        lsr
        lsr
        lsr
        lsr
        lsr
        sta tmp                 ; the row / 2
        tya
        lsr                     ; the column / 2 in bit 0
        eor tmp
        and #1                  ; (column / 2 xor row / 2) & 1
        inc a                   ; palette 1 or 2
        xba                     ; bits 12-10 of the entry: palette << 10
        asl
        asl
        ora #1                  ; tile 1
        sta VMDATAL
        iny
        cpy #1024
        bne .wall

        ; background 1: sparkles on a diagonal lattice, empty (tile 0) elsewhere
        lda #BG1_MAP
        sta VMADDL
        ldy #0
.stars: tya
        and #31
        sta col
        tya
        lsr
        lsr
        lsr
        lsr
        lsr
        sta row
        asl                     ; row * 5 + column
        asl
        clc
        adc row
        adc col
        and #7
        bne .empty
        lda row
        and #1
        bne .empty
        lda #2 | 3 << 10        ; tile 2, palette 3
        bra .put
.empty: lda #0
.put:   sta VMDATAL
        iny
        cpy #1024
        bne .stars

        ; the text, on a dark band of its own
        lda #BG3_TILES + 8      ; the font from tile 1: tile 0 stays transparent
        jsr load_font
        sep #$20
        lda #$20
        sta attr
        rep #$20
        ldx #title
        lda #BG3_MAP + 2*32 + 7
        jsr print
        rep #$20
        ldx #info
        lda #BG3_MAP + 25*32 + 4
        jsr print

        sep #$20
        lda #$80                ; the NMI in every vertical blank
        sta NMITIMEN
        lda #$0F
        sta INIDISP

main:   wai                     ; wait for the vertical blank
        ; The scroll registers take two writes each, low byte then high byte (10 bits): the
        ; position in the background that shows at the top left of the screen.
        rep #$20
        inc frame
        lda frame               ; background 2: x = frame, y = -frame / 2: down and left
        sep #$20
        sta BG2HOFS
        xba
        sta BG2HOFS
        rep #$20
        lda frame
        lsr
        eor #$FFFF
        inc a
        sep #$20
        sta BG2VOFS
        xba
        sta BG2VOFS
        rep #$20                ; background 1: x = -3 * frame, y = 2 * frame: up and right
        lda frame
        asl
        clc
        adc frame
        eor #$FFFF
        inc a
        sep #$20
        sta BG1HOFS
        xba
        sta BG1HOFS
        rep #$20
        lda frame
        asl
        sep #$20
        sta BG1VOFS
        xba
        sta BG1VOFS
        bra main

nmi:    bit RDNMI               ; acknowledge; the work is done in the main loop
        rti

; Every PPU register to 0, then the VRAM and the colours cleared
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
        rts

; X = source, Y = byte count: to the VRAM at the address already set
copy_vram:
        rep #$30
.w:     lda a:0,x
        sta VMDATAL
        inx
        inx
        dey
        dey
        bne .w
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

; A = VRAM word address: the font as 4-colour tiles. Each row goes to plane 0 and $FF to
; plane 1: the letters take colour 3 and the rest of the cell colour 2, a dark band.
load_font:
        rep #$30
        sta VMADDL
        sep #$20
        ldx #$0000
.row:   lda font,x
        sta VMDATAL
        lda #$FF
        sta VMDATAH
        inx
        cpx #font_end - font
        bne .row
        rts

; X = a zero-terminated string, A = the tilemap word address of its first character
print:  rep #$30
        sta VMADDL
        sep #$20
.ch:    lda a:0,x
        beq .done
        sec
        sbc #31                 ; character n is tile n - 31
        sta VMDATAL
        lda attr
        sta VMDATAH
        inx
        bra .ch
.done:  rts

zero:   .dw 0

; tile 1, a bevelled block: 1 the lit edges, 2 the face, 3 the shadow
;   11111112      planes 0 and 1 of each row, then planes 2 and 3 (all 0)
;   12222223
;   ...
;   23333333
block:  .db $FE, $01, $81, $7F, $81, $7F, $81, $7F, $81, $7F, $81, $7F, $81, $7F, $7F, $FF
        .fill 16
; tile 2, a sparkle: 1 dim, 2 bright, 3 white
;   ...1....
;   ...1....
;   ..121...
;   1123211.
;   ..121...
;   ...1....
;   ...1....
sparkle:
        .db $10, $00, $10, $00, $28, $10, $D6, $38, $28, $10, $10, $00, $10, $00, $00, $00
        .fill 16

palette:
        rgb 0, 0, 0             ; 0: backdrop
        .fill 2
        rgb 2, 2, 6             ; 2: background 3's band
        rgb 31, 31, 31          ; 3: the text
        .fill 12*2
        rgb 0, 0, 0             ; palette 1: blue blocks
        rgb 14, 20, 31
        rgb 6, 10, 24
        rgb 2, 4, 12
        .fill 12*2
        rgb 0, 0, 0             ; palette 2: purple blocks
        rgb 26, 14, 31
        rgb 16, 6, 22
        rgb 8, 2, 12
        .fill 12*2
        rgb 0, 0, 0             ; palette 3: sparkles
        rgb 20, 16, 4
        rgb 31, 28, 8
        rgb 31, 31, 31
palette_end:

title:  .db " SMOOTH SCROLLING ", 0
info:   .db " BG1 AND BG2, BOTH AXES ", 0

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
