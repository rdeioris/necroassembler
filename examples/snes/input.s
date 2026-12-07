; Input: the twelve buttons of controller 1 light up when pressed, and the D-pad moves a ball.
; With bit 0 of NMITIMEN set, the CPU reads both controllers by itself at the start of every
; vertical blank and leaves the result in JOY1L/JOY1H (one bit a button, 1 = pressed). The
; program waits for that reading to finish (HVBJOY bit 0), then changes the palette of each
; button's label in the tilemap and moves the ball, a sprite.
;
;   necro -t snes -o input.sfc examples/snes/input.s

        .cartridge
        .cartridge_title "INPUT"
        .cartridge_reset reset
        .cartridge_nmi nmi
        .smart

BG3_TILES = $2000               ; VRAM word addresses
BG3_MAP   = $5C00
OBJ_TILES = $6000

; the buttons as bits of the 16-bit JOY1L/JOY1H: the low byte is JOY1L
BTN_R      = $0010
BTN_L      = $0020
BTN_X      = $0040
BTN_A      = $0080
BTN_RIGHT  = $0100
BTN_LEFT   = $0200
BTN_DOWN   = $0400
BTN_UP     = $0800
BTN_START  = $1000
BTN_SELECT = $2000
BTN_Y      = $4000
BTN_B      = $8000

.macro rgb r, g, b
        .dw ((b) << 10) | ((g) << 5) | (r)
.endmacro

pad     = $00                   ; the buttons held, a word
attr    = $02                   ; word
bx      = $04                   ; the ball
by      = $05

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
        lda #BG3_MAP >> 8
        sta BG3SC
        lda #BG3_TILES >> 12
        sta BG34NBA
        lda #OBJ_TILES >> 13    ; 8x8 and 16x16 sprites, their tiles at OBJ_TILES
        sta OBSEL
        lda #%00010100          ; sprites and background 3
        sta TM

        stz CGADD
        ldx #bg_colors
        ldy #bg_colors_end - bg_colors
        jsr copy_cgram
        lda #128                ; sprite palette 0
        sta CGADD
        ldx #obj_colors
        ldy #8
        jsr copy_cgram

        rep #$30
        lda #OBJ_TILES          ; the ball: sprite tile 0
        sta VMADDL
        ldx #ball
        ldy #32
        jsr copy_vram

        lda #BG3_TILES + 8      ; the font from tile 1: tile 0 stays transparent
        jsr load_font
        sep #$20
        lda #$20
        sta attr
        rep #$20
        ldx #title
        lda #BG3_MAP + 3*32 + 9
        jsr print
        rep #$20
        ldx #help
        lda #BG3_MAP + 24*32 + 3
        jsr print
        rep #$30                ; every button's label, unlit
        ldx #0
.label: phx
        lda buttons+4,x
        pha
        lda buttons+2,x
        plx
        jsr print
        rep #$30
        plx
        txa
        clc
        adc #6
        tax
        cpx #buttons_end - buttons
        bne .label

        sep #$20
        lda #124                ; the ball in the middle
        sta bx
        lda #164
        sta by
        lda #$81                ; the NMI, and the automatic reading of the controllers
        sta NMITIMEN
        lda #$0F
        sta INIDISP

main:   wai                     ; the vertical blank has started
        sep #$20
        rep #$10
        stz OAMADDL             ; sprite 0: the ball
        stz OAMADDH
        lda bx
        sta OAMDATA
        lda by
        sta OAMDATA
        stz OAMDATA             ; tile 0
        lda #$30                ; priority 3, palette 0
        sta OAMDATA
        jsr show_buttons        ; last frame's buttons, lit or not
.wait:  lda HVBJOY              ; bit 0: the controllers are still being read
        lsr
        bcs .wait
        rep #$20
        lda JOY1L               ; JOY1L and JOY1H in one 16-bit read
        sta pad
        jsr move_ball
        bra main

nmi:    bit RDNMI               ; acknowledge; the work is done in the main loop
        rti

; each label's attribute bytes: palette 1 (lit) if its button is held, else palette 0. With
; VMAIN bit 7 set, writing only VMDATAH changes the high bytes and still steps the address.
show_buttons:
        rep #$30
        ldx #0
