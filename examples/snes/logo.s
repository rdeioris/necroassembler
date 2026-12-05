; The necroassembler logo for the Super Nintendo: the 65C816 with the PPU, and the SPC700 with
; the DSP for the music.
;
;   necro -t snes examples/snes/logo.s -o logo.sfc
;
; The screen comes on straight away, and the picture of the MS-DOS version (the plasma, the
; skull-shaped chip of the logo eight times larger, the title) is drawn while it shows. The
; 65C816 draws the logo and the title into a 256x224 buffer in the work RAM, then goes down the
; picture a row of tiles at a time: it fills in the plasma around them, turns the row into
; 8-bit bitplanes, and the vertical blank interrupt copies it to the VRAM, where it becomes
; background 1 of mode 3, with 256 colours. Everything that moves runs in that interrupt, on a
; direct page of its own. The scroller is background 2, moved by its scroll registers, two
; pixels a frame, bobbing up and down; the next letter's tiles are built during the frame and
; copied in the vertical blank. Everything else that moves is done with the colour RAM,
; rewritten by DMA in every vertical blank: the plasma cycles through 64 colours, a light
; sweeps across the face (every diagonal band of it has its own colour), the eyes and their glow
; pulse, and the title's and the scroller's gradients roll.

; The music is the song of the other demos. Its player is SPC700 code in this same source,
; uploaded through the sound CPU's boot ROM: it plays a saw bass, a square arpeggio and a
; triangle lead (both through the DSP's echo), a sine kick that falls in pitch and noise for the
; snare and the hi-hat, timed by the SPC700's own timer.

        .cartridge
        .cartridge_title "NECROASSEMBLER DEMO"
        .cartridge_reset reset
        .cartridge_nmi nmi
        .smart

LOGO_X  = 56                    ; 18x14 cells of 8x8 pixels
LOGO_Y  = 12
LOGO_W  = 18*8
LOGO_H  = 14*8
TITLE_Y = 134
SUB_Y   = 156
FB      = $7F0000               ; the picture, 256x224, one byte a pixel
TILES   = $7E2000               ; and as 8bpp tiles
PAL     = $0200                 ; the colours, copied to the CGRAM in every frame
SQX     = $7E1000               ; (x - 128)^2 by x
CHARBUF = $0600                 ; the scroller's next letter: 4 tiles of 4bpp
ROWS_DONE = $0400               ; picture tile rows ready to copy to the VRAM
SQE     = $0800                 ; ((x - 128)^2 * 4) for even x, a word at offset x
NMI_DP  = $0100                 ; the interrupt's direct page
TOUCHED = $0900                 ; by tile column: something is in front of the plasma
PT      = $E000                 ; plane_pairs, copied to bank $7F

; VRAM (word addresses)
BG1_MAP   = $6400               ; 32x32
BG2_MAP   = $6800               ; 64x32
BG2_TILES = $7000               ; 32 letters of 4 tiles, used round-robin
TEXT_ROW  = 23                  ; the scroller's first tile row

; colours: background 1 uses all 256; background 2 uses palette 7 (colours 112-127)
C_HOLE   = 1
C_SHADOW = 2
C_PIN    = 3
C_SIDE   = 4
C_EYE    = 5
C_GLOW   = 6                    ; 8 colours, brightest first
C_BLACK  = 14
C_TEXT   = 15
C_FACE   = 16                   ; 32 diagonal bands
C_TITLE  = 48                   ; 16 rows
C_SCROLL = 112                  ; palette 7: 15 rows of the scroller
C_PLASMA = 128                  ; 64 colours
C_BAND   = 192
C_LINE   = 193

; direct page
frame   = $00
px      = $02
py      = $04
sqy     = $06
roww    = $08
tmp     = $0A
fill    = $0C
color   = $0D
gx      = $0E
gy      = $10
cell    = $12
sptr    = $14
dst     = $16
glyph   = $18
scroll_x = $1A
next_x  = $1C
msg_at  = $1E
pending = $20                   ; the letter slot to copy in the vertical blank, plus 1
row     = $22
bits    = $24
cnt     = $25
ty      = $26
tx      = $28
rcount  = $2A
eyek    = $2C
acc     = $2E
p0      = $30                   ; 8 bitplane bytes
idx     = $40                   ; a byte index (the high byte stays 0)
gbits   = $42
hi      = $43
lo      = $44
col     = $45
base    = $46
cbits   = $47
gl      = $48
dsrc    = $4A
dbank   = $4C
dsize   = $4E
rows_sent = $50                 ; picture tile rows copied to the VRAM
fbrow   = $52                   ; a long pointer to the plasma's row in the picture
sxy     = $56                   ; a long pointer to sine + y
sqy4    = $5A                   ; ((y - 112)^2 * 4)
rowc    = $5C                   ; sine(3y)
trow    = $5E                   ; the picture tile row being drawn
tiles_at = $60                  ; and its offset in TILES
j0      = $64                   ; a plasma-only tile row: its 4 colours, times 2
j1      = $66
j2      = $68
j3      = $6A
fbo     = $6C

reset:  sei
        clc
        xce                     ; native mode
        rep #$38                ; 16-bit A, X, Y; binary arithmetic
        ldx #$1FFF
        txs
        lda #$0000
        tcd
        ldx #$01FE              ; clear both direct pages
.dp:    stz $00,x
        dex
        dex
        bpl .dp
        stz ROWS_DONE
        sep #$20
        lda #$80                ; screen off
        sta INIDISP
        stz NMITIMEN
        stz HDMAEN
        phk
        plb
        jsr init_ppu
        jsr upload_spc          ; the music starts straight away
        jsr make_tables
        jsr clear_picture
        jsr upload_map
        jsr init_palette
        pea NMI_DP              ; what moves runs in the interrupt, on its own direct page
        pld
        jsr init_scroller
        jsr animate
        jsr vblank_work
        pea $0000
        pld
        sep #$20
        lda #$80                ; the interrupt in every vertical blank
        sta NMITIMEN
        lda #$0F                ; screen on, with the picture still to draw
        sta INIDISP

        lda #^FB                ; draw in bank $7F: first what is in front of the plasma
        pha
        plb
        rep #$20
        lda #(LOGO_Y+6)*256 + LOGO_X+6
        sta dst
        sep #$20
        lda #C_SHADOW
        sta fill
        jsr draw_logo
        rep #$20
        lda #LOGO_Y*256 + LOGO_X
        sta dst
        sep #$20
        stz fill
        jsr draw_logo
        rep #$20
        lda #title
        sta sptr
        lda #TITLE_Y*256 + (256 - 14*16)/2
        sta dst
        jsr draw_big
        rep #$20
        lda #subtitle
        sta sptr
        lda #SUB_Y*256 + (256 - 22*8)/2
        sta dst
        jsr draw_small

        ; then a row of tiles at a time: the plasma around it, the bitplanes, and the
        ; interrupt copies the row to the VRAM
        rep #$30
        stz trow
        stz tiles_at
.strip: lda trow
        cmp #TEXT_ROW - 1       ; the band is tiles of its own
        bcc .draw
        cmp #TEXT_ROW + 3
        bcc .skip
.draw:  phk
        plb
        jsr plasma_row
        sep #$20
        lda #^FB
        pha
        plb
        rep #$30
        lda trow
        jsr convert_row
        rep #$20
        lda tiles_at
        clc
        adc #2048
        sta tiles_at
        lda f:ROWS_DONE
        inc a
        sta f:ROWS_DONE
.skip:  inc trow
        lda trow
        cmp #28
        bne .strip

main:   bra main

; everything that changes from frame to frame
nmi:    rep #$30
        pha
        phx
        phy
        phb
        phd
        phk
        plb
        lda #NMI_DP
        tcd
        sep #$20
        lda RDNMI               ; acknowledge
        jsr vblank_work
        jsr upload_row
        jsr animate
        jsr scroll
        rep #$30
        inc frame
        pld
        plb
        ply
        plx
        pla
        rti

; the next row of picture tiles that is ready, to the VRAM
upload_row:
        rep #$20
        lda rows_sent
        cmp ROWS_DONE
        bcs .done
        xba                     ; 1024 words a row
        asl
        asl
        sta VMADDL
        asl
        clc
        adc #TILES & $FFFF
        sta dsrc
        lda #2048
        sta dsize
        sep #$20
        lda #^TILES
        sta dbank
        jsr dma_vram
        rep #$20
        inc rows_sent
.done:  rts

; the picture's buffer to 0 (nothing drawn), by DMA to the work RAM's data port
clear_picture:
        sep #$20
        stz WMADDL
        stz WMADDM
        lda #$01                ; $7F0000
        sta WMADDH
        lda #$08                ; a fixed source
        sta DMAP0
        lda #<WMDATA
        sta BBAD0
        stz A1B0
        rep #$20
        lda #zero
        sta A1T0L
        lda #256*224
        sta DAS0L
        sep #$20
        lda #$01
        sta MDMAEN
        rts

; the colours, the scroll registers and the scroller's new letter
vblank_work:
        sep #$20
        stz CGADD
        stz DMAP0
        lda #<CGDATA
        sta BBAD0
        stz A1B0
        rep #$20
        lda #PAL
        sta A1T0L
        lda #512
        sta DAS0L
        sep #$20
        lda #$01
        sta MDMAEN

        lda scroll_x            ; two writes each: low, then high
        sta BG2HOFS
        lda scroll_x+1
        and #$01
        sta BG2HOFS
        rep #$20                ; bob up and down by 4 pixels
        lda frame
        asl
        asl
        and #$00FF
        tax
        sep #$20
        lda sine,x
        cmp #$80
        ror
        cmp #$80
        ror
        cmp #$80
        ror
        dec a                   ; the first line shows row 1: start one higher
        sta BG2VOFS
        lda #$03
        sta BG2VOFS

        rep #$20
        lda pending
        beq .done
        dec a
        xba                     ; slot * 64 words
        lsr
        lsr
        clc
        adc #BG2_TILES
        sta VMADDL
        lda #CHARBUF
        sta dsrc
        lda #128
        sta dsize
        stz pending
        sep #$20
        stz dbank
        jsr dma_vram
.done:  sep #$20
        rts

; DMA from dbank:dsrc, dsize bytes, to the VRAM at the address already set
dma_vram:
        sep #$20
        lda #$01                ; two registers: VMDATAL, VMDATAH
        sta DMAP0
        lda #<VMDATAL
        sta BBAD0
        lda dbank
        sta A1B0
        rep #$20
        lda dsrc
        sta A1T0L
        lda dsize
        sta DAS0L
        sep #$20
        lda #$01
        sta MDMAEN
        rts

init_ppu:
        sep #$20
        rep #$10
        ldx #$0000              ; most PPU registers to 0 (the scroll registers take two writes)
.clr:   stz OBSEL,x
        stz OBSEL,x
        inx
        cpx #SETINI - OBSEL + 1
        bne .clr
        lda #$03                ; mode 3: background 1 with 256 colours, background 2 with 16
        sta BGMODE
        lda #(BG1_MAP >> 8)
        sta BG1SC
        lda #(BG2_MAP >> 8) | 1 ; 64x32 tiles
        sta BG2SC
        lda #(BG2_TILES >> 12) << 4
        sta BG12NBA
        lda #$03
        sta TM
        lda #$FF                ; the first line shows row 1: start one higher
        sta BG1VOFS
        lda #$03
        sta BG1VOFS
        lda #$80                ; VRAM address + 1 after the high byte
        sta VMAIN
        rep #$20                ; clear the VRAM
        stz VMADDL
        lda #zero
        sta dsrc
        stz dsize               ; 0: 64 KiB
        sep #$20
        stz dbank
        jsr dma_vram
        lda #$09                ; the same with a fixed source
        sta DMAP0
        lda #$01
        sta MDMAEN
        rts

; the sound CPU's program, through its boot ROM
upload_spc:
        rep #$20
.ready: lda APUIO0
        cmp #$BBAA
        bne .ready
        lda #spc_start
        sta APUIO2
        sep #$20
        lda #1
        sta APUIO1
        lda #$CC
        sta APUIO0
.kick:  cmp APUIO0
        bne .kick
        ldx #$0000
.byte:  lda spc_code,x
        sta APUIO1
        txa
        sta APUIO0
.ack:   cmp APUIO0
        bne .ack
        inx
        cpx #spc_size
        bne .byte
        rep #$20
        lda #spc_main
        sta APUIO2
        sep #$20
        stz APUIO1              ; 0: start it
        txa
        inc a
        sta APUIO0
.run:   cmp APUIO0
        bne .run
        rts

; SQX[x] = (x - 128)^2, from n^2 + 2n + 1 = (n + 1)^2
make_tables:
        rep #$30
        stz tmp                 ; n^2
        ldx #$0000              ; 2n
.sq:    lda tmp
        sta f:SQX+256,x         ; x = 128 + n
        stx acc
        lda #256
        sec
        sbc acc
        tax
        lda tmp
        sta f:SQX,x             ; x = 128 - n
        ldx acc
        lda tmp
        clc
        adc acc
        inc a
        sta tmp
        inx
        inx
        cpx #258
        bne .sq
        ldx #$0000              ; SQE[x] = SQX[x] * 4, for even x
.e:     txa
        asl
        tax
        lda f:SQX,x
        asl
        asl
        sta tmp
        txa
        lsr
        tax
        lda tmp
        sta f:SQE,x
        inx
        inx
        cpx #256
        bne .e
        phb                     ; plane_pairs to bank $7F, where the picture is
        lda #768*2 - 1
        ldx #plane_pairs
        ldy #PT
        mvn #^plane_pairs, #$7F
        plb
        rts

; the sum of four sines (along x, along y, along the diagonal and around the centre), in
; pairs of pixels, on the 8 lines of picture tile row trow, where nothing is drawn yet. With
; the squares times 4, the high byte of their sum is the distance squared / 64.
plasma_row:
        rep #$30
        lda trow
        asl
        asl
        asl
        sta py
        lda #8
        sta rcount
        ldx #30                 ; nothing in front yet
.clr:   stz TOUCHED,x
        dex
        dex
        bpl .clr
.row:   lda py
        xba
        sta fbrow
        lda py
        clc
        adc #sine
        sta sxy
        sep #$20
        lda #^FB
        sta fbrow+2
        stz sxy+2
        rep #$20
        lda py                  ; sine(3y)
        asl
        clc
        adc py
        and #$00FF
        tax
        sep #$20
        lda sine,x
        sta rowc
        rep #$20
        lda py                  ; (y - 112)^2 * 4
        clc
        adc #16
        asl
        tax
        lda f:SQX,x
        asl
        asl
        sta sqy4
        ldy #$0000
.pix:   lda SQE,y
        clc
        adc sqy4
        xba
        and #$00FF
        tax
        sep #$20
        lda sine,x              ; sine of the distance
        clc
        adc rowc
        clc
        adc sine2x,y            ; sine(2x)
        clc
        adc [sxy],y             ; sine(x + y)
        and #$7E                ; (sum / 2 & 63) * 2
        tax
        rep #$20
        lda [fbrow],y           ; something in front?
        bne .front
        lda pairs,x
        sta [fbrow],y
.next:  iny
        iny
        cpy #256
        bne .pix
        inc py
        dec rcount
        bne .row
        rts
.front: phx                     ; the tile column has something in front
        tya
        lsr
        lsr
        lsr
        tax
        sep #$20
        lda #1
        sta TOUCHED,x
        plx
        lda [fbrow],y           ; fill only the pixel of the pair that is empty
        lda [fbrow],y
        bne .right
        lda pairs,x
        sta [fbrow],y
.right: iny
        lda [fbrow],y
        bne .kept
        lda pairs,x
        sta [fbrow],y
.kept:  dey
        rep #$20
        bra .next

; the logo at dst, a cell at a time; fill = 0, or one colour for all of it (the shadow)
draw_logo:
        rep #$30
        stz gy                  ; the cell's top left, in the logo
        ldx #$0000              ; the cell in logo
.row:   stz gx
.cell:  sep #$20
        lda f:logo,x
        cmp #'.'
        beq .next
        phx
        sta cell
        rep #$20
        lda gy
        xba
        clc
        adc gx
        clc
        adc dst
        tay
        sep #$20
        lda fill
        bne .solid
        lda cell
        cmp #'d'
        beq .face
        cmp #'e'
        beq .glow
        jsr logo_color          ; one colour for all of the cell
.solid: jsr fill_cell
        bra .done
.face:  jsr face_cell
        bra .done
.glow:  jsr glow_cell
.done:  rep #$30
        plx
.next:  rep #$30
        inx
        lda gx
        clc
        adc #8
        sta gx
        cmp #LOGO_W
        bne .cell
        lda gy
        clc
        adc #8
        sta gy
        cmp #LOGO_H
        bne .row
        rts

; 8x8 pixels at Y in colour A
fill_cell:
        sep #$20
        sta tmp
        sta tmp+1
        rep #$20
        lda #8
        sta rcount
.r:     lda tmp
        sta a:0,y
        sta a:2,y
        sta a:4,y
        sta a:6,y
        tya
        clc
        adc #256
        tay
        dec rcount
        bne .r
        rts

; a cell of the face at Y: (x + y) / 8 is its band, so the cell has two, split on a diagonal
face_cell:
        sep #$20
        lda gx
        clc
        adc gy
        lsr
        lsr
        lsr
        clc
        adc #C_FACE
        sta color
        inc a
        sta col
        stz row
.r:     lda #8                  ; 8 - row pixels in the first band
        sec
        sbc row
        sta cnt
        phy
        lda #8
        sta rcount
.p:     lda color
        dec cnt
        bpl .b
        lda col
.b:     sta a:0,y
        iny
        dec rcount
        bne .p
        ply
        rep #$20
        tya
        clc
        adc #256
        tay
        sep #$20
        inc row
        lda row
        cmp #8
        bne .r
        rts

; a cell of an eye socket at Y, a pixel at a time
glow_cell:
        rep #$20
        lda gx
        sta tx
        lda gy
        sta ty
        lda #8
        sta rcount
.r:     phy
        lda tx
        sta gx
        lda #8
        sta acc
.p:     jsr logo_color
        sta a:0,y
        iny
        rep #$20
        inc gx
        dec acc
        bne .p
        ply
        tya
        clc
        adc #256
        tay
        inc gy
        dec rcount
        bne .r
        lda tx
        sta gx
        lda ty
        sta gy
        rts

; cell, gx, gy -> A = colour
logo_color:
        sep #$20
        lda cell
        cmp #'d'                ; the face: its diagonal band
        bne .side
        lda gx
        clc
        adc gy
        lsr
        lsr
        lsr
        clc
        adc #C_FACE
        rts
.side:  cmp #'c'
        bne .pin
        lda #C_SIDE
        rts
.pin:   cmp #'b'
        bne .eye
        lda #C_PIN
        rts
.eye:   cmp #'a'
        bne .hole
        lda #C_EYE
        rts
.hole:  cmp #'k'
        bne .glow
        lda #C_HOLE
        rts
.glow:  ; an eye socket, 32x32 pixels with the eye in the middle: the glow colour depends on
        ; the distance from the eye
        lda gx
        sec
        sbc #32
        ldx gx
        cpx #72
        bcc .left
        sec
        sbc #48
.left:  asl                     ; |2x - 31|
        sec
        sbc #31
        bpl .xp
        eor #$FF
        inc a
.xp:    sta tmp
        lda gy                  ; |2y - 31|
        sec
        sbc #40
        asl
        sec
        sbc #31
        bpl .yp
        eor #$FF
        inc a
.yp:    cmp tmp
        bcs .far
        lda tmp
.far:   sec                     ; the eye covers 0..15
        sbc #15
        bcc .max
        lsr
        dec a
        cmp #8
        bcc .ok
.max:   lda #7
.ok:    clc
        adc #C_GLOW
        rts

; A = character -> glyph = the offset of its 8 rows in the font
get_glyph:
        sep #$20
        cmp #'a'                ; lower case as upper case
        bcc .upper
        sec
        sbc #32
.upper: sec
        sbc #32
        cmp #59                 ; the font has 32..90
        bcc .ok
        lda #0
.ok:    rep #$20
        and #$00FF
        asl
        asl
        asl
        sta glyph
        sep #$20
        rts

; the string at sptr (bank 0) at dst: twice the size, with a shadow
draw_big:
.ch:    sep #$20
        rep #$10
        ldx sptr
        lda f:0,x
        beq .done
        jsr get_glyph
        rep #$20
        lda dst
        clc
        adc #2*256+2
        tay
        sep #$20
        lda #C_BLACK
        sta color
        jsr big_glyph
        ldy dst
        stz color
        jsr big_glyph
        rep #$20
        lda dst
        clc
        adc #16
        sta dst
        inc sptr
        bra .ch
.done:  rts

; the glyph at Y, 16x16 in color; colour 0 is the title gradient
big_glyph:
        rep #$20
        stz row
.r:     rep #$20
        lda glyph
        clc
        adc row
        tax
        sep #$20
        lda f:font,x
        sta bits
        lda color
        bne .c
        lda row
        asl
        clc
        adc #C_TITLE
.c:     sta tmp
        phy
        lda #8
        sta cnt
.b:     asl bits
        bcc .n
        lda tmp
        sta a:0,y
        sta a:1,y
        lda color
        bne .same
        lda tmp
        inc a
        bra .lo
.same:  lda tmp
.lo:    sta a:256,y
        sta a:257,y
.n:     iny
        iny
        dec cnt
        bne .b
        ply
        rep #$20
        tya
        clc
        adc #512
        tay
        sep #$20
        inc row
        lda row
        cmp #8
        bne .r
        rts

; the string at sptr (bank 0) at dst: 8x8, with a shadow
draw_small:
.ch:    sep #$20
        rep #$10
        ldx sptr
        lda f:0,x
        beq .done
        jsr get_glyph
        rep #$20
        lda dst
        clc
        adc #257
        tay
        sep #$20
        lda #C_BLACK
        sta color
        jsr small_glyph
        ldy dst
        lda #C_TEXT
        sta color
        jsr small_glyph
        rep #$20
        lda dst
        clc
        adc #8
        sta dst
        inc sptr
        bra .ch
.done:  rts

; the glyph at Y in color
small_glyph:
        rep #$20
        stz row
.r:     rep #$20
        lda glyph
        clc
        adc row
        tax
        sep #$20
        lda f:font,x
        sta bits
        phy
        lda #8
        sta cnt
.b:     asl bits
        bcc .n
        lda color
        sta a:0,y
.n:     iny
        dec cnt
        bne .b
        ply
        rep #$20
        tya
        clc
        adc #256
        tay
        sep #$20
        inc row
        lda row
        cmp #8
        bne .r
        rts

; picture tile row A as 8bpp tiles, at tiles_at in TILES: 8 pixels give a byte of each
; bitplane. No colour has bit 6, so bitplane 6 stays 0.
convert_row:
        rep #$30
        xba                     ; 2048 bytes a row
        asl
        asl
        asl
        tay
        ldx tiles_at
        stz tx
        stz p0+6
        stz j0
        stz j1
        stz j2
        stz j3
.tile:  phy
        lda #8
        sta rcount
        phx
        ldx tx
        sep #$20
        lda f:TOUCHED,x
        plx
        cmp #1
        beq .row8
        brl .fast
.row8:  sep #$20
        .repeat 8, i
        lda a:i,y
        lsr
        rol p0
        lsr
        rol p0+1
        lsr
        rol p0+2
        lsr
        rol p0+3
        lsr
        rol p0+4
        lsr
        rol p0+5
        lsr
        lsr
        rol p0+7
        .endrepeat
        lda p0                  ; planes 0-1, 2-3, 4-5, 6-7 in blocks of 16 bytes
        sta f:TILES,x
        lda p0+1
        sta f:TILES+1,x
        lda p0+2
        sta f:TILES+16,x
        lda p0+3
        sta f:TILES+17,x
        lda p0+4
        sta f:TILES+32,x
        lda p0+5
        sta f:TILES+33,x
        lda p0+6
        sta f:TILES+48,x
        lda p0+7
        sta f:TILES+49,x
        rep #$20
        inx
        inx
        tya
        clc
        adc #256
        tay
        dec rcount
        beq .row8_done
        brl .row8
.row8_done:
        ply
        txa
        clc
        adc #64 - 16
        tax
        tya
        clc
        adc #8
        tay
        inc tx
        lda tx
        cmp #32
        beq .tile_done
        brl .tile
.tile_done:
        rts

; only the plasma, in pairs of pixels: 4 colours a row, each giving 2 bits of every bitplane.
; Bit 7 is always 1 and bit 6 always 0.
.fast:  sep #$20
        lda a:0,y
        asl
        sta j0
        lda a:2,y
        asl
        sta j1
        lda a:4,y
        asl
        sta j2
        lda a:6,y
        asl
        sta j3
        sty fbo
        rep #$20
        .repeat 3, k
        ldy j0
        lda PT + k*512,y
        ldy j1
        ora PT + k*512 + 128,y
        ldy j2
        ora PT + k*512 + 256,y
        ldy j3
        ora PT + k*512 + 384,y
        sta f:TILES + k*16,x
        .endrepeat
        lda #$FF00
        sta f:TILES+48,x
        inx
        inx
        lda fbo
        clc
        adc #256
        tay
        dec rcount
        beq .fast_done
        brl .fast
.fast_done:
        brl .row8_done

; the band's 3 tiles, after the picture's 768, and background 1's map
upload_map:
        rep #$30
        lda #768*32
        sta VMADDL
        lda #band_tiles
        sta dsrc
        lda #3*64
        sta dsize
        sep #$20
        stz dbank
        jsr dma_vram
        rep #$20
        lda #BG1_MAP
        sta VMADDL
        ldy #$0000              ; the next picture tile
        stz ty
.row:   stz tx
.col:   lda ty
        cmp #TEXT_ROW - 1
        bne .mid
        lda #768                ; the band's top line
        bra .put
.mid:   cmp #TEXT_ROW
        beq .band
        cmp #TEXT_ROW + 1
        bne .bottom
.band:  lda #769
        bra .put
.bottom:
        cmp #TEXT_ROW + 2
        bne .pic
        lda #770
        bra .put
.pic:   tya
        iny
.put:   sta VMDATAL
        inc tx
        lda tx
        cmp #32
        bne .col
        inc ty
        lda ty
        cmp #28
        bne .row
        rts

; background 2's map: letter slot s is tiles 4s..4s+3 in columns 2s and 2s+1 of the
; scroller's 2 tile rows, in front of background 1 (priority) with palette 7; then the first
; letters
init_scroller:
        sep #$20                ; all of the map to tile 128, which stays blank (the picture
        lda #$09                ; is transparent until it is drawn)
        sta DMAP0
        lda #<VMDATAL
        sta BBAD0
        stz A1B0
        rep #$20
        lda #tile128
        sta A1T0L
        lda #64*32*2
        sta DAS0L
        lda #BG2_MAP
        sta VMADDL
        sep #$20
        lda #$01
        sta MDMAEN
        rep #$30
        ldx #$0000              ; slot
.slot:  txa                     ; the map address: columns 32-63 are the second 32x32 screen
        asl
        cmp #32
        bcc .left
        clc
        adc #$400 - 32
.left:  clc
        adc #BG2_MAP + TEXT_ROW*32
        sta tmp
        sta VMADDL
        txa
        asl
        asl
        ora #$3C00
        sta VMDATAL
        inc a
        sta VMDATAL
        inc a
        pha
        lda tmp
        clc
        adc #32
        sta VMADDL
        pla
        sta VMDATAL
        inc a
        sta VMDATAL
        inx
        cpx #32
        bne .slot
        lda #message
        sta msg_at
.first: jsr scroll                  ; the letters that show at first, copied straight away
        jsr vblank_work
        rep #$20
        lda next_x
        cmp #256 + 32
        bcc .first
        stz scroll_x
        rts

; moves the scroller 2 pixels left and builds the next letter when it is about to show
scroll:
        rep #$30
        lda scroll_x
        clc
        adc #2
        sta scroll_x
        clc
        adc #256 + 16
        cmp next_x
        bcc .done
        beq .done
        lda next_x              ; the slot
        lsr
        lsr
        lsr
        lsr
        and #31
        inc a
        sta pending
        lda next_x
        clc
        adc #16
        sta next_x
        sep #$20
        lda (msg_at)
        bne .ok
        rep #$20
        lda #message
        sta msg_at
        sep #$20
        lda (msg_at)
.ok:    rep #$20
        inc msg_at
        jsr get_glyph
        jsr build_letter
.done:  rep #$20
        rts

; the glyph as 4 tiles of 16x16 in CHARBUF: each pixel doubled, each row in its own colour
build_letter:
        sep #$20
        rep #$10
        ldx #$0000
.clr:   stz CHARBUF,x
        inx
        cpx #128
        bne .clr
        stz row
.r:     rep #$20
        lda row
        and #$00FF
        lsr
        clc
        adc glyph
        tax
        sep #$20
        lda f:font,x
        sta gbits
        lsr
        lsr
        lsr
        lsr
        sta idx
        ldx idx
        lda expand,x            ; the left half, doubled
        sta hi
        lda gbits
        and #$0F
        sta idx
        ldx idx
        lda expand,x            ; and the right half
        sta lo
        lda row
        sta idx
        ldx idx
        lda rowcol,x
        sta cbits
        lda row                 ; the row in the top or the bottom tiles
        cmp #8
        lda #0
        bcc .top
        lda #64
.top:   sta base
        lda row
        and #7
        asl
        clc
        adc base
        sta base
        ldy #$0000              ; the colour's 4 bits: 4 bitplanes
.k:     lsr cbits
        bcc .kn
        lda base
        clc
        adc koff,y
        sta idx
        ldx idx
        lda hi
        sta CHARBUF,x
        lda lo
        sta CHARBUF+32,x
.kn:    iny
        cpy #4
        bne .k
        inc row
        lda row
        cmp #16
        bne .r
        rts

; the colours that do not move
init_palette:
        rep #$30
        ldx #$0000
.fixed: lda fixed_colors,x
        sta PAL,x
        inx
        inx
        cpx #32
        bne .fixed
        lda band_colors
        sta PAL + C_BAND*2
        lda band_colors+2
        sta PAL + C_LINE*2
        rts

animate:
        rep #$30
        ; the plasma: colour i is gradient entry i + frame/2
        lda frame
        lsr
        sta tmp
        ldy #$0000
.plasma:
        tya
        lsr
        clc
        adc tmp
        and #63
        asl
        tax
        lda plasma_colors,x
        sta PAL + C_PLASMA*2,y
        iny
        iny
        cpy #128
        bne .plasma

        ; the title: 16 rows of a 32-colour gradient, rolling
        lda frame
        lsr
        lsr
        sta tmp
        ldy #$0000
.title: tya
        lsr
        clc
        adc tmp
        and #31
        asl
        tax
        lda title_colors,x
        sta PAL + C_TITLE*2,y
        iny
        iny
        cpy #32
        bne .title

        ; the scroller: the same gradient, two steps a row, the other way round
        lda frame
        lsr
        eor #$FFFF
        sta tmp
        ldy #$0000
.scroll:
        tya
        clc
        adc tmp
        and #31
        asl
        tax
        lda title_colors,x
        sta PAL + (C_SCROLL+1)*2,y
        iny
        iny
        cpy #30
        bne .scroll

        ; the face: band S is lit, its neighbours less
        lda frame
        lsr
        and #127
        sec
        sbc #24
        sta tmp
        ldx #$0000
        stz cnt
.face:  lda cnt
        and #$00FF
        sec
        sbc tmp
        bpl .pos
        eor #$FFFF
        inc a
.pos:   cmp #3
        bcc .lit
        lda #3
.lit:   asl
        tay
        lda face_colors,y
        sta PAL + C_FACE*2,x
        inx
        inx
        sep #$20
        inc cnt
        lda cnt
        rep #$20
        and #$00FF
        cmp #32
        bne .face

        ; the eyes: brightness K (VGA levels) pulses between 29 and 59, the glow fades out
        ; from it
        lda frame
        asl
        clc
        adc frame
        and #$00FF
        tax
        sep #$20
        lda sine,x
        cmp #$80
        ror
        clc
        adc #44
        rep #$20
        and #$00FF
        sta eyek
        lsr                     ; #7DFF4F: (K/2, K, K/4), halved for 5 bits
        lsr
        sta acc
        lda eyek
        lsr
        asl
        asl
        asl
        asl
        asl
        ora acc
        sta acc
        lda eyek
        lsr
        lsr
        lsr
        xba
        asl
        asl
        ora acc
        sta PAL + C_EYE*2
        lda eyek                ; G = K * c / 8 for c = 7..0: (G/4, G, G/4), halved
        asl
        asl
        asl
        sec
        sbc eyek
        sta acc
        ldx #$0000
.glow:  lda acc
        lsr
        lsr
        lsr
        sta gl
        lsr
        lsr
        lsr
        sta tmp
        xba
        asl
        asl
        ora tmp
        sta tmp
        lda gl
        lsr
        asl
        asl
        asl
        asl
        asl
        ora tmp
        sta PAL + C_GLOW*2,x
        lda acc
        sec
        sbc eyek
        sta acc
        inx
        inx
        cpx #16
        bne .glow
        rts

; ------------------------------------------------------------------------------- data

zero:     .db 0
plane_pairs:                    ; by bitplane pair, pair of pixels and plasma colour
        .repeat 768, n
        .dw (((n & 63) >> (2*(n/256))) & 1) * (3 << (6 - 2*((n/64) & 3))) + (((n & 63) >> (2*(n/256) + 1)) & 1) * (3 << (14 - 2*((n/64) & 3)))
        .endrepeat
tile128:  .db $80                ; $8080: tile 128, flipped
pairs:                          ; the plasma's 64 colours, twice
        .repeat 64, i
        .dw (C_PLASMA + i) * $0101
        .endrepeat
expand:   .db $00, $03, $0C, $0F, $30, $33, $3C, $3F, $C0, $C3, $CC, $CF, $F0, $F3, $FC, $FF
rowcol:   .db 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 15
koff:     .db 0, 1, 16, 17      ; bitplanes 0-3 of a 4bpp tile row

; the band: colour C_BAND ($C0, bitplanes 6 and 7), and C_LINE ($C1, also bitplane 0) on its
; top and bottom lines
band_tiles:
        .db $FF, 0              ; the top
        .fill 14
        .fill 32
        .fill 16, $FF
        .fill 48                ; the middle
        .fill 16, $FF
        .fill 14                ; the bottom
        .db $FF, 0
        .fill 32
        .fill 16, $FF

title:    .db "NECROASSEMBLER", 0
subtitle: .db "SNES / 65C816 / SPC700", 0
message:  .db "          NECROASSEMBLER ... a single assembler for the 6502, 65816, SPC700, Z80, "
          .db "Game Boy, 68000, ARM, MIPS, PowerPC, 8086 and SH-2 ... this cartridge was built with "
          .db "'necro -t snes' ... the picture is a 256-colour background of mode 3: the plasma, the "
          .db "light on the skull and the glowing eyes are palette tricks, and this scroller is a "
          .db "second background moved by the PPU ... the music is SPC700 code from the same source, "
          .db "with the DSP's echo on the arpeggio and the lead ...          ", 0

; the logo, from web/logo.svg: d face, c its shaded side, b pins, e eye sockets, a eyes,
; k holes
logo:   .db "......dddddd......"
        .db "....dddddddddd...."
        .db "...dddddddddddd..."
        .db "bbdddddddddddddcbb"
        .db "..dddddddddddddc.."
        .db "bbddeeeeddeeeedcbb"
        .db "..ddeaaeddeaaedc.."
        .db "bbddeaaeddeaaedcbb"
        .db "..ddeeeeddeeeedc.."
        .db "bbddddddkkdddddcbb"
        .db "...dddddkkddddc..."
        .db "....dddddddddc...."
        .db "....dkdkddkdkd...."
        .db "....dddddddddd...."

; ------------------------------------------------------------------------------- SPC700

; the player's variables, on the sound CPU's direct page
tick_n  = $10
step    = $11
kof     = $12
kon     = $13
waiting = $14                   ; voices to key on at the next tick
drums   = $15
timers  = $16                   ; 6 bytes

; the song (from examples/psx/cube.s), a 16th note per byte, 0: nothing new
E1 = 28
F1 = 29
G1 = 31
A1 = 33
C2 = 36
F2 = 41
G2 = 43
A2 = 45
C3 = 48
C4 = 60
E4 = 64
F4 = 65
G4 = 67
A4 = 69
B4 = 71
C5 = 72
D5 = 74
E5 = 76
F5 = 77
G5 = 79
A5 = 81
B5 = 83
C6 = 84
K = 1                           ; kick
X = 2                           ; snare
O = 4                           ; hi-hat

; assembled for $0200 of the sound RAM, where the boot ROM copies it
spc_code:
        .spc700
        .logical $0200
spc_start:
; the sample directory (DIR = 2): start and loop of each waveform
        .dw saw, saw, square, square, triangle, triangle, sinewave, sinewave
; one looping BRR block of 16 samples each (range 12, no filter)
saw:      .db $C3, $89, $AB, $CD, $EF, $01, $23, $45, $67
square:   .db $C3, $55, $55, $55, $55, $BB, $BB, $BB, $BB
triangle: .db $C3, $02, $46, $64, $20, $0E, $CA, $AC, $E0
sinewave: .db $C3, $03, $56, $76, $53, $0D, $BA, $9A, $BD

; DSP registers: (register, value)
dsp_init:
        .db $6C, $1C            ; FLG: echo on, the noise clock
        .db $0C, $40, $1C, $40  ; main volume
        .db $2C, 0, $3C, 0      ; echo volume: 0 until the echo buffer is clean
        .db $0D, $48            ; echo feedback
        .db $2D, 0              ; no pitch modulation
        .db $3D, %00110000      ; noise on voices 4 and 5
        .db $4D, %00000110      ; echo on voices 1 and 2
        .db $5D, $02            ; the sample directory at $0200
        .db $6D, $D0            ; the echo buffer at $D000
        .db $7D, 3              ; 48 ms
        .db $0F, $7F, $1F, 0, $2F, 0, $3F, 0, $4F, 0, $5F, 0, $6F, 0, $7F, 0 ; echo filter
        .db $5C, 0              ; no key off
        ; per voice: volume left and right, waveform, ADSR, no GAIN
        .db $00, $50, $01, $50, $04, 0, $05, $8F, $06, $E8, $07, 0 ; bass: saw
        .db $10, $28, $11, $14, $14, 1, $15, $8F, $16, $EC, $17, 0 ; arpeggio: square
        .db $20, $30, $21, $48, $24, 2, $25, $8F, $26, $E6, $27, 0 ; lead: triangle
        .db $30, $70, $31, $70, $34, 3, $35, $8F, $36, $F2, $37, 0 ; kick: sine
        .db $40, $38, $41, $38, $44, 3, $45, $8F, $46, $F4, $47, 0 ; snare: noise
        .db $50, $18, $51, $18, $54, 3, $55, $8F, $56, $F8, $57, 0 ; hi-hat: noise
dsp_init_end:

voice_bits:     .db 1, 2, 4, 8, 16, 32
lengths:    .db 10, 5, 13, 5, 3, 2          ; in ticks
kick_sweep: .db 0, 45, 38, 33, 29, 26, 24   ; by tick of the step

spc_main:
        mov x, #0
.dsp:   mov a, !dsp_init+x
        mov $F2, a
        inc x
        mov a, !dsp_init+x
        mov $F3, a
        inc x
        cmp x, #dsp_init_end - dsp_init
        bne .dsp
        mov $FA, #133           ; timer 0: 8000 Hz / 133 = 60 ticks a second
        mov $F1, #$01
        mov y, #16              ; wait for the echo buffer to be written over, then echo
.wait:  mov a, $FD
        beq .wait
        dec y
        bne .wait
        mov $F2, #$2C
        mov $F3, #$28
        mov $F2, #$3C
        mov $F3, #$28
.loop:  mov a, $FD              ; the timer's counter
        beq .loop
        call tick
        bra .loop

; One tick of the song. A step (a 16th note) lasts 7 ticks: on its first tick the voices with a
; new note are keyed off and given their pitch, on the second they are keyed on, and each one
; is keyed off again when its length runs out.
tick:   mov kof, #0
        mov kon, #0
        mov a, tick_n
        bne .second
        mov y, step
        mov a, !song_bass+y
        mov x, #0
        call note
        mov y, step
        mov a, !song_arp+y
        mov x, #1
        call note
        mov y, step
        mov a, !song_lead+y
        mov x, #2
        call note
        mov y, step
        mov a, !song_drums+y
        mov drums, a
        and a, #K
        beq .snare
        mov a, #C3
        mov x, #3
        call note
.snare: mov a, drums
        and a, #X
        beq .hat
        mov a, #C4
        mov x, #4
        call note
.hat:   mov a, drums
        and a, #O
        beq .timers
        mov a, #C4
        mov x, #5
        call note
        bra .timers
.second:
        cmp a, #1
        bne .timers
        mov a, waiting
        mov kon, a
        mov waiting, #0
        mov x, #0
.len:   mov a, kon
        and a, !voice_bits+x
        beq .lnext
        mov a, !lengths+x
        mov timers+x, a
.lnext: inc x
        cmp x, #6
        bne .len
.timers:
        mov x, #0
.count: mov a, timers+x
        beq .skip
        dec timers+x
        bne .skip
        mov a, !voice_bits+x
        or a, kof
        mov kof, a
.skip:  inc x
        cmp x, #6
        bne .count
        mov a, timers+3         ; the kick falls in pitch while it sounds
        beq .keys
        mov y, tick_n
        mov a, !kick_sweep+y
        mov x, #3
        call set_pitch
.keys:  mov $F2, #$5C           ; key off, then key on
        mov $F3, kof
        mov $F2, #$4C
        mov $F3, kon
        inc tick_n
        mov a, tick_n
        cmp a, #7
        bne .done
        mov tick_n, #0
        inc step
        mov a, step
        and a, #63
        mov step, a
.done:  ret

; X = voice, A = MIDI note (0: nothing)
note:   cmp a, #0
        beq .none
        call set_pitch
        mov a, !voice_bits+x
        or a, waiting
        mov waiting, a
        mov a, !voice_bits+x
        or a, kof
        mov kof, a
.none:  ret

; X = voice, A = MIDI note
set_pitch:
        asl a
        mov y, a
        mov a, x
        xcn a                   ; the voice's registers: X * 16
        or a, #2
        mov $F2, a
        mov a, !pitches+y
        mov $F3, a
        inc $F2
        mov a, !pitches+1+y
        mov $F3, a
        ret

song_bass:
        .db A1,0,A2,0, A1,0,A2,0, A1,0,A2,0, A1,0,A2,0
        .db F1,0,F2,0, F1,0,F2,0, F1,0,F2,0, F1,0,F2,0
        .db C2,0,C3,0, C2,0,C3,0, C2,0,C3,0, C2,0,C3,0
        .db G1,0,G2,0, G1,0,G2,0, G1,0,G2,0, G1,0,G2,0
song_arp:
        .db A4,C5,E5,A5, A4,C5,E5,A5, A4,C5,E5,A5, A4,C5,E5,A5
        .db F4,A4,C5,F5, F4,A4,C5,F5, F4,A4,C5,F5, F4,A4,C5,F5
        .db C4,E4,G4,C5, C4,E4,G4,C5, C4,E4,G4,C5, C4,E4,G4,C5
        .db G4,B4,D5,G5, G4,B4,D5,G5, G4,B4,D5,G5, G4,B4,D5,G5
song_lead:
        .db E5,0,0,0, A5,0,0,0, G5,0,E5,0, D5,0,C5,0
        .db C5,0,0,0, F5,0,0,0, E5,0,0,0, C5,0,A4,0
        .db C5,0,0,0, E5,0,0,0, G5,0,E5,0, C6,0,0,0
        .db B5,0,0,0, G5,0,0,0, D5,0,0,0, B4,0,D5,0
song_drums:
        .db K,0,O,0, X,0,O,0, K,0,O,0, X,0,O,0
        .db K,0,O,0, X,0,O,0, K,0,O,0, X,0,O,0
        .db K,0,O,0, X,0,O,0, K,0,O,0, X,0,O,0
        .db K,0,O,0, X,0,O,0, K,0,K|O,0, X,0,X,X

; DSP pitch by MIDI note, for a 16-sample loop
pitches:
        .dw $0011, $0012, $0013, $0014, $0015, $0016, $0018, $0019, $001B, $001C, $001E, $0020
        .dw $0021, $0023, $0026, $0028, $002A, $002D, $002F, $0032, $0035, $0038, $003C, $003F
        .dw $0043, $0047, $004B, $0050, $0054, $0059, $005F, $0064, $006A, $0071, $0077, $007E
        .dw $0086, $008E, $0096, $009F, $00A9, $00B3, $00BD, $00C9, $00D5, $00E1, $00EF, $00FD
        .dw $010C, $011C, $012D, $013F, $0152, $0166, $017B, $0191, $01A9, $01C3, $01DD, $01FA
        .dw $0218, $0238, $0259, $027D, $02A3, $02CB, $02F6, $0323, $0353, $0385, $03BB, $03F3
        .dw $0430, $046F, $04B3, $04FA, $0546, $0596, $05EB, $0646, $06A5, $070A, $0775, $07E7
        .dw $085F, $08DF, $0966, $09F5, $0A8C, $0B2D, $0BD7, $0C8B, $0D4A, $0E14, $0EEB, $0FCE
        .dw $10BE
        .endlogical
        .p816
spc_end:
spc_size = spc_end - spc_code

; generated: the DSP pitch by MIDI note, the sine table, the colours (from the MS-DOS
; version's VGA values) and the font
; sine, amplitude 31
sine:
        .db $00, $01, $02, $02, $03, $04, $05, $05, $06, $07, $08, $08, $09, $0A, $0A, $0B
        .db $0C, $0D, $0D, $0E, $0F, $0F, $10, $11, $11, $12, $12, $13, $14, $14, $15, $15
        .db $16, $16, $17, $17, $18, $18, $19, $19, $1A, $1A, $1B, $1B, $1B, $1C, $1C, $1C
        .db $1D, $1D, $1D, $1D, $1E, $1E, $1E, $1E, $1E, $1F, $1F, $1F, $1F, $1F, $1F, $1F
        .db $1F, $1F, $1F, $1F, $1F, $1F, $1F, $1F, $1E, $1E, $1E, $1E, $1E, $1D, $1D, $1D
        .db $1D, $1C, $1C, $1C, $1B, $1B, $1B, $1A, $1A, $19, $19, $18, $18, $17, $17, $16
        .db $16, $15, $15, $14, $14, $13, $12, $12, $11, $11, $10, $0F, $0F, $0E, $0D, $0D
        .db $0C, $0B, $0A, $0A, $09, $08, $08, $07, $06, $05, $05, $04, $03, $02, $02, $01
        .db $00, $FF, $FE, $FE, $FD, $FC, $FB, $FB, $FA, $F9, $F8, $F8, $F7, $F6, $F6, $F5
        .db $F4, $F3, $F3, $F2, $F1, $F1, $F0, $EF, $EF, $EE, $EE, $ED, $EC, $EC, $EB, $EB
        .db $EA, $EA, $E9, $E9, $E8, $E8, $E7, $E7, $E6, $E6, $E5, $E5, $E5, $E4, $E4, $E4
        .db $E3, $E3, $E3, $E3, $E2, $E2, $E2, $E2, $E2, $E1, $E1, $E1, $E1, $E1, $E1, $E1
        .db $E1, $E1, $E1, $E1, $E1, $E1, $E1, $E1, $E2, $E2, $E2, $E2, $E2, $E3, $E3, $E3
        .db $E3, $E4, $E4, $E4, $E5, $E5, $E5, $E6, $E6, $E7, $E7, $E8, $E8, $E9, $E9, $EA
        .db $EA, $EB, $EB, $EC, $EC, $ED, $EE, $EE, $EF, $EF, $F0, $F1, $F1, $F2, $F3, $F3
        .db $F4, $F5, $F6, $F6, $F7, $F8, $F8, $F9, $FA, $FB, $FB, $FC, $FD, $FE, $FE, $FF
; and again, for sine(x + y) up to 509
        .db $00, $01, $02, $02, $03, $04, $05, $05, $06, $07, $08, $08, $09, $0A, $0A, $0B
        .db $0C, $0D, $0D, $0E, $0F, $0F, $10, $11, $11, $12, $12, $13, $14, $14, $15, $15
        .db $16, $16, $17, $17, $18, $18, $19, $19, $1A, $1A, $1B, $1B, $1B, $1C, $1C, $1C
        .db $1D, $1D, $1D, $1D, $1E, $1E, $1E, $1E, $1E, $1F, $1F, $1F, $1F, $1F, $1F, $1F
        .db $1F, $1F, $1F, $1F, $1F, $1F, $1F, $1F, $1E, $1E, $1E, $1E, $1E, $1D, $1D, $1D
        .db $1D, $1C, $1C, $1C, $1B, $1B, $1B, $1A, $1A, $19, $19, $18, $18, $17, $17, $16
        .db $16, $15, $15, $14, $14, $13, $12, $12, $11, $11, $10, $0F, $0F, $0E, $0D, $0D
        .db $0C, $0B, $0A, $0A, $09, $08, $08, $07, $06, $05, $05, $04, $03, $02, $02, $01
        .db $00, $FF, $FE, $FE, $FD, $FC, $FB, $FB, $FA, $F9, $F8, $F8, $F7, $F6, $F6, $F5
        .db $F4, $F3, $F3, $F2, $F1, $F1, $F0, $EF, $EF, $EE, $EE, $ED, $EC, $EC, $EB, $EB
        .db $EA, $EA, $E9, $E9, $E8, $E8, $E7, $E7, $E6, $E6, $E5, $E5, $E5, $E4, $E4, $E4
        .db $E3, $E3, $E3, $E3, $E2, $E2, $E2, $E2, $E2, $E1, $E1, $E1, $E1, $E1, $E1, $E1
        .db $E1, $E1, $E1, $E1, $E1, $E1, $E1, $E1, $E2, $E2, $E2, $E2, $E2, $E3, $E3, $E3
        .db $E3, $E4, $E4, $E4, $E5, $E5, $E5, $E6, $E6, $E7, $E7, $E8, $E8, $E9, $E9, $EA
        .db $EA, $EB, $EB, $EC, $EC, $ED, $EE, $EE, $EF, $EF, $F0, $F1, $F1, $F2, $F3, $F3
        .db $F4, $F5, $F6, $F6, $F7, $F8, $F8, $F9, $FA, $FB, $FB, $FC, $FD, $FE, $FE, $FF
; sine(2x)
sine2x:
        .db $00, $02, $03, $05, $06, $08, $09, $0A, $0C, $0D, $0F, $10, $11, $12, $14, $15
        .db $16, $17, $18, $19, $1A, $1B, $1B, $1C, $1D, $1D, $1E, $1E, $1E, $1F, $1F, $1F
        .db $1F, $1F, $1F, $1F, $1E, $1E, $1E, $1D, $1D, $1C, $1B, $1B, $1A, $19, $18, $17
        .db $16, $15, $14, $12, $11, $10, $0F, $0D, $0C, $0A, $09, $08, $06, $05, $03, $02
        .db $00, $FE, $FD, $FB, $FA, $F8, $F7, $F6, $F4, $F3, $F1, $F0, $EF, $EE, $EC, $EB
        .db $EA, $E9, $E8, $E7, $E6, $E5, $E5, $E4, $E3, $E3, $E2, $E2, $E2, $E1, $E1, $E1
        .db $E1, $E1, $E1, $E1, $E2, $E2, $E2, $E3, $E3, $E4, $E5, $E5, $E6, $E7, $E8, $E9
        .db $EA, $EB, $EC, $EE, $EF, $F0, $F1, $F3, $F4, $F6, $F7, $F8, $FA, $FB, $FD, $FE
        .db $00, $02, $03, $05, $06, $08, $09, $0A, $0C, $0D, $0F, $10, $11, $12, $14, $15
        .db $16, $17, $18, $19, $1A, $1B, $1B, $1C, $1D, $1D, $1E, $1E, $1E, $1F, $1F, $1F
        .db $1F, $1F, $1F, $1F, $1E, $1E, $1E, $1D, $1D, $1C, $1B, $1B, $1A, $19, $18, $17
        .db $16, $15, $14, $12, $11, $10, $0F, $0D, $0C, $0A, $09, $08, $06, $05, $03, $02
        .db $00, $FE, $FD, $FB, $FA, $F8, $F7, $F6, $F4, $F3, $F1, $F0, $EF, $EE, $EC, $EB
        .db $EA, $E9, $E8, $E7, $E6, $E5, $E5, $E4, $E3, $E3, $E2, $E2, $E2, $E1, $E1, $E1
        .db $E1, $E1, $E1, $E1, $E2, $E2, $E2, $E3, $E3, $E4, $E5, $E5, $E6, $E7, $E8, $E9
        .db $EA, $EB, $EC, $EE, $EF, $F0, $F1, $F3, $F4, $F6, $F7, $F8, $FA, $FB, $FD, $FE
; colours (0BBBBBGGGGGRRRRR, as the Saturn's)
plasma_colors:
        .dw $1CA3, $1CC3, $1CC3, $1CE3, $1CE3, $1CE3, $1D02, $1D02, $1D02, $1D22, $1D22, $1D22
        .dw $1922, $1941, $1941, $1941, $1541, $1541, $1541, $1141, $1121, $1120, $1120, $0D20
        .dw $0D00, $0D00, $0D00, $08E0, $08E0, $08E0, $08C0, $08C0, $04A0, $04A1, $0481, $0481
        .dw $0481, $0461, $0461, $0441, $0841, $0842, $0842, $0822, $0822, $0822, $0C22, $0C22
        .dw $0C23, $0C23, $1023, $1023, $1023, $1423, $1443, $1443, $1443, $1843, $1863, $1863
        .dw $1883, $1C83, $1C83, $1CA3
title_colors:
        .dw $27EF, $2BF1, $2FF2, $33F4, $3BF5, $3FF7, $43F8, $47FA, $4BFB, $4FFD, $53FE, $57FF
        .dw $57FC, $57DA, $5BD8, $5BB6, $5BB4, $5F92, $5F70, $5F6E, $5F4C, $6349, $5F49, $576A
        .dw $536A, $4F8B, $478C, $43AC, $3FAD, $37CD, $33CE, $2FEF
fixed_colors:
        .dw $0842, $0020, $0000, $4231, $4ED7, $0000, $0000, $0000
        .dw $0000, $0000, $0000, $0000, $0000, $0000, $0000, $679D
band_colors:
        .dw $0861, $27EF
face_colors:
        .dw $7FFF, $7BFF, $6FDF, $679D
; our own 5x7 font in 8x8 cells, ASCII 32 to 90
font:
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $10, $10, $10, $10, $10, $00, $10, $00
        .db $28, $28, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $10, $10, $20, $00, $00, $00, $00, $00
        .db $08, $10, $20, $20, $20, $10, $08, $00
        .db $20, $10, $08, $08, $08, $10, $20, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $10, $10, $7C, $10, $10, $00, $00
        .db $00, $00, $00, $00, $30, $10, $20, $00
        .db $00, $00, $00, $7C, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $30, $30, $00
        .db $00, $04, $08, $10, $20, $40, $00, $00
        .db $38, $44, $4C, $54, $64, $44, $38, $00
        .db $10, $30, $10, $10, $10, $10, $38, $00
        .db $38, $44, $04, $08, $10, $20, $7C, $00
        .db $7C, $08, $10, $08, $04, $44, $38, $00
        .db $08, $18, $28, $48, $7C, $08, $08, $00
        .db $7C, $40, $78, $04, $04, $44, $38, $00
        .db $18, $20, $40, $78, $44, $44, $38, $00
        .db $7C, $04, $08, $10, $20, $20, $20, $00
        .db $38, $44, $44, $38, $44, $44, $38, $00
        .db $38, $44, $44, $3C, $04, $08, $30, $00
        .db $00, $30, $30, $00, $30, $30, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $00, $00, $7C, $00, $7C, $00, $00, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $38, $44, $04, $08, $10, $00, $10, $00
        .db $00, $00, $00, $00, $00, $00, $00, $00
        .db $38, $44, $44, $7C, $44, $44, $44, $00
        .db $78, $44, $44, $78, $44, $44, $78, $00
        .db $38, $44, $40, $40, $40, $44, $38, $00
        .db $78, $44, $44, $44, $44, $44, $78, $00
        .db $7C, $40, $40, $78, $40, $40, $7C, $00
        .db $7C, $40, $40, $78, $40, $40, $40, $00
        .db $38, $44, $40, $5C, $44, $44, $3C, $00
        .db $44, $44, $44, $7C, $44, $44, $44, $00
        .db $38, $10, $10, $10, $10, $10, $38, $00
        .db $1C, $08, $08, $08, $08, $48, $30, $00
        .db $44, $48, $50, $60, $50, $48, $44, $00
        .db $40, $40, $40, $40, $40, $40, $7C, $00
        .db $44, $6C, $54, $54, $44, $44, $44, $00
        .db $44, $44, $64, $54, $4C, $44, $44, $00
        .db $38, $44, $44, $44, $44, $44, $38, $00
        .db $78, $44, $44, $78, $40, $40, $40, $00
        .db $38, $44, $44, $44, $54, $48, $34, $00
        .db $78, $44, $44, $78, $50, $48, $44, $00
        .db $3C, $40, $40, $38, $04, $04, $78, $00
        .db $7C, $10, $10, $10, $10, $10, $10, $00
        .db $44, $44, $44, $44, $44, $44, $38, $00
        .db $44, $44, $44, $44, $44, $28, $10, $00
        .db $44, $44, $44, $54, $54, $54, $28, $00
        .db $44, $44, $28, $10, $28, $44, $44, $00
        .db $44, $44, $28, $10, $10, $10, $10, $00
        .db $7C, $04, $08, $10, $20, $40, $7C, $00
