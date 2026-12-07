; HDMA: a sunset gradient behind a wall of blocks that waves from side to side.
; HDMA channels write to PPU registers in the horizontal blank of each line, from tables, with
; no work for the CPU. Channel 1 rewrites colour 0 (the backdrop) every 4 lines: a gradient
; of 56 colours. Channel 2 writes background 1's horizontal scroll on every line, from a sine
; wave: an indirect table points into the wave, and moving that pointer once a frame makes the
; wave roll. Background 3's text is not touched, so it stays straight.
;
;   necro -t snes -o hdma.sfc examples/snes/hdma.s

        .cartridge
        .cartridge_title "HDMA"
        .cartridge_reset reset
        .cartridge_nmi nmi
        .smart

BG1_TILES = $0000               ; VRAM word addresses
BG3_TILES = $2000
BG1_MAP   = $5800
BG3_MAP   = $5C00

; channel n's registers are channel 0's + n * $10
DMAP1 = DMAP0 + $10
BBAD1 = BBAD0 + $10
A1T1L = A1T0L + $10
A1B1  = A1B0 + $10
DMAP2 = DMAP0 + $20
BBAD2 = BBAD0 + $20
A1T2L = A1T0L + $20
A1B2  = A1B0 + $20
DASB2 = DASB0 + $20

.macro rgb r, g, b
        .dw ((b) << 10) | ((g) << 5) | (r)
.endmacro

frame   = $00                   ; direct page, words
attr    = $02
GRADIENT = $0300                ; HDMA table: 56 entries of 5 bytes, then 0
WAVE_TABLE = $0420              ; indirect HDMA table: 2 entries of 3 bytes, then 0
WAVE    = $0500                 ; the scroll for each line: 64 + 224 words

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
        stz HDMAEN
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
        lda #%00000101          ; backgrounds 1 and 3
        sta TM
        stz CGADD
        ldx #bg_colors
        ldy #bg_colors_end - bg_colors
        jsr copy_cgram

        rep #$30                ; tile 1: a block
        lda #BG1_TILES + 16
        sta VMADDL
        ldx #block
        ldy #32
        jsr copy_vram
        ; background 1: blocks in a checkerboard of 2x2 cells, empty cells between them
        rep #$30
        lda #BG1_MAP
        sta VMADDL
        ldy #0
.cell:  tya
        lsr
        lsr
        lsr
        lsr
        lsr
        lsr
        sta attr                ; the row / 2
        tya
        lsr                     ; the column / 2 in bit 0
        eor attr
        and #1
        beq .empty
        lda #1 | 1 << 10        ; tile 1, palette 1
.empty: sta VMDATAL
        iny
        cpy #1024
        bne .cell

        rep #$20
        lda #BG3_TILES + 8      ; the font from tile 1
        jsr load_font
        sep #$20
        lda #$20
        sta attr
        rep #$20
        ldx #title
        lda #BG3_MAP + 2*32 + 1
        jsr print
        rep #$20
        ldx #info
        lda #BG3_MAP + 25*32 + 3
        jsr print

        ; The gradient's table. A direct HDMA table is a list of entries: a line count (bit 7
        ; clear: write once, then wait that many lines), then the bytes for one transfer, here
        ; 4 of them in transfer pattern 3 (two registers written twice: $2121 $2121 $2122
        ; $2122): CGADD = 0 twice, then the colour's low and high byte to CGDATA.
        rep #$30
        ldx #0
        ldy #0
.grad:  lda #4                  ; 4 lines; CGADD = 0
        sta GRADIENT,y
        lda #0
        sta GRADIENT+2,y        ; (the low byte of this word is the second CGADD write)
        lda sunset,x
        sta GRADIENT+3,y
        tya
        clc
        adc #5
        tay
        inx
        inx
        cpx #56*2
        bne .grad
        sep #$20
        lda #0
        sta GRADIENT,y          ; the end of the table

        ; the wave: 64 + 224 lines of scroll values, sign-extended from a 64-entry sine
        rep #$30
        ldx #0
