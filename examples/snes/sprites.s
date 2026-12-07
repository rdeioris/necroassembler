; Sprites: three ghosts floating across the screen, animated over four frames.
; Each ghost is one 16x16 sprite (OBJ): the pictures are written as text below and turned into
; 16-colour tiles at start-up, the OAM gives each sprite its position, tile, palette and flip,
; and in every vertical blank the main loop rewrites the OAM: the ghosts move, bob, turn round
; at the edges (mirrored by the flip bit) and step through the four frames of their skirt.
;
;   necro -t snes -o sprites.sfc examples/snes/sprites.s

        .cartridge
        .cartridge_title "SPRITES"
        .cartridge_reset reset
        .cartridge_nmi nmi
        .smart

BG3_TILES = $2000               ; VRAM word addresses
BG3_MAP   = $5C00
OBJ_TILES = $6000               ; the sprite tiles: OBSEL takes this / $2000

.macro rgb r, g, b
        .dw ((b) << 10) | ((g) << 5) | (r)
.endmacro

; direct page
frame   = $00                   ; word
attr    = $02
count   = $03
p0      = $04                   ; four bitplane bytes
p1      = $05
p2      = $06
p3      = $07
gx      = $10                   ; X of the 3 ghosts, words
gdx     = $16                   ; their speed, words
oam_buf = $0100                 ; the 3 sprites' 4 OAM bytes, copied to the OAM in the vblank
BUF     = $0200                 ; a 16x16 picture being converted
buf23   = $0300                 ; planes 2 and 3 of a tile

reset:  sei
        clc
        xce                     ; native mode
        rep #$38                ; 16-bit A, X, Y; binary arithmetic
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
        lda #BG3_MAP >> 8
        sta BG3SC
        lda #BG3_TILES >> 12
        sta BG34NBA
        ; OBSEL: bits 7-5 the two sprite sizes (0: 8x8 and 16x16), 2-0 where the sprite tiles
        ; are. A sprite larger than 8x8 is made of tiles from a 16-tile-wide table: a 16x16
        ; sprite with tile n also shows n+1 to its right and n+16, n+17 below
        lda #(0 << 5) | (OBJ_TILES >> 13)
        sta OBSEL
        lda #%00010100          ; sprites and background 3 on the main screen
        sta TM

        stz CGADD               ; background colours
        ldx #bg_colors
        ldy #4
        jsr copy_cgram
        lda #128                ; sprite colours are 128-255: 8 palettes of 16
        sta CGADD
        ldx #obj_colors
        ldy #obj_colors_end - obj_colors
        jsr copy_cgram

        ; the four frames, 2 tiles apart: frame f uses tiles 2f, 2f+1, 2f+16 and 2f+17
        rep #$30
        ldy #0
.frame: phy
        ldx #body               ; the picture: the body, then the skirt of frame f
        ldy #BUF
        lda #14*16 - 1          ; MVN copies A + 1 bytes from X to Y (banks in the operands)
        mvn #^body, #$00
        lda 1,s
        asl
        asl
        asl
        asl
        asl
        clc
        adc #skirts
        tax
        lda #2*16 - 1
        mvn #^skirts, #$00
        lda 1,s                 ; the VRAM address of tile 2f: 16 words a tile
        asl
        asl
        asl
        asl
        asl
        clc
        adc #OBJ_TILES
        pha
        sta VMADDL
        ldx #BUF                ; top left
        jsr tile16
        rep #$30
        ldx #BUF + 8            ; top right: the next tile
        jsr tile16
        rep #$30
        pla
        clc
        adc #16*16              ; 16 tiles further: the row below
        sta VMADDL
        ldx #BUF + 8*16
        jsr tile16
        rep #$30
        ldx #BUF + 8*16 + 8
        jsr tile16
        rep #$30
        ply
        iny
        cpy #4
        bne .frame

        ; the OAM's high table: 2 bits a sprite, X bit 8 and the size; ghosts 0-2 are large
        sep #$20
        stz OAMADDL
        lda #$01                ; word $100: byte $200, the high table
        sta OAMADDH
        lda #%00101010
        sta OAMDATA

        rep #$20
        lda #BG3_TILES
        jsr load_font
        sep #$20
        lda #$20
        sta attr
        rep #$20
        ldx #title
        lda #BG3_MAP + 2*32 + 8
        jsr print
        rep #$20
        ldx #info
        lda #BG3_MAP + 25*32 + 3
        jsr print

        rep #$30                ; where the ghosts start, and their speeds
        lda #40
        sta gx
        lda #120
        sta gx+2
        lda #200
        sta gx+4
        lda #1
        sta gdx
        lda #-1
        sta gdx+2
        lda #2
        sta gdx+4
        jsr move

        sep #$20
        lda #$80                ; the NMI at every vertical blank
        sta NMITIMEN
        lda #$0F
        sta INIDISP

main:   wai                     ; sleep until the NMI: the vertical blank has started
        sep #$20                ; the OAM can be written now: the 3 sprites' low table entries
        rep #$10
        stz OAMADDL
        stz OAMADDH
        ldx #0
.oam:   lda oam_buf,x
        sta OAMDATA
        inx
        cpx #12
        bne .oam
        jsr move                ; then the next frame's positions, during the picture
        bra main

