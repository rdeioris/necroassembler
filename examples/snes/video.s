; Video: a sky, a brick wall and a greeting, drawn with tiles in mode 1.
; Background 1 (16 colours a tile) shows a sky made of solid tiles generated at run time and
; shaded by a 15-colour palette, over a wall of one brick tile written inline; background 3
; (4 colours a tile) shows text, with the font turned into 2-bit tiles. Everything goes into the
; VRAM and the colour RAM while the screen is off (forced blank), then the screen comes on.
;
;   necro -t snes -o video.sfc examples/snes/video.s

        .cartridge
        .cartridge_title "VIDEO"
        .cartridge_reset reset
        .smart

; The PPU has 64 KiB of VRAM, addressed in 16-bit words ($0000-$7FFF). Nothing has a fixed place:
; registers say where each background's tiles and tilemap are.
BG1_TILES = $0000               ; 16-colour tiles: 16 words each
BG3_TILES = $2000               ; 4-colour tiles: 8 words each (the font)
BG1_MAP   = $5800               ; 32x32 words: tile number, palette, priority, flips
BG3_MAP   = $5C00

; a colour: 5 bits each of red, green and blue, blue in the high bits
.macro rgb r, g, b
        .dw ((b) << 10) | ((g) << 5) | (r)
.endmacro

attr    = $00                   ; the high byte of the tilemap words that print writes

reset:  sei
        clc
        xce                     ; native mode: the 65C816's 16-bit registers
        rep #$38                ; 16-bit A, X and Y; binary arithmetic
        ldx #$1FFF              ; the stack at the top of the first 8 KiB of work RAM
        txs
        lda #$0000
        tcd                     ; the direct page at $0000
        sep #$20
        lda #$80                ; forced blank: the screen is black and the VRAM can be written
        sta INIDISP
        stz NMITIMEN            ; no interrupts
        phk                     ; the data bank = the program bank ($00), where the PPU
        plb                     ; registers can be reached with 16-bit addresses
        jsr clear_ppu

        ; mode 1: backgrounds 1 and 2 with 16 colours, background 3 with 4; bit 3 puts
        ; background 3's high-priority tiles in front of everything (for the text)
        lda #$09
        sta BGMODE
        lda #BG1_MAP >> 8       ; the tilemap's word address / $400, in bits 7-2; size 32x32
        sta BG1SC
        lda #BG3_MAP >> 8
        sta BG3SC
        lda #BG1_TILES >> 12    ; the tiles' word address / $1000 (background 2's in bits 7-4)
        sta BG12NBA
        lda #BG3_TILES >> 12
        sta BG34NBA
        lda #%00000101          ; backgrounds 1 and 3 on the main screen
        sta TM

        ; the colours: CGADD picks the first, then CGDATA takes each one as two bytes
        stz CGADD
        ldx #palette
        ldy #palette_end - palette
        jsr copy_cgram

        ; the sky's tiles 1-15: tile n is filled with colour n. A 16-colour tile is 8 words of
        ; bitplanes 0 and 1 (one word per row: plane 0 in the low byte), then 8 words of planes
        ; 2 and 3: a pixel's colour is made of one bit from each plane.
        rep #$30
        lda #BG1_TILES + 16     ; tile 1
        sta VMADDL
        ldy #1
.tile:  tya                     ; planes 0 and 1: the colour's bits 0 and 1
        and #3
        asl
        tax
        lda planes,x
        ldx #8
.p01:   sta VMDATAL             ; a 16-bit store writes VMDATAL, then VMDATAH: one word
        dex
        bne .p01
        tya                     ; planes 2 and 3: bits 2 and 3
        lsr
        lsr
        asl
        tax
        lda planes,x
        ldx #8
.p23:   sta VMDATAL
        dex
        bne .p23
        iny
        cpy #16
        bne .tile
        ldx #brick              ; tile 16 follows: the brick, written out in full below
        ldy #32
        jsr copy_vram

        ; background 1's tilemap: a sky tile per row (palette 1), then the wall (palette 2)
        rep #$30
        lda #BG1_MAP
        sta VMADDL
        ldy #0
