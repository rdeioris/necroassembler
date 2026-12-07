; DMA: copies to the VRAM, the colour RAM and the sprite table, with 32 bouncing balls.
; General-purpose DMA moves bytes from the CPU's memory to a PPU port ($21xx) while the CPU
; waits, a byte every 8 master clocks. At start-up it loads the VRAM: the font (twice, once
; into the low bytes from the ROM and once into the high bytes from a single fixed byte), the
; tiles and the tilemap built in the work RAM. Then in every vertical blank it copies the whole
; sprite table (544 bytes) from the work RAM to the OAM, and 15 colours from a moving place in
; a ROM table to the colour RAM, which makes the rainbow flow.
;
;   necro -t snes -o dma.sfc examples/snes/dma.s

        .cartridge
        .cartridge_title "DMA"
        .cartridge_reset reset
        .cartridge_nmi nmi
        .smart

BG1_TILES = $0000               ; VRAM word addresses
BG3_TILES = $2000
BG1_MAP   = $5800
BG3_MAP   = $5C00
OBJ_TILES = $6000
BALLS     = 32

.macro rgb r, g, b
        .dw ((b) << 10) | ((g) << 5) | (r)
.endmacro
.macro ball_palette r, g, b
        .dw ((b) << 10) | ((g) << 5) | (r), 0, $7FFF, 0
.endmacro

frame   = $00                   ; direct page
attr    = $02
cycle   = $04                   ; where the colours start in the rainbow (word)
rowc    = $06
tmp     = $08
tmp2    = $09
bx      = $10                   ; 32 bytes each: the balls' positions and speeds
by      = $30
bdx     = $50
bdy     = $70
OAM_BUF = $0300                 ; the sprite table's copy: 512 + 32 bytes
TILE_BUF = $0600                ; tiles being built
MAP_BUF = $0800                 ; a tilemap being built: 32x32 words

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
        lda #BG3_MAP >> 8
        sta BG3SC
        lda #BG1_TILES >> 12
        sta BG12NBA
        lda #BG3_TILES >> 12
        sta BG34NBA
        lda #OBJ_TILES >> 13
        sta OBSEL
        lda #%00010101          ; sprites, backgrounds 1 and 3
        sta TM

        ; the font. VMAIN = 0: the VRAM address advances after each write to VMDATAL, so a
        ; DMA to VMDATAL alone fills the low bytes (bitplane 0) of consecutive words
        stz VMAIN
        rep #$30
        lda #BG3_TILES + 8      ; from tile 1: tile 0 stays transparent
        sta VMADDL
        lda #$1800              ; B bus register $18 (VMDATAL), DMAP 0: one register
        ldx #font
        ldy #font_end - font
        jsr dma0
        ; VMAIN = $80: it advances after VMDATAH. The same words again, their high bytes
        ; (plane 1) all $FF from one byte, with DMAP bit 3 set: a fixed source address
        sep #$20
        lda #$80
        sta VMAIN
        rep #$30
        lda #BG3_TILES + 8
        sta VMADDL
        lda #$1908              ; $19: VMDATAH; DMAP $08
        ldx #ff_byte
        ldy #font_end - font
        jsr dma0

        ; the tiles 1-15, each filled with its colour, built in the work RAM and copied
        rep #$30
        ldx #0
        ldy #1
.tile:  tya
        and #3
        asl
        phx
        tax
        lda planes,x            ; planes 0 and 1 by bits 0-1 of the colour
        plx
        jsr store8
        tya
        lsr
        lsr
        asl
        phx
        tax
        lda planes,x            ; planes 2 and 3 by bits 2-3
        plx
        jsr store8
        iny
        cpy #16
        bne .tile
        lda #BG1_TILES + 16
        sta VMADDL
        lda #$1801              ; DMAP 1: two registers, VMDATAL and VMDATAH in turn
        ldx #TILE_BUF
        ldy #15*32
        jsr dma0

        ; the tilemap: diagonal stripes of the 15 colours (palette 1), built and copied
        rep #$30
        ldx #0
        stz rowc
.row:   lda rowc
        ldy #32
.cell:  pha
        inc a                   ; tile 1-15
        ora #1 << 10            ; palette 1
        sta MAP_BUF,x
        pla
        inc a
        cmp #15
        bcc .same
        lda #0