nmi:    bit RDNMI               ; acknowledge; the work is done in the main loop after WAI
        rti

; the next position and frame of each ghost, into oam_buf
move:   rep #$30
        inc frame
        ldx #0                  ; the ghost * 2, for the word tables
        ldy #0                  ; the ghost * 4, its entry in oam_buf
.ghost: lda gx,x                ; move, and turn round at the edges
        clc
        adc gdx,x
        sta gx,x
        cmp #8
        bcc .turn
        cmp #232
        bcc .moved
.turn:  lda #0
        sec
        sbc gdx,x
        sta gdx,x
.moved: lda frame               ; the bob: a sine table, each ghost at its own phase
        clc
        adc phase,x
        and #31
        phx
        tax
        sep #$20
        lda bob,x
        plx
        clc
        adc ybase,x
        sta oam_buf+1,y         ; byte 1: Y
        lda gx,x
        sta oam_buf,y           ; byte 0: X, low 8 bits (bit 8 is in the high table)
        lda frame               ; byte 2: the tile, 2 * the frame (a new frame every 8)
        lsr
        lsr
        lsr
        clc
        adc phase,x
        and #3
        asl
        sta oam_buf+2,y
        lda attrs,x             ; byte 3: bits 5-4 priority, 3-1 palette, and bit 6 mirrors
        bit gdx+1,x             ; the sprite when the speed is negative
        bpl .right
        ora #$40
.right: sta oam_buf+3,y
        rep #$30
        iny
        iny
        iny
        iny
        inx
        inx
        cpx #6
        bne .ghost
        rts

; The 8x8 block at X of a picture (16 characters a row, '1'-'9' a colour, '.' none) to a
; 16-colour tile at the VRAM address already set. A tile is bitplanes: for each row, a byte of
; bit 0 of every pixel and a byte of bit 1 (one word), and after the 8 rows the same for bits 2
; and 3.
tile16: sep #$20
        rep #$10
        ldy #0
.row:   lda #8
        sta count
.px:    lda a:0,x
        sec
        sbc #'0'
        bcs .val
        lda #0                  ; '.' is below '0': colour 0, transparent
.val:   lsr                     ; each bit of the colour into its plane's byte
        rol p0
        lsr
        rol p1
        lsr
        rol p2
        lsr
        rol p3
        inx
        dec count
        bne .px
        lda p0
        sta VMDATAL
        lda p1
        sta VMDATAH
        lda p2
        sta buf23,y
        lda p3
        sta buf23+1,y
        rep #$20                ; the next row of the picture: 16 - 8 characters on
        txa
        clc
        adc #8
        tax
        sep #$20
        iny
        iny
        cpy #16
        bne .row
        ldy #0
.p23:   lda buf23,y
        sta VMDATAL
        lda buf23+1,y
        sta VMDATAH
        iny
        iny
        cpy #16
        bne .p23
        rts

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

; A = VRAM word address: the font as 4-colour tiles (rows in plane 0: colour 1)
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
        sbc #32
        sta VMDATAL
        lda attr
        sta VMDATAH
        inx
        bra .ch
.done:  rts

zero:   .dw 0
phase:  .dw 0, 11, 22           ; by ghost
ybase:  .dw 60, 104, 148
attrs:  .dw $30, $32, $34       ; priority 3, palettes 0, 1 and 2
bob:    .db 0, 1, 2, 2, 3, 3, 4, 4, 4, 4, 4, 3, 3, 2, 2, 1
        .db 0, -1, -2, -2, -3, -3, -4, -4, -4, -4, -4, -3, -3, -2, -2, -1

bg_colors:
        rgb 3, 2, 8             ; the backdrop: night blue
        rgb 31, 31, 31          ; text
obj_colors:                     ; 1 outline, 2 body, 4 eye, 5 pupil
        rgb 0, 0, 0
        rgb 10, 4, 14
        rgb 28, 22, 31
        rgb 0, 0, 0
        rgb 31, 31, 31
        rgb 4, 6, 20
        .fill 10*2
        rgb 0, 0, 0
        rgb 2, 12, 8
        rgb 16, 31, 22
        rgb 0, 0, 0
        rgb 31, 31, 31
        rgb 4, 6, 20
        .fill 10*2
        rgb 0, 0, 0
        rgb 16, 6, 2
        rgb 31, 24, 16
        rgb 0, 0, 0
        rgb 31, 31, 31
        rgb 4, 6, 20
obj_colors_end:

; the ghost, looking right: 14 rows shared by all frames...
body:   .db "......1111......"
        .db "....11222211...."
        .db "...1222222221..."
        .db "..122222222221.."
        .db "..124422244221.."
        .db ".12245222452221."
        .db ".12245222452221."
        .db ".12222222222221."
        .db ".12222222222221."
        .db ".12222222222221."
        .db ".12222222222221."
        .db ".12222222222221."
        .db ".12222222222221."
        .db ".12222222222221."
; ...and the last 2 rows of each frame: the hem waves
skirts: .db ".2..22..22..22..", "....2...2...2..."
        .db "...22..22..22...", "...2...2...2...."
        .db "..22..22..22..2.", "..2...2...2...2."
        .db ".22..22..22..22.", ".2...2...2...2.."

title:  .db "HARDWARE SPRITES", 0
info:   .db "16X16 PIXELS, FOUR FRAMES", 0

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
