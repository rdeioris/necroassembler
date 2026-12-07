; Interrupts: the vertical blank NMI counts frames and a line IRQ paints a moving copper bar.
; The NMI (at the start of every vertical blank) shows the frame count and places the bar; the
; H/V timer's IRQ then fires on each of the bar's 24 lines (the handler moves VTIME on to the
; next line every time) and changes the fixed colour that the PPU's colour math adds to the
; backdrop, a line at a time.
;
;   necro -t snes -o interrupts.sfc examples/snes/interrupts.s

        .cartridge
        .cartridge_title "INTERRUPTS"
        .cartridge_reset reset
        .cartridge_nmi nmi
        .cartridge_irq irq
        .smart

BG3_TILES = $2000               ; VRAM word addresses
BG3_MAP   = $5C00
BAR_LINES = 24

.macro rgb r, g, b
        .dw ((b) << 10) | ((g) << 5) | (r)
.endmacro

frame   = $00                   ; direct page, words
attr    = $02
line_i  = $04                   ; the bar's line the next IRQ colours
next_line = $06                 ; and the screen line it fires on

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

        lda #$09                ; mode 1, background 3 in front
        sta BGMODE
        lda #BG3_MAP >> 8
        sta BG3SC
        lda #BG3_TILES >> 12
        sta BG34NBA
        lda #%00000100
        sta TM
        ; colour math: add the fixed colour (COLDATA) to the backdrop only, everywhere
        stz CGWSEL              ; bit 1 = 0: the fixed colour, not the sub screen
        lda #$20                ; bit 7 = 0: add; bit 5: the backdrop
        sta CGADSUB
        lda #$E0                ; the fixed colour: black for now
        sta COLDATA
        stz CGADD
        ldx #bg_colors
        ldy #bg_colors_end - bg_colors
        jsr copy_cgram

        rep #$20
        lda #BG3_TILES
        jsr load_font
        sep #$20
        lda #$20
        sta attr
        rep #$20
        ldx #title
        lda #BG3_MAP + 2*32 + 11
        jsr print
        rep #$20
        ldx #nmi_text
        lda #BG3_MAP + 5*32 + 3
        jsr print
        rep #$20
        ldx #count_text
        lda #BG3_MAP + 7*32 + 3
        jsr print
        rep #$20
        ldx #irq_text
        lda #BG3_MAP + 22*32 + 2
        jsr print
        rep #$20
        ldx #irq_text2
        lda #BG3_MAP + 24*32 + 1
        jsr print

        sep #$20
        lda #$FF                ; no IRQ until the first NMI places the bar
        sta VTIMEL
        lda #$01
        sta VTIMEH
        ; NMITIMEN: bit 7 the NMI; bits 5-4 = 2: an IRQ at the start of line VTIME
        lda #$A0
        sta NMITIMEN
        lda #$0F
        sta INIDISP
        cli                     ; let IRQs in (the NMI cannot be masked)
main:   wai                     ; nothing else to do: the interrupts do it all
        bra main

; The vertical blank. An interrupt pushes P, so the handler can change the register widths;
; it saves the registers it uses in 16 bits and RTI restores P before returning.
nmi:    rep #$30
        pha
        phx
        phy
        sep #$20
        lda RDNMI               ; acknowledge the NMI
        lda #$E0                ; the top of the screen: no fixed colour
        sta COLDATA
        rep #$30
        inc frame
        lda frame               ; the bar's first line, from a sine table
        and #63
        tax
        lda sine,x
        and #$00FF
        sta next_line
        sta VTIMEL              ; a 16-bit store: VTIMEL, then VTIMEH
        stz line_i
        jsr show_count          ; the VRAM can be written: in the vertical blank
        rep #$30
        ply
        plx
        pla
        rti

; The timer IRQ: one line of the bar
irq:    rep #$30
        pha
        phx
        sep #$20
        lda TIMEUP              ; acknowledge, or the IRQ would fire again at once
        ldx line_i
        lda bar_r,x             ; COLDATA: bits 7-5 pick blue, green, red; 4-0 the level
        ora #$20
        sta COLDATA
        lda bar_g,x
        ora #$40
        sta COLDATA
        lda bar_b,x
        ora #$80
        sta COLDATA
        inx
        stx line_i
        rep #$20
        cpx #BAR_LINES + 1      ; after the line below the bar (black again): no more
        bcs .last
        inc next_line           ; the next IRQ on the next line
        lda next_line
        sta VTIMEL
        bra .out
.last:  lda #$01FF              ; a line that never comes
        sta VTIMEL
.out:   rep #$30
        plx
        pla
        rti

; the frame count in 4 hexadecimal digits
show_count:
        rep #$30
        lda #BG3_MAP + 7*32 + 3 + 15
        sta VMADDL
        lda frame
        xba
        lsr
        lsr
        lsr
        lsr
        jsr digit
        lda frame
        xba
        jsr digit
        lda frame
        lsr
        lsr
        lsr
        lsr
        jsr digit
        lda frame
digit:  rep #$30
        and #$000F
        tax
        sep #$20
        lda hex,x
        sta VMDATAL
        lda #$20
        sta VMDATAH
        rep #$20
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
hex:    .db 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 33, 34, 35, 36, 37, 38 ; "0"-"F" - 32

; the bar's first line by frame: 110 + 70 * sine
sine:   .db 110, 117, 124, 130, 137, 143, 149, 154, 159, 164, 168, 172, 175, 177, 179, 180
        .db 180, 180, 179, 177, 175, 172, 168, 164, 159, 154, 149, 143, 137, 130, 124, 117
        .db 110, 103, 96, 90, 83, 77, 71, 66, 61, 56, 52, 48, 45, 43, 41, 40
        .db 40, 40, 41, 43, 45, 48, 52, 56, 61, 66, 71, 77, 83, 90, 96, 103
; the fixed colour on each line of the bar (0-31 each), then black below it
bar_r:  .db 2, 6, 10, 14, 17, 20, 23, 26, 28, 29, 30, 31, 31, 30, 29, 28, 26, 23, 20, 17, 14, 10, 6, 2, 0
bar_g:  .db 0, 1, 3, 5, 8, 11, 15, 18, 21, 23, 25, 26, 26, 25, 23, 21, 18, 15, 11, 8, 5, 3, 1, 0, 0
bar_b:  .db 0, 0, 0, 0, 1, 2, 4, 6, 8, 10, 11, 12, 12, 11, 10, 8, 6, 4, 2, 1, 0, 0, 0, 0, 0

bg_colors:
        rgb 2, 2, 8             ; 0: the backdrop, to which the bar is added
        rgb 31, 31, 31          ; 1: text
bg_colors_end:

title:      .db "INTERRUPTS", 0
nmi_text:   .db "NMI: EVERY VERTICAL BLANK", 0
count_text: .db "FRAMES SO FAR: 0000", 0
irq_text:   .db "IRQ: ON EACH LINE OF THE BAR", 0
irq_text2:  .db "IT SETS THE BACKDROP'S COLOUR", 0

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