.same:  inx
        inx
        dey
        bne .cell
        lda rowc                ; each row starts one colour on
        inc a
        cmp #15
        bcc .next
        lda #0
.next:  sta rowc
        cpx #32*32*2
        bne .row
        lda #BG1_MAP
        sta VMADDL
        lda #$1801
        ldx #MAP_BUF
        ldy #32*32*2
        jsr dma0

        rep #$30                ; the ball: sprite tile 0
        lda #OBJ_TILES
        sta VMADDL
        lda #$1801
        ldx #ball
        ldy #32
        jsr dma0

        ; colours: the text, then a ball colour in each of the 8 sprite palettes
        sep #$20
        stz CGADD
        rep #$30
        lda #$2200              ; $22: CGDATA, which takes each colour as two bytes
        ldx #bg_colors
        ldy #8
        jsr dma0
        ldy #0
.pal:   rep #$30                ; (dma0 returns with an 8-bit A)
        tya                     ; CGADD = 128 + 16 * palette, + 1
        asl
        asl
        asl
        asl
        ora #129
        sep #$20
        sta CGADD
        rep #$20
        phy
        tya
        asl
        asl
        asl                     ; 4 colours = 8 bytes per palette in the table
        clc
        adc #ball_colors
        tax
        lda #$2200
        ldy #6                  ; colours 1-3
        jsr dma0
        ply
        iny
        cpy #8
        bne .pal

        jsr init_balls
        jsr move_balls
        sep #$20                ; (move_balls returns with 8-bit X and Y)
        rep #$10
        lda #$20
        sta attr
        rep #$20
        ldx #title
        lda #BG3_MAP + 2*32 + 5
        jsr print
        rep #$20
        ldx #oam_text
        lda #BG3_MAP + 4*32 + 2
        jsr print
        rep #$20
        ldx #cg_text
        lda #BG3_MAP + 6*32 + 0
        jsr print
        rep #$20
        ldx #vram_text
        lda #BG3_MAP + 25*32 + 3
        jsr print

        sep #$20
        lda #$80                ; the NMI in every vertical blank
        sta NMITIMEN
        lda #$0F
        sta INIDISP

main:   wai                     ; the vertical blank: the copies
        rep #$30
        stz OAMADDL             ; the sprite table, all of it
        lda #$0400              ; $04: OAMDATA
        ldx #OAM_BUF
        ldy #544
        jsr dma0
        sep #$20
        lda #17                 ; colours 17-31 (palette 1), from the rainbow at `cycle`
        sta CGADD
        rep #$30
        lda cycle
        asl
        clc
        adc #rainbow
        tax
        lda #$2200
        ldy #15*2
        jsr dma0
        rep #$30
        inc frame               ; the rainbow moves on a colour every 4 frames
        lda frame
        and #3
        bne .moved
        lda cycle
        inc a
        cmp #15
        bcc .wrap
        lda #0
.wrap:  sta cycle
.moved: jsr move_balls
        bra main

nmi:    bit RDNMI               ; acknowledge; the work is done in the main loop
        rti

; DMA on channel 0 from bank 0 (the ROM, or the first 8 KiB of work RAM): X = the source,
; Y = the byte count, A = DMAP in the low byte and the B bus register ($21xx) in the high one
dma0:   rep #$30
        sta DMAP0               ; a 16-bit store: DMAP0 and BBAD0
        stx A1T0L               ; the source address, and its bank
        sty DAS0L               ; the byte count
        sep #$20
        stz A1B0
        lda #$01                ; start channel 0: the CPU stops until it is done
        sta MDMAEN
        rts

; A 16-bit: 8 copies of it into TILE_BUF at X
store8: phy
        ldy #8
.w:     sta TILE_BUF,x
        inx
        inx
        dey
        bne .w
        ply
        rts

; the balls' starting places and speeds, and the unused sprites below the screen
init_balls:
        rep #$30
        ldx #0
.hide:  lda #240 << 8           ; X 0, Y 240
        sta OAM_BUF,x
        stz OAM_BUF+2,x
        inx
        inx
        inx
        inx
        cpx #512
        bne .hide
.high:  stz OAM_BUF,x           ; the high table: all small, X bit 8 clear
        inx
        inx
        cpx #544
        bne .high
        sep #$30                ; 8-bit A, X and Y: X is the ball
        ldx #0