.wave:  txa
        and #63
        tay
        lda sine64,y
        and #$00FF
        eor #$0080              ; sign-extend
        sec
        sbc #$0080
        phx
        pha
        txa
        asl
        tax
        pla
        sta WAVE,x
        plx
        inx
        cpx #64 + 224
        bne .wave

        ; channel 1: the gradient, to CGADD/CGDATA ($21, pattern 3)
        sep #$20
        lda #$03
        sta DMAP1
        lda #<CGADD
        sta BBAD1
        stz A1B1
        rep #$20
        lda #GRADIENT
        sta A1T1L
        ; channel 2: indirect (DMAP bit 6), pattern 2 (one register twice) to BG1HOFS. Its
        ; table's entries are a line count (bit 7 set: a transfer on every line) and the address
        ; of the data, read from bank DASB2.
        sep #$20
        lda #$42
        sta DMAP2
        lda #<BG1HOFS
        sta BBAD2
        stz A1B2
        stz DASB2
        rep #$20
        lda #WAVE_TABLE
        sta A1T2L
        sep #$20
        lda #$80 | 112          ; two entries of 112 lines (a count is at most 127)
        sta WAVE_TABLE
        sta WAVE_TABLE+3
        stz WAVE_TABLE+6
        jsr set_wave
        sep #$20
        lda #%00000110          ; HDMA on channels 1 and 2, from the next frame on
        sta HDMAEN
        lda #$80                ; the NMI in every vertical blank
        sta NMITIMEN
        lda #$0F
        sta INIDISP

main:   wai
        jsr set_wave
        bra main

nmi:    bit RDNMI               ; acknowledge; the work is done in the main loop
        rti

; point the wave's table at line (2 * frame) & 63 of the wave: it rolls up the screen
set_wave:
        rep #$30
        inc frame
        lda frame
        asl
        and #63
        asl                     ; 2 bytes a line
        clc
        adc #WAVE
        sta WAVE_TABLE+1
        clc
        adc #112*2              ; the second entry goes on 112 lines later
        sta WAVE_TABLE+4
        rts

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
; plane 1: the letters take colour 3 and the rest of the cell colour 2.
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
block:  .db $FE, $01, $81, $7F, $81, $7F, $81, $7F, $81, $7F, $81, $7F, $81, $7F, $7F, $FF
        .fill 16

bg_colors:
        rgb 0, 0, 0             ; 0: the backdrop (HDMA rewrites it on every line)
        .fill 2
        rgb 2, 1, 6             ; 2: the text's band
        rgb 31, 31, 31          ; 3: the text
        .fill 12*2
        rgb 0, 0, 0             ; palette 1: the blocks
        rgb 20, 24, 31
        rgb 10, 12, 22
        rgb 4, 4, 12
bg_colors_end:

; the backdrop, 4 lines a colour: deep purple, magenta, orange
sunset: .dw $2824, $2825, $2825, $2826, $2C27, $2C47, $2C48, $2C49
        .dw $2C49, $2C4A, $2C4B, $304B, $304C, $304D, $306D, $306E
        .dw $306E, $306F, $3470, $3470, $3471, $3472, $3472, $3493
        .dw $3494, $3894, $3895, $3896, $3896, $34B6, $34B7, $34D7
        .dw $30F7, $30F8, $2D18, $2D18, $2D39, $2959, $2959, $257A
        .dw $257A, $259A, $219B, $21BB, $1DDB, $1DDC, $1DFC, $19FC
        .dw $1A1D, $163D, $163D, $165E, $125E, $127E, $0E7F, $0E9F

; 10 * sine, 64 to a turn
sine64: .db 0, 1, 2, 3, 4, 5, 6, 6, 7, 8, 8, 9, 9, 10, 10, 10
        .db 10, 10, 10, 10, 9, 9, 8, 8, 7, 6, 6, 5, 4, 3, 2, 1
        .db 0, -1, -2, -3, -4, -5, -6, -6, -7, -8, -8, -9, -9, -10, -10, -10
        .db -10, -10, -10, -10, -9, -9, -8, -8, -7, -6, -6, -5, -4, -3, -2, -1

title:  .db " HDMA: A WRITE ON EVERY LINE ", 0
info:   .db " COLOUR 0 AND BG1 SCROLL ", 0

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