.row:   cpy #20
        bcs .wall
        lda sky_rows,y
        and #$00FF
        ora #1 << 10            ; bits 12-10: the palette (colours 16-31)
        bra .fill
.wall:  lda #16 | 2 << 10       ; tile 16, palette 2 (colours 32-47)
.fill:  ldx #32
.col:   sta VMDATAL
        dex
        bne .col
        iny
        cpy #32
        bne .row

        ; the font, then the text on background 3
        lda #BG3_TILES
        jsr load_font
        sep #$20
        lda #$20                ; priority bit: in front of background 1
        sta attr
        rep #$20
        ldx #hello
        lda #BG3_MAP + 5*32 + 5 ; row 5, column 5
        jsr print
        rep #$20
        ldx #line2
        lda #BG3_MAP + 8*32 + 3
        jsr print

        sep #$20
        lda #$0F                ; screen on, full brightness
        sta INIDISP
forever:
        bra forever

; Every PPU register to 0, then the VRAM and the colours cleared: the PPU's state at power-on is
; undefined, so a program sets everything it relies on.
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
        lda #$01                ; go: the CPU waits while channel 0 clears the VRAM
        sta MDMAEN
        stz CGADD               ; and the 512 bytes of colour RAM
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

; A = VRAM word address: the font as 4-colour tiles, character 32 first. Each row of a glyph is
; one byte; it goes to bitplane 0 with plane 1 empty, so its pixels take colour 1.
load_font:
        rep #$30
        sta VMADDL
        sep #$20
        ldx #$0000
.row:   lda font,x
        sta VMDATAL
        stz VMDATAH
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
        sbc #32                 ; tile n is character n + 32
        sta VMDATAL
        lda attr
        sta VMDATAH
        inx
        bra .ch
.done:  rts

zero:   .dw 0
planes: .dw $0000, $00FF, $FF00, $FFFF ; two bitplanes by the colour's two bits
sky_rows:                       ; the sky's tile in each of the 20 rows: darker at the top
        .db 1, 1, 2, 3, 4, 4, 5, 6, 7, 7, 8, 9, 10, 10, 11, 12, 13, 13, 14, 15

; A brick, 8x8 pixels. Colour 1 is the mortar, 2 the brick, 3 its lit top edge:
;   11111111      row 1, for example, is 3331 3333: plane 0 (bit 0 of each pixel) is
;   33313333      11111111 = $FF, plane 1 (bit 1) is 11101111 = $EF
;   22212222
;   22212222
;   11111111
;   33333331
;   22222221
;   22222221
brick:  .db $FF, $00, $FF, $EF, $10, $EF, $10, $EF ; rows 0-3: plane 0, plane 1
        .db $FF, $00, $FF, $FE, $01, $FE, $01, $FE ; rows 4-7
        .fill 16                ; planes 2 and 3: all 0

palette:
        rgb 0, 0, 4             ; 0: the backdrop, where no layer has a pixel
        rgb 31, 31, 31          ; 1: background 3's palette 0, colour 1: the text
        .fill 14*2              ; 2-15: unused
        rgb 0, 0, 0             ; 16: palette 1 (the sky); colour 0 of a palette is transparent
        rgb 2, 3, 12
        rgb 4, 4, 12
        rgb 6, 5, 11
        rgb 8, 6, 11
        rgb 10, 7, 11
        rgb 12, 8, 11
        rgb 14, 9, 10
        rgb 16, 10, 10
        rgb 19, 12, 10
        rgb 21, 13, 9
        rgb 23, 14, 9
        rgb 25, 15, 9
        rgb 27, 16, 9
        rgb 29, 17, 8
        rgb 31, 18, 8
        rgb 0, 0, 0             ; 32: palette 2 (the wall)
        rgb 20, 20, 22          ; mortar
        rgb 18, 5, 3            ; brick
        rgb 27, 10, 6           ; lit edge
palette_end:

hello:  .db "HELLO, SUPER NINTENDO!", 0
line2:  .db "MODE 1: TILES AND PALETTES", 0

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