.ball:  txa                     ; x = 7i + 8
        sta tmp
        asl
        asl
        asl
        sec
        sbc tmp
        clc
        adc #8
        sta bx,x
        lda tmp                 ; y = (23i & 127) + 40
        asl
        asl
        asl
        sta tmp2
        asl
        clc
        adc tmp2
        sec
        sbc tmp
        and #127
        clc
        adc #40
        sta by,x
        txa                     ; the speeds, from two small tables
        and #3
        tay
        lda dxs,y
        sta bdx,x
        txa
        lsr
        lsr
        and #3
        tay
        lda dys,y
        sta bdy,x
        inx
        cpx #BALLS
        bne .ball
        rts

; move each ball, bounce it off the edges, and write its sprite into OAM_BUF
move_balls:
        sep #$30
        ldx #0                  ; the ball
        ldy #0                  ; its 4 bytes in the sprite table
.ball:  lda bx,x
        clc
        adc bdx,x
        cmp #248                ; past either edge (0-247): turn round instead
        bcc .xok
        lda #0
        sec
        sbc bdx,x
        sta bdx,x
        lda bx,x
.xok:   sta bx,x
        sta OAM_BUF,y           ; X
        lda by,x
        clc
        adc bdy,x
        cmp #216
        bcc .yok
        lda #0
        sec
        sbc bdy,x
        sta bdy,x
        lda by,x
.yok:   sta by,x
        sta OAM_BUF+1,y         ; Y
        lda #0
        sta OAM_BUF+2,y         ; tile 0
        txa
        and #7
        asl
        ora #$30                ; priority 3, palette (ball & 7)
        sta OAM_BUF+3,y
        iny
        iny
        iny
        iny
        inx
        cpx #BALLS
        bne .ball
        rts

; Every PPU register to 0, then the VRAM and the colours cleared, by DMA from a fixed 0
clear_ppu:
        sep #$20
        rep #$10
        ldx #$0000
.regs:  stz OBSEL,x             ; $2101-$2133, twice for the registers that take two writes
        stz OBSEL,x
        inx
        cpx #SETINI - OBSEL + 1
        bne .regs
        lda #$80
        sta VMAIN
        rep #$30
        stz VMADDL
        lda #$1809              ; VMDATAL and VMDATAH, a fixed source
        ldx #zero
        ldy #0                  ; 0 bytes means 65536
        jsr dma0
        sep #$20
        stz CGADD
        rep #$30
        lda #$2208              ; CGDATA, a fixed source
        ldx #zero
        ldy #512
        jsr dma0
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

zero:    .dw 0
ff_byte: .db $FF
dxs:     .db 1, -2, 2, -1
dys:     .db -1, 1, 2, -2
planes:  .dw $0000, $00FF, $FF00, $FFFF ; two bitplanes by the colour's two bits

; the ball: colour 1, with a highlight in colour 3
ball:   .db $3C, $00, $7E, $00, $FF, $30, $FF, $20, $FF, $00, $FF, $00, $7E, $00, $3C, $00
        .fill 16

bg_colors:
        rgb 0, 0, 0             ; 0: backdrop
        .fill 2
        rgb 2, 2, 6             ; 2: the text's band
        rgb 31, 31, 31          ; 3: the text
ball_colors:                    ; colours 1-3 of each sprite palette: the ball, unused, its highlight
        ball_palette 31, 6, 6
        ball_palette 31, 20, 4
        ball_palette 30, 30, 6
        ball_palette 6, 28, 6
        ball_palette 4, 26, 30
        ball_palette 8, 10, 31
        ball_palette 22, 8, 31
        ball_palette 31, 10, 24

; 15 colours of a dim rainbow, twice, so that any 15 in a row can be copied at once
rainbow:                        ; red, yellow, green, cyan, blue, magenta
        .dw $084C, $08CC, $094C, $0989, $0985, $0D82, $1D82, $2D82
        .dw $3122, $30A2, $3043, $3047, $304B, $244C, $144C
        .dw $084C, $08CC, $094C, $0989, $0985, $0D82, $1D82, $2D82
        .dw $3122, $30A2, $3043, $3047, $304B, $244C, $144C

title:     .db " GENERAL PURPOSE DMA ", 0
oam_text:  .db " OAM: 544 BYTES, 32 SPRITES ", 0
cg_text:   .db " CGRAM: 30 BYTES, COLOUR CYCLE ", 0
vram_text: .db " VRAM: FONT, TILES AND MAP ", 0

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