.btn:   lda buttons+2,x         ; the label's place in the tilemap
        sta VMADDL
        lda buttons,x           ; its button
        and pad
        beq .off
        lda #$24                ; priority (bit 13) and palette 1 (bits 12-10), high byte
        bra .store
.off:   lda #$20
.store: sta attr
        ldy buttons+4,x         ; one write per character of the label
        sep #$20
.ch:    lda a:0,y
        beq .next
        lda attr
        sta VMDATAH
        iny
        bra .ch
.next:  rep #$20
        txa
        clc
        adc #6
        tax
        cpx #buttons_end - buttons
        bne .btn
        rts

; the D-pad moves the ball 2 pixels a frame, kept on the screen
move_ball:
        sep #$20
        rep #$10
        lda pad+1               ; JOY1H: B Y Select Start Up Down Left Right
        bit #BTN_LEFT >> 8
        beq .r
        lda bx
        cmp #2
        bcc .r
        dec bx
        dec bx
.r:     lda pad+1
        bit #BTN_RIGHT >> 8
        beq .u
        lda bx
        cmp #246
        bcs .u
        inc bx
        inc bx
.u:     lda pad+1
        bit #BTN_UP >> 8
        beq .d
        lda by
        cmp #2
        bcc .d
        dec by
        dec by
.d:     lda pad+1
        bit #BTN_DOWN >> 8
        beq .done
        lda by
        cmp #214
        bcs .done
        inc by
        inc by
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
; plane 1: the letters take colour 3 and the rest of the cell colour 2, a key cap.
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

; the buttons: their bit, where the label goes (row * 32 + column) and the label
buttons:
        .dw BTN_L,      BG3_MAP +  7*32 +  4, lbl_l
        .dw BTN_R,      BG3_MAP +  7*32 + 25, lbl_r
        .dw BTN_UP,     BG3_MAP + 10*32 +  6, lbl_up
        .dw BTN_LEFT,   BG3_MAP + 12*32 +  2, lbl_left
        .dw BTN_RIGHT,  BG3_MAP + 12*32 +  9, lbl_right
        .dw BTN_DOWN,   BG3_MAP + 14*32 +  5, lbl_down
        .dw BTN_X,      BG3_MAP + 10*32 + 24, lbl_x
        .dw BTN_Y,      BG3_MAP + 12*32 + 21, lbl_y
        .dw BTN_A,      BG3_MAP + 12*32 + 27, lbl_a
        .dw BTN_B,      BG3_MAP + 14*32 + 24, lbl_b
        .dw BTN_SELECT, BG3_MAP + 17*32 +  8, lbl_select
        .dw BTN_START,  BG3_MAP + 17*32 + 17, lbl_start
buttons_end:
lbl_l:      .db " L  ", 0
lbl_r:      .db "  R ", 0
lbl_up:     .db " UP ", 0
lbl_left:   .db " LEFT ", 0
lbl_right:  .db " RIGHT ", 0
lbl_down:   .db " DOWN ", 0
lbl_x:      .db " X ", 0
lbl_y:      .db " Y ", 0
lbl_a:      .db " A ", 0
lbl_b:      .db " B ", 0
lbl_select: .db " SELECT ", 0
lbl_start:  .db " START ", 0
title:      .db " CONTROLLER 1 ", 0
help:       .db " THE D-PAD MOVES THE BALL ", 0

; the ball, sprite tile 0: colour 1 red, 3 a white highlight
ball:   .db $3C, $00, $7E, $00, $FF, $30, $FF, $20, $FF, $00, $FF, $00, $7E, $00, $3C, $00
        .fill 16

bg_colors:
        rgb 2, 4, 6             ; 0: backdrop
        .fill 2
        rgb 6, 8, 11            ; 2: a key cap, palette 0: unlit
        rgb 18, 20, 24          ; 3: its letters
        rgb 0, 0, 0
        .fill 2
        rgb 31, 26, 4           ; 6: palette 1: lit
        rgb 4, 2, 0             ; 7
bg_colors_end:
obj_colors:
        rgb 0, 0, 0
        rgb 28, 4, 6
        rgb 0, 0, 0
        rgb 31, 31, 31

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
